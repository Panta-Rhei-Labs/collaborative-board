"""Run the native board on local Supabase, or test a disposable project."""

import argparse
import fcntl
import http.client
import json
import os
import secrets
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PORT = 3300
AUTH_URL = "http://127.0.0.1:54321"
START_SERVER = "Start ./scripts/start-local.sh server in another terminal first."
CLI = ["npx", "--yes", "supabase@3.6.0"]
BASE = {
    k: v
    for k, v in os.environ.items()
    if not k.startswith(("BOARD_", "SUPABASE_", "AWS_", "PG"))
    and k not in {"DATABASE_URL", "OPENAI_API_KEY", "DOCKER_HOST", "DOCKER_CONTEXT"}
}


def output(*args, env=BASE):
    return subprocess.check_output(args, env=env, text=True).strip()


def local_docker():
    if os.environ.get("DOCKER_HOST") and not os.environ["DOCKER_HOST"].startswith(
        "unix://"
    ):
        raise SystemExit("A local Docker socket is required")
    context = os.environ.get("DOCKER_CONTEXT") or output("docker", "context", "show")
    host = os.environ.get("DOCKER_HOST") or output(
        "docker",
        "context",
        "inspect",
        context,
        "--format",
        "{{.Endpoints.docker.Host}}",
    )
    if not host.startswith("unix://"):
        raise SystemExit("A local Docker socket is required")
    BASE["DOCKER_HOST"] = host


def check_bindings(project, network):
    # The CLI can reuse an already running project started on a different network.
    ids = output(
        "docker", "ps", "-q", "--filter", "label=com.supabase.cli.project=" + project
    ).splitlines()
    if not ids:
        raise SystemExit("No local Supabase containers found")
    bindings = output(
        "docker",
        "inspect",
        "--format",
        "{{.HostConfig.NetworkMode}} {{json .NetworkSettings.Ports}}",
        *ids,
    )
    for container in bindings.splitlines():
        name, ports = container.split(" ", 1)
        if name != network or any(
            entry["HostIp"] != "127.0.0.1"
            for entries in json.loads(ports).values()
            for entry in entries or []
        ):
            raise SystemExit(
                "Stop the existing Supabase project and restart via scripts/start-local.sh"
            )


def available_test_port() -> int:
    # Avoid Linux's default ephemeral range while Docker pulls the test images.
    for port in range(25321, 25421, 10):
        try:
            for offset in (-1, 0, 1, 3):
                with socket.socket() as probe:
                    probe.bind(("127.0.0.1", port + offset))
        except OSError:
            continue
        return port
    raise SystemExit("No free loopback port group for disposable Supabase")


def configure_test(directory, project, port):
    config = json.loads((ROOT / "supabase/config.jsonc").read_text())
    config["project_id"] = project
    config["api"]["port"] = port
    config["db"]["port"] = port + 1
    config["db"]["shadow_port"] = port - 1
    config["studio"]["enabled"] = False
    config["local_smtp"]["port"] = port + 3
    folder = directory / "supabase"
    folder.mkdir()
    (folder / "config.jsonc").write_text(json.dumps(config))
    # Use the same CLI overrides as development without real credentials.
    (folder / ".env").write_text(
        "SUPABASE_AUTH_EXTERNAL_GITHUB_ENABLED=true\n"
        "SUPABASE_AUTH_EXTERNAL_GITHUB_CLIENT_ID=board-fixture\n"
        f"SUPABASE_AUTH_EXTERNAL_GITHUB_SECRET={secrets.token_hex(32)}\n"
    )


@contextmanager
def stack(test):
    local_docker()
    with tempfile.TemporaryDirectory(prefix="board-check-") as tmp:
        directory = Path(tmp) if test else ROOT
        project = (
            "board-test-" + secrets.token_hex(8) if test else "collaborative-board"
        )
        port = available_test_port() if test else 54321
        if test:
            configure_test(directory, project, port)
        elif (
            json.loads((ROOT / "supabase/config.jsonc").read_text())["project_id"]
            != project
        ):
            raise SystemExit("Unexpected local project ID")
        network = project if test else "board-supabase-local"
        option = "com.docker.network.bridge.host_binding_ipv4"
        if (
            network
            not in output(
                "docker", "network", "ls", "--format", "{{.Name}}"
            ).splitlines()
        ):
            output("docker", "network", "create", "-o", option + "=127.0.0.1", network)
        options = json.loads(output("docker", "network", "inspect", network))[0][
            "Options"
        ]
        if options.get(option) != "127.0.0.1":
            raise SystemExit("Unsafe Docker port binding for local Supabase")
        cli = [*CLI, "--workdir", str(directory)]
        try:
            print(f"Starting Supabase project {project} on loopback", flush=True)
            # CLI stdout includes credentials. Never echo or evaluate it.
            subprocess.run(
                [*cli, "start", "--network-id", network],
                env=BASE,
                stdout=subprocess.DEVNULL,
                check=True,
            )
            check_bindings(project, network)
            status = json.loads(output(*cli, "status", "-o", "json"))
            origin = f"http://127.0.0.1:{port}"
            if (
                status["API_URL"] != origin
                or status["STORAGE_S3_URL"] != origin + "/storage/v1/s3"
                or status["DB_URL"]
                != f"postgresql://postgres:postgres@127.0.0.1:{port + 1}/postgres"
            ):
                raise SystemExit("Unexpected local Supabase endpoints")
            yield status, project
        finally:
            if test:
                # Only the randomly named project created for this test can be discarded.
                subprocess.run(
                    [*cli, "stop", "--project-id", project, "--no-backup"],
                    env=BASE,
                    check=True,
                )
                subprocess.run(
                    ["docker", "network", "rm", network], env=BASE, check=True
                )


