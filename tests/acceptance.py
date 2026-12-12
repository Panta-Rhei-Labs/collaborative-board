"""Run against a fresh disposable server with BOARD_URL and BOARD_ADMIN_TOKEN.

    uv run --no-project tests/acceptance.py [--stage core|research|files|all]

Creates synthetic workspaces. No hosted services, browser, local user configuration,
database credentials or third-party Python packages are used.
"""

import argparse
import hashlib
import http.client
import json
import os
import sys
import threading
import time
import unittest
import uuid
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import dataclass, field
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


class Identity(Board):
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


class Research(Board):
    def test_atomic_graph_and_edits(self) -> None:
        """M4. Concurrent reverse links and revisions each yield one durable winner."""
        ideas = self.path + "/ideas"
        first, second = [
            self.owner.api(ideas, {"title": title, "hypothesis": "Improves retention"})
            for title in ("Random", "Selective")
        ]
        a, b = first["id"], second["id"]
        self.other.api(f"/ideas/{a}", status=(404,))
        self.other.api(self.path + "/search?q=Random", status=(404,))
        self.other.api(self.path + "/messages", {"body": "Cross-scope"}, status=(404,))
        self.assertEqual(
            self.other.api(f"/channels/{self.control}/search?q=Random")["items"], []
        )
        before = self.owner.api(self.path + "/changes?after=0")["cursor"]
        self.owner.api(
            ideas,
            {
                "title": "Must roll back",
                "hypothesis": "Invalid parent",
                "links": [
                    {"relation": "combines", "object_id": oid}
                    for oid in (a, str(uuid.uuid4()))
                ],
            },
            status=(404,),
        )
        self.assertEqual(len(self.owner.api(ideas)["items"]), 2)

        start = threading.Barrier(2, timeout=10)

        def link(pair: tuple[str, str]) -> dict:
            subject, parent = pair
            start.wait()
            return self.owner.api(
                f"/ideas/{subject}/links",
                {
                    "relation": "derived_from",
                    "object_id": parent,
                },
                status=(200, 201, 422),
            )

        with ThreadPoolExecutor(2) as workers:
            links = list(workers.map(link, [(a, b), (b, a)]))
        self.assertCountEqual(
            [item.get("error") for item in links], [None, "lineage_cycle"]
        )
        self.assertEqual(
            sum(len(idea["links"]) for idea in self.owner.api(ideas)["items"]), 1
        )

        revision = self.owner.api(f"/ideas/{a}")["revision"]

        def edit(status: str) -> dict:
            start.wait()
            return self.owner.api(
                f"/ideas/{a}",
                {
                    "status": status,
                    "expected_revision": revision,
                },
                method="PATCH",
                status=(200, 409),
            )

        with ThreadPoolExecutor(2) as workers:
            edits = list(workers.map(edit, ["in_progress", "rejected"]))
        self.assertCountEqual(
            [row.get("error") for row in edits], [None, "stale_revision"]
        )
        winner = next(row for row in edits if "error" not in row)
        current = self.owner.api(f"/ideas/{a}")
        self.assertEqual(current["revision"], revision + 1)
        self.assertEqual(current["status"], winner["status"])
        changes = self.owner.api(self.path + f"/changes?after={before}")
        self.assertEqual(
            [e["operation"] for e in changes["items"]], ["link_ideas", "update_idea"]
        )

    def test_cursor_and_revocation(self) -> None:
        """M7. Reconnect after a gap and revoke a stream while the client is live."""
        messages = self.path + "/messages"
        self.a.api(messages, {"body": "Before the disconnect"})
        mark = self.a.api(self.path + "/changes?after=0")["cursor"]
        missed = [
            self.owner.api(messages, {"body": body})["id"] for body in ("One", "Two")
        ]
        replay = self.a.api(self.path + f"/changes?after={mark}")
        self.assertEqual([e["result"]["id"] for e in replay["items"]], missed)
        self.assertEqual(
            self.a.api(self.path + f"/changes?after={replay['cursor']}")["items"], []
        )
        with self.a.request(
            "GET", "/v1" + self.path + "/events", headers={"Last-Event-ID": str(mark)}
        ) as stream:
            self.assertEqual(stream.headers.get_content_type(), "text/event-stream")
            self.assertEqual([event(stream) for _ in missed], replay["items"])
            self.owner.api(f"/principals/{self.a_id}", method="DELETE")
            self.owner.api(messages, {"body": "Must not reach revoked session"})
            self.assertIsNone(event(stream))
        self.a.api(messages, status=(401,))
        self.a.api(self.path + f"/changes?after={mark}", status=(401,))


def reserve(
    client: Client, channel_path: str, filename: str, data: bytes, **scope: str
) -> str:
    metadata = {
        "filename": filename,
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        **scope,
    }
    return client.api(channel_path + "/artifacts", metadata)["id"]


class Files(Board):
    def test_shared_and_private_versions(self) -> None:
        """M1/M3/M7. Broken uploads are invisible. Published bytes are immutable."""
        data = b"baseline = 72\n"
        file_id = reserve(self.owner, self.path, "baseline.toml", data)
        path = f"/artifacts/{file_id}"
        content = f"/v1{path}/content"
        with self.owner.request("PUT", content, b"baseline = 99\n", status=(400,)):
            pass
        self.assertEqual(self.a.api(self.path + "/artifacts")["items"], [])
        with self.a.request("GET", content, status=(404,)):
            pass
        with self.owner.request("PUT", content, data):
            pass
        with self.a.request("GET", content, status=(404,)):
            pass
        self.owner.api(path + "/finalize", {})
        self.assertEqual(
            [a["id"] for a in self.a.api(self.path + "/artifacts")["items"]], [file_id]
        )
        with self.owner.request("PUT", content, data, status=(409,)):
            pass
        with self.a.request("GET", content) as response:
            self.assertEqual(response.read(), data)
        self.other.api(path, status=(404,))
        with self.other.request("GET", content, status=(404,)):
            pass
        self.owner.api(f"/principals/{self.a_id}", method="DELETE")
        self.a.api(path, status=(401,))
        with self.a.request("GET", content, status=(401,)):
            pass


if __name__ == "__main__":
    stages = [("core", Identity), ("research", Research), ("files", Files)]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--stage", default=stages[-1][0], choices=[name for name, _ in stages]
    )
    args = parser.parse_args()
    Client.bootstrap()
    suite = unittest.TestSuite()
    for name, tests in stages:
        suite.addTests(unittest.defaultTestLoader.loadTestsFromTestCase(tests))
        if name == args.stage:
            break
    sys.exit(not unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful())
