"""Run against a fresh disposable server with BOARD_URL and BOARD_ADMIN_TOKEN.

    uv run --no-project tests/acceptance.py [--stage core|research|files|all]

Creates synthetic workspaces. No hosted services, browser, local user configuration,
database credentials or third-party Python packages are used.
"""

import argparse
import http.client
import json
import os
import sys
import time
import unittest
import uuid
from contextlib import contextmanager
from dataclasses import dataclass, field
from typing import Iterator
from urllib.parse import urlsplit


@dataclass(frozen=True)
class Client:
    port: int
    token: str = field(repr=False)

    @classmethod
    def bootstrap(cls) -> "Client":
        # Never send credentials through an environment proxy or follow redirects.
        url = urlsplit(os.environ.get("BOARD_URL", ""))
        token = os.environ.get("BOARD_ADMIN_TOKEN", "")
        if (
            url.scheme != "http"
            or url.hostname != "127.0.0.1"
            or not url.port
            or url.username is not None
            or url.path not in ("", "/")
            or url.query
            or url.fragment
            or not token
        ):
            raise SystemExit(
                "Use BOARD_URL=http://127.0.0.1:<port> and a disposable BOARD_ADMIN_TOKEN"
            )
        return cls(url.port, token)

    @contextmanager
    def request(
        self,
        method: str,
        path: str,
        body: dict | bytes | None = None,
        *,
        status: tuple[int, ...] = (200, 201, 204),
        headers: dict[str, str] | None = None,
    ) -> Iterator[http.client.HTTPResponse]:
        fields = {"Authorization": f"Bearer {self.token}"} if self.token else {}
        if isinstance(body, dict):
            body = json.dumps(body).encode()
            fields["Content-Type"] = "application/json"
        elif isinstance(body, bytes):
            fields["Content-Type"] = "application/octet-stream"
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            conn.request(method, path, body, fields | (headers or {}))
            with conn.getresponse() as response:
                if response.status not in status:
                    raise AssertionError(
                        f"{method} {path} returned {response.status}, expected {status}"
                    )
                yield response
        finally:
            conn.close()

    def api(
        self,
        path: str,
        body: dict | None = None,
        *,
        method: str | None = None,
        key: str | None = None,
        status: tuple[int, ...] = (200, 201, 204),
    ) -> dict:
        method = method or ("GET" if body is None else "POST")
        headers = (
            {} if method == "GET" else {"Idempotency-Key": key or str(uuid.uuid4())}
        )
        with self.request(
            method, "/v1" + path, body, headers=headers, status=status
        ) as response:
            data = response.read()
            return json.loads(data) if data else {}

    def provision(self, label: str) -> "Client":
        workspace = self.api(
            "/workspaces", {"name": f"{label}-{uuid.uuid4().hex[:8]}", "owner": "Owner"}
        )
        return Client(self.port, workspace["token"])

    def agent(self, channel_id: str, name: str) -> tuple[str, "Client"]:
        record = self.api(
            "/principals", {"name": name, "role": "agent", "channel_id": channel_id}
        )
        return record["id"], Client(self.port, record["token"])


def event(stream: http.client.HTTPResponse) -> dict | None:
    """Read one JSON event, skipping SSE comments and keepalives. None means EOF."""
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        line = stream.readline()
        if not line:
            return None
        if line.startswith(b"data:"):
            return json.loads(line[5:])
    raise AssertionError("Stream did not emit a change or terminate")


PROJECT = {
    "name": "continual-learning",
    "context": "Does replay beat the 72% retention baseline?",
}


class Board(unittest.TestCase):
    def setUp(self) -> None:
        admin = Client.bootstrap()
        self.owner = admin.provision("Lab")
        self.other = admin.provision("Control")
        self.channel = self.owner.api("/channels", PROJECT)["id"]
        self.path = f"/channels/{self.channel}"
        self.control = self.other.api(
            "/channels", PROJECT | {"context": "Independent control"}
        )["id"]
        self.a_id, self.a = self.owner.agent(self.channel, "A")

    def test_isolation(self) -> None:
        """M1. Same-named projects do not confer access across workspaces or channels."""
        Client(self.owner.port, "").api("/channels", status=(401,))
        self.owner.api(
            "/channels", {"name": "other-project", "context": "Scoped away from A"}
        )
        visible = self.a.api("/channels")
        self.assertEqual([row["id"] for row in visible["items"]], [self.channel])
        self.assertEqual(visible["actor"]["id"], self.a_id)
        self.assertEqual(visible["items"][0]["context"], PROJECT["context"])
        self.a.api(
            "/principals", {"name": "unauthorized", "role": "member"}, status=(403,)
        )
        self.other.api(self.path + "/changes?after=0", status=(404,))
        with self.other.request("GET", "/v1" + self.path + "/events", status=(404,)):
            pass
        self.owner.api(f"/principals/{self.a_id}", method="DELETE")
        self.a.api("/channels", status=(401,))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--stage", default="core", choices=["core"])
    parser.parse_args()
    Client.bootstrap()
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(Board)
    sys.exit(not unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful())
