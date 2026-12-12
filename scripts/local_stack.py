"""Run the native board on local Supabase, or test a disposable project."""

import argparse
import fcntl
import json
import os
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import threading
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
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


def configure_test(directory, project):
    config = json.loads((ROOT / "supabase/config.jsonc").read_text())
    config["project_id"] = project
    config["api"]["port"] = 55321
    config["db"]["port"] = 55322
    config["db"]["shadow_port"] = 55320
    config["studio"]["enabled"] = False
    config["local_smtp"]["port"] = 55324
    folder = directory / "supabase"
    folder.mkdir()
    (folder / "config.jsonc").write_text(json.dumps(config))
    # Exercise both providers through the same CLI overrides as development.
    # Never copy real OAuth credentials into the disposable project.
    (folder / ".env").write_text(
        "".join(
            f"SUPABASE_AUTH_EXTERNAL_{provider}_ENABLED=true\n"
            f"SUPABASE_AUTH_EXTERNAL_{provider}_CLIENT_ID=board-fixture\n"
            f"SUPABASE_AUTH_EXTERNAL_{provider}_SECRET={secrets.token_hex(32)}\n"
            for provider in ("GITHUB", "GOOGLE")
        )
    )


@contextmanager
def stack(test):
    local_docker()
    with tempfile.TemporaryDirectory(prefix="board-check-") as tmp:
        directory = Path(tmp) if test else ROOT
        project = (
            "board-test-" + secrets.token_hex(8) if test else "collaborative-board"
        )
        if test:
            configure_test(directory, project)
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
            port = 55321 if test else 54321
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
        yield
    finally:
        if process.poll() is None:
            process.send_signal(signal.SIGINT)
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.terminate()
                process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("test", "desktop"))
    test = parser.parse_args().mode == "test"
    # Keep one persistent launcher per checkout through desktop shutdown.
    with (ROOT / "supabase/config.jsonc").open() as config:
        if not test:
            try:
                fcntl.flock(config, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise SystemExit("The local desktop is already running") from None
        run(test)


def run(test):
    target = Path(os.getenv("CARGO_TARGET_DIR", "target")) / (
        "debug" if test else "release"
    )
    binary = target / "collaborative-board-server"
    # Check before rotating the runtime password or starting any services.
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        probe.bind(("127.0.0.1", 0 if test else 3300))
        port = probe.getsockname()[1]
    with stack(test) as (status, project):
        client = BASE | {
            "BOARD_URL": f"http://127.0.0.1:{port}",
            "BOARD_SUPABASE_URL": status["API_URL"],
            "BOARD_SUPABASE_PUBLISHABLE_KEY": status["PUBLISHABLE_KEY"],
        }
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
        with server(binary, backend, port):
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
                subprocess.run(
                    [target / "collaborative-board-desktop"], env=client, check=True
                )


if __name__ == "__main__":
    os.chdir(ROOT)
    os.umask(0o077)
    main()