def migrate(binary, status, project):
    password = secrets.token_hex(32)
    subprocess.run(
        [binary, "migrate"], env=BASE | {"DATABASE_URL": status["DB_URL"]}, check=True
    )
    with (ROOT / "scripts/grant-runtime.sql").open() as grants:
        subprocess.run(
            [
                "docker",
                "exec",
                "-i",
                "-e",
                "BOARD_APP_PASSWORD",
                "supabase_db_" + project,
                "psql",
                "-Xq",
                "-v",
                "ON_ERROR_STOP=1",
                "-U",
                "postgres",
                "-d",
                "postgres",
            ],
            env=BASE | {"BOARD_APP_PASSWORD": password},
            stdin=grants,
            check=True,
        )
    return status["DB_URL"].replace("postgres:postgres@", f"board_app:{password}@")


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


def client_env(port: int, auth_url: str, key: str) -> dict[str, str]:
    if (
        not key.startswith("sb_publishable_")
        or not key.removeprefix("sb_publishable_")
        or not key.isascii()
        or not key.isprintable()
        or " " in key
    ):
        raise SystemExit("Expected a Supabase publishable key")
    return BASE | {
        "BOARD_URL": f"http://127.0.0.1:{port}",
        "BOARD_SUPABASE_URL": auth_url,
        "BOARD_SUPABASE_PUBLISHABLE_KEY": key,
    }


def ready_file() -> Path:
    directory = ROOT / "data"
    if directory.is_symlink():
        raise SystemExit("Refusing a symbolic link at data")
    return directory / "local-api.ready"


@contextmanager
def publish_server(key: str):
    # Publish only after our child has bound the port. Keep the lock until exit
    # so a stale file after a crash never authorizes a different local service.
    path = ready_file()
    path.parent.mkdir(mode=0o700, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as ready:
        fcntl.flock(ready, fcntl.LOCK_EX)
        ready.write(key)
        ready.flush()
        os.replace(ready.name, path)
        try:
            yield
        finally:
            path.unlink(missing_ok=True)


def desktop_env() -> dict[str, str]:
    # No Docker socket, migrations, password rotation or privileged CLI output.
    try:
        fd = os.open(ready_file(), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except OSError:
        raise SystemExit(START_SERVER) from None
    with os.fdopen(fd) as ready:
        info = os.fstat(fd)
        if (
            not stat.S_ISREG(info.st_mode)
            or info.st_uid != os.getuid()
            or info.st_mode & 0o077
        ):
            raise SystemExit("Unsafe local API readiness file")
        try:
            fcntl.flock(ready, fcntl.LOCK_SH | fcntl.LOCK_NB)
        except BlockingIOError:
            pass
        else:
            raise SystemExit(START_SERVER)
        key = ready.read(1024)

    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=3)
    try:
        connection.request("GET", "/healthz")
        response = connection.getresponse()
        if response.status != 200 or response.read(3) != b"ok":
            raise SystemExit(START_SERVER)
    except (OSError, http.client.HTTPException):
        raise SystemExit(START_SERVER) from None
    finally:
        connection.close()
    return client_env(PORT, AUTH_URL, key)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("test", "combined", "server", "desktop"))
    mode = parser.parse_args().mode
    target = Path(os.getenv("CARGO_TARGET_DIR", "target")) / (
        "debug" if mode == "test" else "release"
    )
    if mode == "desktop":
        desktop = target / "collaborative-board-desktop"
        os.execve(desktop, [desktop], desktop_env())
    # Only the API owner can migrate and rotate the runtime password.
    with (ROOT / "supabase/config.jsonc").open() as config:
        if mode != "test":
            try:
                fcntl.flock(config, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise SystemExit("The local API launcher is already running") from None
        run(mode, target)


def run(mode: str, target: Path) -> None:
    test = mode == "test"
    binary = target / "collaborative-board-server"
    # Check before rotating the runtime password or starting any services.
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(("127.0.0.1", 0 if test else PORT))
        except OSError as error:
            raise SystemExit(f"Cannot bind the local API port: {error}") from None
        port = probe.getsockname()[1]
    with stack(test) as (status, project):
        client = client_env(port, status["API_URL"], status["PUBLISHABLE_KEY"])
        bucket = "board-artifacts"
        backend = client | {
            "DATABASE_URL": migrate(binary, status, project),
            "BOARD_BIND": f"127.0.0.1:{port}",
            "BOARD_S3_ENDPOINT": status["STORAGE_S3_URL"],
            "BOARD_S3_BUCKET": bucket,
            "BOARD_S3_REGION": status["S3_PROTOCOL_REGION"],
            "BOARD_S3_ACCESS_KEY_ID": status["S3_PROTOCOL_ACCESS_KEY_ID"],
            "BOARD_S3_SECRET_ACCESS_KEY": status["S3_PROTOCOL_ACCESS_KEY_SECRET"],
        }
        with server(binary, backend, port) as process:
            if test:
                test_env = client | {
                    "BOARD_S3_BUCKET": bucket,
                    "SUPABASE_SERVICE_ROLE_KEY": status["SERVICE_ROLE_KEY"],
                }
                subprocess.run(
                    [sys.executable, "-B", "tests/supabase.py"],
                    env=test_env,
                    check=True,
                )
            else:
                print("Supabase Studio at", status["STUDIO_URL"], flush=True)
                if mode == "server":
                    with publish_server(status["PUBLISHABLE_KEY"]):
                        print(
                            "API ready. Run ./scripts/start-local.sh desktop "
                            "in another terminal.",
                            flush=True,
                        )
                        raise SystemExit(process.wait())
                subprocess.run(
                    [target / "collaborative-board-desktop"], env=client, check=True
                )


if __name__ == "__main__":
    os.chdir(ROOT)
    os.umask(0o077)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
