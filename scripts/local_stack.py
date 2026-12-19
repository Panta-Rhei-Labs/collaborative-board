"""Run the local SQLite server, desktop or both."""

import argparse
import fcntl
import http.client
import json
import os
import secrets
import signal
import socket
import sqlite3
import subprocess
import sys
import threading
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
START_SERVER = "Start ./scripts/start-local.sh server in another terminal first."
BASE = {
    k: v
    for k, v in os.environ.items()
    if not k.startswith(("BOARD_", "AWS_", "PG"))
    and k not in {"DATABASE_URL", "OPENAI_API_KEY", "DOCKER_HOST", "DOCKER_CONTEXT"}
}


@contextmanager
def server(binary, env, port):
    process = subprocess.Popen([binary], env=env, stderr=subprocess.PIPE, text=True)
    listening = threading.Event()

    def relay():
        # Confirm this child owns the port. A health probe could reach another process.
        for line in process.stderr:
            if line.strip() == f"Listening on http://127.0.0.1:{port}":
                listening.set()
            print(line, file=sys.stderr, end="")

    threading.Thread(target=relay, daemon=True).start()
    try:
        for _ in range(100):
            if process.poll() is not None:
                raise SystemExit("Rust server exited during startup")
            if listening.wait(0.1):
                break
        else:
            raise SystemExit("Rust server startup timed out")
        yield process
    finally:
        if process.poll() is None:
            process.send_signal(signal.SIGINT)
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait()


def owner_token(owner: Path, port: int, admin: str | None) -> str:
    if admin:
        pending = owner.with_suffix(".pending")
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            # A lost response may follow a successful commit. Leave the marker.
            with pending.open("xb") as out:
                conn.request(
                    "POST",
                    "/v1/workspaces",
                    json.dumps({"name": "Local board", "owner": "Owner"}),
                    {
                        "Authorization": f"Bearer {admin}",
                        "Content-Type": "application/json",
                    },
                )
                response = conn.getresponse()
                if response.status != 200:
                    raise SystemExit(
                        f"Workspace creation failed (HTTP {response.status})"
                    )
                out.write(response.read())
                out.flush()
                os.fsync(out.fileno())
            pending.rename(owner)
        finally:
            conn.close()
    record = json.loads(owner.read_text())
    token = record.get("token")
    if not isinstance(token, str) or not token.startswith("cb_"):
        raise SystemExit("Invalid local owner file")
    return token


def run(mode: str, target: Path) -> None:
    binary = target / "collaborative-board-server"
    directory = Path(os.getenv("BOARD_DATA_DIR", "data/sqlite")).absolute()
    port = int(os.getenv("BOARD_PORT", "3300"))
    if not 1 <= port <= 65535 or any(ch in str(directory) for ch in "?%#"):
        raise SystemExit("Invalid BOARD_PORT or BOARD_DATA_DIR")
    if directory.is_symlink() or (ROOT / "data").is_symlink():
        raise SystemExit("Refusing a symbolic link for the board directory")
    directory.mkdir(parents=True, exist_ok=True, mode=0o700)
    db = directory / "board.sqlite3"
    owner = directory / "local-owner.json"
    ready = directory / "local-api.ready"
    objects = directory / "objects"
    for path in (directory, db, owner, ready, objects):
        if path.is_symlink():
            raise SystemExit(f"Refusing symbolic link at {path}")
        if path.exists():
            info = path.stat()
            if info.st_uid != os.getuid() or info.st_mode & 0o077:
                raise SystemExit(f"Expected private user-only permissions on {path}")
    if owner.with_suffix(".pending").exists() or (owner.exists() and not db.exists()):
        raise SystemExit(
            f"Check incomplete workspace or missing credentials in {directory}"
        )
    desktop = target / "collaborative-board-desktop"
    client = BASE | {"BOARD_URL": f"http://127.0.0.1:{port}"}
    if mode == "desktop" or (mode == "combined" and ready.exists()):
        # A stale file alone must never authorize a new service after a crash.
        if not ready.exists():
            raise SystemExit(START_SERVER)
        with ready.open() as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            except BlockingIOError:
                if lock.read() != str(port):
                    raise SystemExit(START_SERVER) from None
                client["BOARD_TOKEN"] = owner_token(owner, port, None)
                os.execve(desktop, [desktop], client)
            else:
                if mode == "desktop":
                    raise SystemExit(START_SERVER)

    with ready.open("a+") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("This board already has a running launcher") from None
        lock.truncate(0)
        backend = BASE | {
            "DATABASE_URL": f"sqlite://{db}",
            "BOARD_BIND": f"127.0.0.1:{port}",
            "BOARD_STORAGE": str(objects),
            "BOARD_MIGRATE": "true",
        }
        # Avoid creating a fresh database when an unrelated process owns the port.
        with socket.socket() as probe:
            probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            probe.bind(("127.0.0.1", port))
        admin = None
        if not owner.exists():
            if db.exists():
                # Retry interrupted initial migrations only for an empty board.
                check = sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)
                try:
                    exists = check.execute(
                        "SELECT 1 FROM sqlite_master WHERE type='table' AND name='workspaces'"
                    ).fetchone()
                    if (
                        exists
                        and check.execute("SELECT 1 FROM workspaces LIMIT 1").fetchone()
                    ):
                        raise SystemExit("Restore the owner credential for this board")
                finally:
                    check.close()
            admin = secrets.token_hex(32)
            backend["BOARD_ADMIN_TOKEN"] = admin
        with server(binary, backend, port) as process:
            client["BOARD_TOKEN"] = owner_token(owner, port, admin)
            lock.write(str(port))
            lock.flush()
            print(f"API ready at {client['BOARD_URL']} using {directory}", flush=True)
            try:
                if mode == "server":
                    raise SystemExit(process.wait())
                subprocess.run([desktop], env=client, check=True)
            finally:
                lock.truncate(0)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("combined", "server", "desktop"))
    mode = parser.parse_args().mode
    target = Path(os.getenv("CARGO_TARGET_DIR", "target")) / "release"
    run(mode, target)


if __name__ == "__main__":
    os.chdir(ROOT)
    os.umask(0o077)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
