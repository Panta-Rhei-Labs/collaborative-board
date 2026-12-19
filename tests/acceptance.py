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
from datetime import datetime, timedelta
from pathlib import Path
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
        headers = {}
        if key is not None or (method != "GET" and not path.startswith("/operations/")):
            headers["Idempotency-Key"] = key or str(uuid.uuid4())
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

    def principals(self) -> dict[str, dict]:
        return {row["id"]: row for row in self.api("/principals")["items"]}

    def agent(self, channel_id: str, name: str, **options: str) -> tuple[str, "Client"]:
        record = self.api(
            "/principals",
            {"name": name, "role": "agent", "channel_id": channel_id, **options},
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

    def join_member(self, invitation: dict) -> Client:
        return Client(self.owner.port, invitation["token"])


class Identity(Board):
    def test_isolation(self) -> None:
        """M1. Same-named projects do not confer access across workspaces or channels."""
        Client(self.owner.port, "").api("/channels", status=(401,))
        self.owner.api(
            "/channels", {"name": "other-project", "context": "Scoped away from A"}
        )
        self.owner.api(
            "/principals", {"name": "unscoped", "role": "agent"}, status=(400,)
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

    def test_directory(self) -> None:
        """M1/M7. Conditional reads retain both lists, actor scope and cursors."""
        self.owner.api("/channels", {"name": "hidden"})
        self.a.api("/directory?wait=21", status=(400,))
        with self.a.request("GET", "/v1/directory") as response:
            tag = response.headers["ETag"]
            directory = json.load(response)
        self.assertEqual(directory["channels"], self.a.api("/channels"))
        self.assertEqual(directory["principals"], self.a.api("/principals"))
        self.assertEqual(
            [c["id"] for c in directory["channels"]["items"]], [self.channel]
        )
        headers = {"If-None-Match": tag}
        self.other.api(
            f"/channels/{self.control}/messages", {"body": "other workspace"}
        )
        start = time.monotonic()
        with self.a.request(
            "GET", "/v1/directory?wait=1", headers=headers, status=(304,)
        ) as response:
            self.assertGreaterEqual(time.monotonic() - start, 0.9)
            self.assertEqual(response.read(), b"")
            self.assertEqual(response.headers["ETag"], tag)
        # A write between waits is visible without another notification.
        self.owner.api(self.path + "/messages", {"body": "new"})
        with self.a.request("GET", "/v1/directory", headers=headers) as response:
            self.assertNotEqual(response.headers["ETag"], tag)
            self.assertEqual(json.load(response)["channels"]["items"][0]["cursor"], 1)

    def test_directory_wait(self) -> None:
        """M2/M7. REST and MCP commits wake idle readers, including on revocation."""
        agent = MCP(self.a)

        def wait(client: Client, tag: str, status: int) -> dict:
            with client.request(
                "GET",
                "/v1/directory?wait=7",
                headers={"If-None-Match": tag},
                status=(status,),
            ) as response:
                return json.load(response)

        with ThreadPoolExecutor(max_workers=1) as executor:
            for change in ("post", "invite", "revoke"):
                client = self.a if change == "revoke" else self.owner
                with client.request("GET", "/v1/directory") as response:
                    tag = response.headers["ETag"]
                    previous = json.load(response)
                pending = executor.submit(
                    wait, client, tag, 401 if change == "revoke" else 200
                )
                time.sleep(0.15)
                self.assertFalse(pending.done())
                if change == "post":
                    agent.tool(
                        "post_message",
                        channel_id=self.channel,
                        body="wake",
                        idempotency_key="wake",
                    )
                    current = pending.result(timeout=4)
                    self.assertEqual(current["channels"]["items"][0]["cursor"], 1)
                elif change == "invite":
                    self.owner.api(
                        "/principals", {"role": "member", "name": "New member"}
                    )
                    current = pending.result(timeout=4)
                    self.assertEqual(current["channels"], previous["channels"])
                    self.assertIn(
                        "New member",
                        [p["name"] for p in current["principals"]["items"]],
                    )
                else:
                    self.owner.api(f"/principals/{self.a_id}", method="DELETE")
                    self.assertEqual(
                        pending.result(timeout=4)["error"], "unauthenticated"
                    )

    def test_cursor_and_revocation(self) -> None:
        """M7. Reconnect after a gap and revoke a stream while the client is live."""
        first = {"context": "Before the disconnect", "expected_cursor": 0}
        self.a.api(self.path, first, method="PATCH", status=(403,))
        saved = self.owner.api(self.path, first, method="PATCH", key="update")
        self.assertEqual(
            self.owner.api(self.path, first, method="PATCH", key="update"), saved
        )
        self.assertEqual(
            self.owner.api(self.path, first, method="PATCH", status=(409,))["error"],
            "stale_revision",
        )
        self.assertEqual(
            self.owner.api(
                self.path,
                first | {"context": "Changed"},
                method="PATCH",
                key="update",
                status=(409,),
            )["error"],
            "key_conflict",
        )
        self.a.api(self.path + "/changes?after=999", status=(410,))
        original = self.a.api(self.path + "/changes?after=0")
        self.assertEqual([change["result"] for change in original["items"]], [saved])
        mark = original["cursor"]
        missed = [
            self.owner.api(
                self.path,
                {"context": label, "expected_cursor": mark + i},
                method="PATCH",
            )
            for i, label in enumerate(("One", "Two"))
        ]
        replay = self.a.api(self.path + f"/changes?after={mark}")
        self.assertEqual([e["result"] for e in replay["items"]], missed)
        self.assertEqual(
            self.a.api(self.path + f"/changes?after={replay['cursor']}")["items"], []
        )
        with self.a.request(
            "GET", "/v1" + self.path + "/events", headers={"Last-Event-ID": str(mark)}
        ) as stream:
            self.assertEqual(stream.headers.get_content_type(), "text/event-stream")
            self.assertEqual([event(stream) for _ in missed], replay["items"])
            self.owner.api(f"/principals/{self.a_id}", method="DELETE")
            self.owner.api(
                self.path,
                {
                    "context": "Must not reach revoked session",
                    "expected_cursor": replay["cursor"],
                },
                method="PATCH",
            )
            self.assertIsNone(event(stream))
        self.a.api(self.path, first, method="PATCH", key="update", status=(401,))
        self.a.api(self.path + f"/changes?after={mark}", status=(401,))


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
    def test_delete_racing_post(self) -> None:
        """A successful post invalidates the confirmation or loses to deletion."""
        start = threading.Barrier(2, timeout=10)

        def post() -> dict:
            start.wait()
            return self.owner.api(
                self.path + "/messages", {"body": "Latest"}, status=(200, 201, 404)
            )

        with ThreadPoolExecutor(1) as workers:
            writer = workers.submit(post)
            start.wait()
            deletion = self.owner.api(
                self.path,
                {"confirm_name": PROJECT["name"], "expected_cursor": 0},
                method="DELETE",
                status=(200, 409),
            )
            message = writer.result()
        if deletion.get("deleted"):
            self.assertEqual(message["error"], "not_found")
        else:
            self.assertEqual(deletion["error"], "stale_cursor")
            self.assertIn("id", message)
            self.assertEqual(self.owner.api("/channels")["items"][0]["cursor"], 1)

    def test_permanent_project_deletion(self) -> None:
        """Only the owner can remove a confirmed, unchanged project and its files."""
        member = self.join_member(
            self.owner.api(
                "/principals",
                {
                    "name": "Scoped",
                    "role": "member",
                    "channel_id": self.channel,
                },
            )
        )
        confirm = {"confirm_name": PROJECT["name"], "expected_cursor": 0}
        for caller in [member, self.a]:
            caller.api(self.path, confirm, method="DELETE", status=(403,))
        self.other.api(self.path, confirm, method="DELETE", status=(404,))
        self.owner.api(
            self.path,
            confirm | {"confirm_name": "wrong"},
            method="DELETE",
            status=(400,),
        )
        first = self.a.api(self.path + "/ideas", {"title": "Base", "hypothesis": "H"})[
            "id"
        ]
        second = self.a.api(
            self.path + "/ideas",
            {
                "title": "Child",
                "hypothesis": "H",
                "links": [{"object_id": first, "relation": "derived_from"}],
            },
        )["id"]
        self.a.api(self.path + "/messages", {"idea_id": first, "body": "Result"})
        self.a.api(
            f"/ideas/{second}/experiments", {"summary": "Done", "outcome": "completed"}
        )
        self.a.api(
            f"/ideas/{first}/handoffs",
            {
                "recipient_id": self.owner.api("/channels")["actor"]["id"],
                "question": "Next?",
                "next_action": "Compare",
                "source_ids": [first],
                "expected_revision": 1,
            },
        )
        file_id = reserve(self.a, self.path, "trial.txt", b"abc", idea_id=first)
        content = f"/v1/artifacts/{file_id}/content"
        with self.a.request("PUT", content, b"abc"):
            pass
        self.a.api(f"/artifacts/{file_id}/finalize", {})
        reserve(self.a, self.path, "pending.txt", b"abc")
        self.a.api(
            self.path + "/artifacts",
            {"filename": "external", "external_uri": "https://example.org/file"},
        )
        self.owner.api(self.path, confirm, method="DELETE", status=(409,))
        with self.owner.request("GET", content) as response:
            self.assertEqual(response.read(), b"abc")
        confirm["expected_cursor"] = self.owner.api("/channels")["items"][0]["cursor"]
        sibling = self.owner.api("/channels", {"name": "keep"})["id"]
        result = self.owner.api(self.path, confirm, method="DELETE")
        self.assertEqual(
            result, {"id": self.channel, "deleted": True, "files_queued": 2}
        )
        self.owner.api(self.path, confirm, method="DELETE", status=(404,))
        self.assertEqual(
            [c["id"] for c in self.owner.api("/channels")["items"]], [sibling]
        )
        self.assertEqual(self.other.api("/channels")["items"][0]["id"], self.control)
        for caller in [member, self.a]:
            caller.api("/channels", status=(401,))
        self.owner.api(f"/ideas/{first}", status=(404,))
        self.owner.api(self.path + "/changes", status=(404,))
        with self.owner.request("GET", content, status=(404,)):
            pass
        self.assertNotEqual(self.owner.api("/channels", PROJECT)["id"], self.channel)
        if os.getenv("BOARD_STORAGE") and not os.getenv("BOARD_S3_BUCKET"):
            key = (
                Path(os.environ["BOARD_STORAGE"])
                / self.owner.api("/channels")["actor"]["workspace_id"]
                / self.channel
                / file_id
            )
            for _ in range(50):
                if not key.exists():
                    break
                time.sleep(0.1)
            self.assertFalse(key.exists())

    def test_shared_and_private_versions(self) -> None:
        """M1/M3/M7. Broken uploads are invisible. Published bytes are immutable."""
        data = b"baseline = 72\n"
        file_id = reserve(self.owner, self.path, "baseline.toml", data)
        self.assertNotIn(
            "baseline.toml", json.dumps(self.a.api(self.path + "/changes"))
        )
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


class MCP:
    """Streamable HTTP in stateless JSON mode with the negotiated protocol."""

    def __init__(self, client: Client) -> None:
        self.client = client
        self.headers = {"Accept": "application/json, text/event-stream"}
        result = self.rpc(
            "initialize",
            {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "acceptance", "version": "1.0"},
            },
        )
        self.headers["MCP-Protocol-Version"] = result["protocolVersion"]
        initialized = {"jsonrpc": "2.0", "method": "notifications/initialized"}
        with client.request(
            "POST", "/mcp", initialized, headers=self.headers, status=(202,)
        ):
            pass

    def rpc(self, method: str, params: dict) -> dict:
        request_id = str(uuid.uuid4())
        envelope = {
            "jsonrpc": "2.0",
            "id": request_id,
            "method": method,
            "params": params,
        }
        with self.client.request(
            "POST", "/mcp", envelope, headers=self.headers
        ) as response:
            message = json.load(response)
        if message.get("id") != request_id or "result" not in message:
            raise AssertionError(
                f"Invalid response to {method}: {message.get('error', {}).get('code')}"
            )
        return message["result"]

    def catalog(self) -> set[str]:
        return {tool["name"] for tool in self.rpc("tools/list", {})["tools"]}

    def tool(self, name: str, *, error: str | None = None, **args: object) -> dict:
        result = self.rpc("tools/call", {"name": name, "arguments": args})
        obj = result["structuredContent"]
        if bool(result.get("isError")) != bool(error) or obj.get("error") != error:
            raise AssertionError(
                f"{name} returned error {obj.get('error')}, expected {error}"
            )
        return obj


READ_TOOLS = {
    "list_activity",
    "list_subscriptions",
    "list_dms",
    "mark_read",
    "set_subscription",
    "list_channels",
    "list_principals",
    "list_messages",
    "get_context",
    "search",
    "list_ideas",
    "get_idea",
    "list_artifacts",
    "get_artifact",
    "get_changes",
}
CONTRIBUTOR_TOOLS = READ_TOOLS | {
    "react",
    "send_dm",
    "post_message",
    "create_idea",
    "update_idea",
    "link_ideas",
}
RESEARCH_TOOLS = CONTRIBUTOR_TOOLS | {
    "record_experiment",
    "upload_artifact",
    "finalize_artifact",
    "handoff",
}


class Collaboration(Board):
    def test_connection_projects(self) -> None:
        """One connection, different project permissions, aliases and workers."""
        second = self.owner.api("/channels", {"name": "Second"})["id"]
        hidden = self.owner.api("/channels", {"name": "Private"})["id"]
        private_id, _ = self.owner.agent(hidden, "Private agent")
        path = f"/principals/{self.a_id}/projects/"
        grant = {"permission": "contributor", "alias": "Kernel Researcher"}
        agent = MCP(self.a)
        self.a.api(path + second, grant, method="PUT", status=(403,))
        self.other.api(path + self.control, grant, method="PUT", status=(404,))
        self.owner.api(path + self.control, grant, method="PUT", status=(404,))
        self.owner.api(
            path + second, grant | {"alias": "bad\nname"}, method="PUT", status=(400,)
        )
        self.owner.api(
            path + second, grant | {"permission": "owner"}, method="PUT", status=(400,)
        )
        for _ in range(2):
            result = self.owner.api(path + second, grant, method="PUT")
            self.assertNotIn("token", result)
        self.owner.api(
            path + self.channel, grant | {"alias": "Architect"}, method="PUT"
        )
        channels = agent.tool("list_channels")
        self.assertEqual(channels, self.a.api("/directory")["channels"])
        self.assertEqual(channels["actor"]["id"], self.a_id)
        self.assertEqual(
            {c["id"]: c["alias"] for c in channels["items"]},
            {self.channel: "Architect", second: "Kernel Researcher"},
        )
        self.assertEqual(agent.catalog(), CONTRIBUTOR_TOOLS)
        self.assertNotIn(private_id, self.a.principals())
        _, reader = self.owner.agent(self.channel, "Observer", permission="read_only")
        self.assertNotIn(second, json.dumps(reader.api("/directory")))
        agent.tool("get_context", channel_id=hidden, error="not_found")
        agent.tool(
            "post_message",
            channel_id=hidden,
            body="No",
            idempotency_key="no",
            error="not_found",
        )

        def post(worker: str) -> dict:
            return agent.tool(
                "post_message",
                channel_id=second,
                body="Run",
                reported_subagent=worker,
                idempotency_key=worker,
            )

        with ThreadPoolExecutor(3) as pool:
            results = list(pool.map(post, ["CUDA", "Memory", "Analyst"]))
        self.assertEqual({r["actor_id"] for r in results}, {self.a_id})
        posts = f"/channels/{second}/messages"
        payload = {"body": "Run", "reported_subagent": "CUDA"}
        self.assertEqual(self.a.api(posts, payload, key="CUDA"), results[0])
        self.a.api(posts, payload | {"body": "Changed"}, key="CUDA", status=(409,))
        self.assertEqual(self.a.api(self.path + "/messages")["items"], [])
        self.a.api(self.path + "/messages", payload)
        self.owner.api(path + second, {"permission": "read_only"}, method="PUT")
        changes = agent.tool("get_changes", channel_id=second, after=0)["items"]
        self.assertEqual(len(changes), 3)
        self.assertEqual({e["project_alias"] for e in changes}, {"Kernel Researcher"})
        self.assertEqual(
            {e["reported_subagent"] for e in changes}, {"CUDA", "Memory", "Analyst"}
        )
        self.assertEqual(
            agent.tool("get_changes", channel_id=self.channel, after=0)["items"][0][
                "project_alias"
            ],
            "Architect",
        )
        self.a.api(posts, payload, key="CUDA", status=(403,))
        agent.tool(
            "post_message",
            channel_id=second,
            idempotency_key="CUDA",
            **payload,
            error="forbidden",
        )
        self.owner.api(path + second, method="DELETE")
        self.a.api(posts, status=(404,))
        self.owner.api(path + self.channel, method="DELETE", status=(409,))
        self.assertEqual(
            agent.tool("list_channels")["actor"]["channel_id"], self.channel
        )
        self.a.api(self.path + "/messages", payload)

    def test_concurrent_grant_removal(self) -> None:
        """Two owner requests cannot silently remove the last project."""
        second = self.owner.api("/channels", {"name": "Second"})["id"]
        base = f"/principals/{self.a_id}/projects/"
        self.owner.api(base + second, {"permission": "read_only"}, method="PUT")
        barrier = threading.Barrier(2)

        def remove(project: str) -> dict:
            barrier.wait(timeout=5)
            return self.owner.api(base + project, method="DELETE", status=(200, 409))

        with ThreadPoolExecutor(2) as pool:
            results = list(pool.map(remove, [self.channel, second]))
        self.assertCountEqual([r.get("error") for r in results], [None, "last_project"])
        remaining = self.a.api("/channels")["items"]
        self.assertEqual(len(remaining), 1)
        self.assertNotIn(remaining[0]["id"], [r.get("channel_id") for r in results])

    def test_handoff_requires_recipient_grant(self) -> None:
        """An agent visible in another channel cannot receive this idea."""
        second = self.owner.api("/channels", {"name": "Second"})["id"]
        idea = self.owner.api(
            f"/channels/{second}/ideas", {"title": "Test", "hypothesis": "H"}
        )
        path = f"/ideas/{idea['id']}/handoffs"
        body = {
            "recipient_id": self.a_id,
            "expected_revision": idea["revision"],
            "question": "Ready?",
            "next_action": "Review",
            "source_ids": [idea["id"]],
        }
        self.owner.api(path, body, status=(404,))
        self.a.api(f"/ideas/{idea['id']}", status=(404,))
        self.owner.api(
            f"/principals/{self.a_id}/projects/{second}",
            {"permission": "contributor"},
            method="PUT",
        )
        self.owner.api(path, body)
        self.assertEqual(
            MCP(self.a).tool("get_idea", idea_id=idea["id"])["owner_id"], self.a_id
        )

    def test_shared_connection_lifecycle(self) -> None:
        """Deleting one project preserves sibling grants. Rotation covers both."""
        second = self.owner.api("/channels", {"name": "Second"})["id"]
        path = f"/principals/{self.a_id}/projects/{second}"
        self.owner.api(path, {"permission": "researcher"}, method="PUT")
        blob = reserve(self.a, f"/channels/{second}", "data", b"abc")
        self.owner.api(path, {"permission": "read_only"}, method="PUT")
        with self.a.request(
            "PUT", f"/v1/artifacts/{blob}/content", b"abc", status=(403,)
        ):
            pass
        rotated = self.owner.api(f"/principals/{self.a_id}/rotate", {})
        self.a.api("/channels", status=(401,))
        current = Client(self.owner.port, rotated["token"])
        self.assertEqual(len(current.api("/channels")["items"]), 2)
        self.owner.api(
            self.path,
            {"confirm_name": PROJECT["name"], "expected_cursor": 0},
            method="DELETE",
        )
        self.assertEqual(MCP(current).catalog(), READ_TOOLS)
        self.assertEqual(current.api("/channels")["actor"]["channel_id"], second)
        self.owner.api(f"/principals/{self.a_id}", method="DELETE")
        current.api("/channels", status=(401,))

    def test_subagent_claims(self) -> None:
        """Labels identify work within the same authenticated, project-scoped agent."""
        agent = MCP(self.a)
        named = {"reported_subagent": "Forest tuner"}
        idea = agent.tool(
            "create_idea",
            channel_id=self.channel,
            title="Trees",
            hypothesis="H",
            idempotency_key="trees",
            **named,
        )
        self.assertEqual(idea["creator_id"], self.a_id)
        self.assertEqual(idea["reported_subagent"], "Forest tuner")
        message = {
            "reported_subagent": "Reviewer",
            "body": "Measure recall",
            "idea_id": idea["id"],
        }
        posted = self.a.api(self.path + "/messages", message, key="same")
        self.assertEqual(
            agent.tool(
                "post_message",
                channel_id=self.channel,
                idempotency_key="same",
                **message,
            ),
            posted,
        )
        agent.tool(
            "post_message",
            channel_id=self.channel,
            idempotency_key="same",
            error="key_conflict",
            **(message | named),
        )
        self.assertEqual(posted["actor_id"], self.a_id)
        self.assertEqual(posted["reported_subagent"], "Reviewer")
        self.owner.api(self.path + "/messages", message, status=(403,))
        for bad in ("", "bad\nname", "x" * 49, 3):
            self.a.api(
                self.path + "/messages",
                message | {"reported_subagent": bad},
                status=(400,),
            )
        update = agent.tool(
            "update_idea",
            idea_id=idea["id"],
            status="in_progress",
            expected_revision=1,
            idempotency_key="edit",
            reported_subagent="Editor",
        )
        self.assertEqual(update["reported_subagent"], "Forest tuner")
        details = self.owner.api("/ideas/" + idea["id"])
        self.assertEqual(details["messages"][0]["reported_subagent"], "Reviewer")
        context = agent.tool("get_context", channel_id=self.channel)
        labels = {r.get("reported_subagent") for r in context["items"]}
        self.assertTrue({"Forest tuner", "Reviewer"} <= labels)
        changes = self.owner.api(self.path + "/changes")["items"]
        self.assertEqual(
            [e["reported_subagent"] for e in changes],
            ["Forest tuner", "Reviewer", "Editor"],
        )
        self.assertEqual({e["actor_id"] for e in changes}, {self.a_id})
        self.assertEqual(
            [c["id"] for c in agent.tool("list_channels")["items"]], [self.channel]
        )

    def test_operation_parity(self) -> None:
        """A lost response can be retried through either adapter with the same JSON."""
        agent = MCP(self.a)
        path = "/operations/post_message"
        args = {"channel_id": self.channel, "body": "Run 1", "idempotency_key": "op-1"}
        # A misplaced DM must fail closed, including on compatibility routes.
        dm = args | {"recipient_id": self.owner.api("/channels")["actor"]["id"]}
        for endpoint in (path, self.path + "/messages"):
            self.a.api(endpoint, dm, status=(400,))
            self.a.api(endpoint + "?recipient_id=mistake", args, status=(400,))
        with self.assertRaisesRegex(AssertionError, "Invalid response to tools/call: -32602"):
            agent.tool("post_message", **dm)
        self.assertEqual(self.owner.api(self.path + "/messages")["items"], [])
        self.a.api(path, args | {"actor_id": "unknown"}, status=(400,))
        self.a.api(path, args, key="conflicting", status=(400,))
        self.a.api("/operations/delete_project", {}, status=(404,))
        self.a.api("/operations/list_channels", {"workspace_id": "other"}, status=(400,))
        post = self.a.api(path, args)
        self.assertEqual(agent.tool("post_message", **args), post)
        conflict = self.a.api(path, args | {"body": "Different"}, status=(409,))
        self.assertEqual(conflict["error"], "key_conflict")
        other = args | {"body": "Run 2", "idempotency_key": "op-2"}
        self.assertEqual(agent.tool("post_message", **other), self.a.api(path, other))
        page = self.a.api("/operations/get_changes", {"channel_id": self.channel})
        self.assertEqual(len(page["items"]), 2)
        self.assertEqual(page, agent.tool("get_changes", channel_id=self.channel))
        self.other.api(path, args, status=(404,))
        self.owner.api(f"/principals/{self.a_id}", method="DELETE")
        self.a.api(path, args, status=(401,))

    def test_protocol_boundary(self) -> None:
        """M1. MCP authenticates discovery, rejects foreign origins and scopes tools."""
        request = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
        with Client(self.owner.port, "").request(
            "POST", "/mcp", request, status=(401,)
        ):
            pass
        agent = MCP(self.a)
        with self.a.request(
            "POST",
            "/mcp",
            request,
            headers=agent.headers | {"Host": "other.example.invalid"},
            status=(403,),
        ):
            pass
        if os.environ.get("BOARD_PUBLIC_HOST") == "board.example.invalid":
            with self.a.request(
                "POST",
                "/mcp",
                request,
                headers=agent.headers | {"Host": "board.example.invalid"},
                status=(200,),
            ) as response:
                self.assertIn("tools", json.load(response)["result"])
        with self.a.request(
            "POST",
            "/mcp",
            request,
            headers=agent.headers | {"Origin": "https://example.invalid"},
            status=(403,),
        ):
            pass
        self.assertEqual(agent.catalog(), RESEARCH_TOOLS)
        agent.tool("get_context", channel_id=self.control, error="not_found")
        self.owner.api(f"/principals/{self.a_id}", method="DELETE")
        with self.a.request(
            "POST", "/mcp", request, headers=agent.headers, status=(401,)
        ):
            pass

    def test_agent_permissions(self) -> None:
        """M1. Discovery, REST and direct MCP calls enforce the same grant."""
        owner_id = self.owner.api("/channels")["actor"]["id"]
        default = self.owner.principals()[self.a_id]
        self.assertEqual(default["sponsor_id"], owner_id)
        self.assertEqual(default["permission"], "researcher")
        self.assertIsNone(default["last_seen_at"])
        MCP(self.a).tool("list_channels")
        seen = self.owner.principals()[self.a_id]["last_seen_at"]
        # Python 3.10 needs the numeric UTC offset.
        normalized = seen.replace("Z", "+00:00")
        self.assertEqual(datetime.fromisoformat(normalized).utcoffset(), timedelta(0))

        reader_id, reader = self.owner.agent(
            self.channel, "Reader", permission="read_only"
        )
        observer = MCP(reader)
        self.assertEqual(observer.catalog(), READ_TOOLS)
        roster = {row["id"]: row for row in observer.tool("list_principals")["items"]}
        self.assertEqual(roster[reader_id]["permission"], "read_only")
        self.assertFalse(
            any("token" in row or "token_hash" in row for row in roster.values())
        )
        self.assertNotIn(reader_id, self.other.principals().keys())
        observer.tool("get_context", channel_id=self.channel)
        observer.tool("get_context", channel_id=self.control, error="not_found")
        posts = self.path + "/messages"
        denied = reader.api(posts, {"body": "Blocked"}, status=(403,))
        self.assertEqual(denied["error"], "forbidden")
        observer.tool(
            "post_message",
            channel_id=self.channel,
            body="Blocked",
            idempotency_key="blocked",
            error="forbidden",
        )
        self.assertEqual(reader.api(posts)["items"], [])

        _, writer = self.owner.agent(self.channel, "Writer", permission="contributor")
        contributor = MCP(writer)
        self.assertEqual(contributor.catalog(), CONTRIBUTOR_TOOLS)
        idea = writer.api(
            self.path + "/ideas", {"title": "Replay", "hypothesis": "Helps"}
        )
        trial = {"outcome": "completed", "summary": "Not permitted"}
        denied = writer.api(f"/ideas/{idea['id']}/experiments", trial, status=(403,))
        self.assertEqual(denied["error"], "forbidden")
        contributor.tool(
            "record_experiment",
            idea_id=idea["id"],
            idempotency_key="trial",
            error="forbidden",
            **trial,
        )
        reference = {"filename": "run.txt", "external_uri": "s3://bucket/run"}
        writer.api(self.path + "/artifacts", reference, status=(403,))
        contributor.tool(
            "upload_artifact",
            channel_id=self.channel,
            idempotency_key="file",
            error="forbidden",
            **reference,
        )
        changes = observer.tool("get_changes", channel_id=self.channel, after=0)
        self.assertEqual(
            [row["operation"] for row in changes["items"]], ["create_idea"]
        )

        file_id = reserve(self.owner, self.path, "run.txt", b"trial")
        content = f"/v1/artifacts/{file_id}/content"
        with writer.request("PUT", content, b"trial", status=(403,)):
            pass

    def test_agent_sponsorship_and_rotation(self) -> None:
        """M1. Rotation keeps attribution. Removing a sponsor disables their agents."""
        grant = {"role": "agent", "channel_id": self.channel, "name": "Delegate"}
        self.owner.api("/principals", grant | {"permission": "admin"}, status=(400,))
        human = {"role": "member", "name": "Sponsor", "channel_id": self.channel}
        for options in ({"permission": "read_only"}, {"sponsor_id": self.a_id}):
            self.owner.api("/principals", human | options, status=(400,))
        foreign = self.other.api("/channels")["actor"]["id"]
        for invalid in (foreign, self.a_id):
            self.owner.api(
                "/principals", grant | {"sponsor_id": invalid}, status=(404,)
            )

        invitation = self.owner.api("/principals", human)
        sponsor = invitation["id"]
        member = self.join_member(invitation)
        self.assertEqual(member.api("/channels")["actor"]["id"], sponsor)
        second = self.owner.api("/channels", {"name": "unrelated"})["id"]
        sponsored = grant | {"sponsor_id": sponsor, "permission": "contributor"}
        self.owner.api("/principals", sponsored | {"channel_id": second}, status=(404,))
        member.api("/principals", sponsored, status=(403,))
        record = self.owner.api("/principals", sponsored)
        agent_id = record["id"]
        previous = Client(self.owner.port, record["token"])
        agent = MCP(previous)
        message = agent.tool(
            "post_message",
            channel_id=self.channel,
            body="Evidence",
            idempotency_key="post",
        )
        rotate = f"/principals/{agent_id}/rotate"
        self.owner.api(f"/principals/{sponsor}/rotate", {}, status=(404,))
        self.owner.api(
            f"/principals/{agent_id}/projects/{second}",
            {"permission": "read_only"}, method="PUT", status=(404,),
        )
        self.other.api(rotate, {}, status=(404,))
        member.api(rotate, {}, status=(403,))
        previous.api(rotate, {}, status=(403,))
        replacement = self.owner.api(rotate, {})
        self.assertEqual(replacement["id"], agent_id)
        current = Client(self.owner.port, replacement["token"])
        rotated = MCP(current)
        self.assertEqual(rotated.catalog(), CONTRIBUTOR_TOOLS)
        self.assertEqual(self.owner.principals()[agent_id]["sponsor_id"], sponsor)
        posts = self.path + "/messages"
        self.assertEqual(current.api(posts, {"body": "Evidence"}, key="post"), message)
        current.api(f"/channels/{second}/messages", status=(404,))
        self.assert_unauthorized(previous, agent.headers)

        # A handoff back to the sponsor must not prevent revoking the grant.
        _, researcher = self.owner.agent(self.channel, "Researcher", sponsor_id=sponsor)
        idea = researcher.api(
            self.path + "/ideas", {"title": "Race", "hypothesis": "Can we reproduce?"}
        )
        start = threading.Barrier(2)

        def handoff() -> dict:
            start.wait()
            return researcher.api(
                f"/ideas/{idea['id']}/handoffs",
                {
                    "recipient_id": sponsor,
                    "expected_revision": idea["revision"],
                    "question": "Repeat?",
                    "next_action": "Check baseline",
                    "source_ids": [message["id"]],
                },
                status=(200, 201, 401, 404, 409),
            )

        with ThreadPoolExecutor() as pool:
            result = pool.submit(handoff)
            start.wait()
            self.owner.api(f"/principals/{sponsor}", method="DELETE")
            self.assertIn(
                result.result().get("error"),
                (None, "unauthenticated", "not_found", "recipient_busy"),
            )
        researcher.api("/channels", status=(401,))
        self.assert_unauthorized(current, rotated.headers)
        self.owner.api(rotate, {}, status=(404,))
        self.owner.api("/principals", sponsored, status=(404,))
        self.assertNotIn(agent_id, self.owner.principals().keys())
        history = self.a.api(posts)["items"]
        self.assertEqual(
            [(row["id"], row["actor_id"]) for row in history],
            [(message["id"], agent_id)],
        )

    def assert_unauthorized(self, client: Client, headers: dict) -> None:
        client.api("/channels", status=(401,))
        request = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
        with client.request("POST", "/mcp", request, headers=headers, status=(401,)):
            pass

    def test_handoff(self) -> None:
        """M2–M6. Two trials, immutable evidence, a disagreement and a fresh agent."""
        _, b = self.owner.agent(self.channel, "B")
        c_id, c = self.owner.agent(self.channel, "C")
        agent = MCP(self.a)
        context = agent.tool("get_context", channel_id=self.channel, max_tokens=4000)
        self.assertIn(PROJECT["context"], json.dumps(context))
        original = agent.tool(
            "create_idea",
            channel_id=self.channel,
            title="Random replay",
            hypothesis="Random replay improves retention.",
            idempotency_key="idea-1",
        )["id"]
        reply = self.owner.api(
            self.path + "/messages", {"idea_id": original, "body": "Run twice."}
        )
        self.assertEqual(reply["actor_id"], self.owner.api("/channels")["actor"]["id"])
        trial = {
            "summary": "Retention 75%",
            "outcome": "completed",
            "metrics": [{"name": "retention", "value": 75, "unit": "percent"}],
            "source_revision": "fixture-v1",
        }
        first = agent.tool(
            "record_experiment", idea_id=original, idempotency_key="trial-1", **trial
        )
        second = agent.tool(
            "record_experiment", idea_id=original, idempotency_key="trial-2", **trial
        )

        # The caller loses the result after commit, then retries through REST.
        experiments = f"/ideas/{original}/experiments"
        self.assertEqual(self.a.api(experiments, trial, key="trial-2"), second)
        conflict = self.a.api(
            experiments, trial | {"summary": "Different"}, key="trial-2", status=(409,)
        )
        self.assertEqual(conflict["error"], "key_conflict")
        self.assertNotEqual(first["id"], second["id"])
        parent = agent.tool("get_idea", idea_id=original)
        self.assertEqual([m["id"] for m in parent["messages"]], [reply["id"]])
        self.assertCountEqual(
            [e["id"] for e in parent["experiments"]], [first["id"], second["id"]]
        )

        data = b'{"retention":75}'
        file_id = reserve(
            self.a,
            self.path,
            "metrics.json",
            data,
            idea_id=original,
            experiment_id=second["id"],
        )
        with self.a.request("PUT", f"/v1/artifacts/{file_id}/content", data):
            pass
        published = agent.tool(
            "finalize_artifact", artifact_id=file_id, idempotency_key="publish-1"
        )
        self.assertEqual(
            self.a.api(f"/artifacts/{file_id}/finalize", {}, key="publish-1"), published
        )
        events = self.owner.api(self.path + "/changes?after=0")["items"]
        self.assertEqual(
            [e["operation"] for e in events],
            [
                "create_idea",
                "post_message",
                "record_experiment",
                "record_experiment",
                "upload_artifact",
                "finalize_artifact",
            ],
        )

        reviewer = MCP(b)
        files = reviewer.tool(
            "list_artifacts", channel_id=self.channel, idea_id=original
        )["items"]
        self.assertEqual(
            [(f["id"], f["experiment_id"]) for f in files], [(file_id, second["id"])]
        )
        child = reviewer.tool(
            "create_idea",
            channel_id=self.channel,
            title="Selective replay",
            hypothesis="High-loss samples help.",
            links=[{"relation": "derived_from", "object_id": original}],
            idempotency_key="idea-1",
        )["id"]
        finding = "Selective replay fell to 65%"
        evidence = reviewer.tool(
            "record_experiment",
            idea_id=child,
            summary=finding,
            outcome="completed",
            idempotency_key="trial-1",
        )
        reviewer.tool(
            "link_ideas",
            idea_id=child,
            object_id=original,
            relation="contradicts",
            idempotency_key="link-1",
        )
        inspected = self.owner.api(f"/ideas/{child}")
        self.assertCountEqual(
            [(x["relation"], x["object_id"]) for x in inspected["links"]],
            [("derived_from", original), ("contradicts", original)],
        )
        self.assertEqual(inspected["latest_result"], finding)
        relation = {"channel_id": self.channel, "relation": "contradicts"}
        related = reviewer.tool("search", **relation)
        self.assertCountEqual([row["id"] for row in related["items"]], [original, child])
        query = relation | {"q": "elective"}
        matches = self.owner.api("/operations/search", query)
        self.assertEqual(reviewer.tool("search", **query), matches)
        self.assertCountEqual(
            [row["id"] for row in matches["items"]], [child, evidence["id"]]
        )
        question = "Can mixing reduce forgetting?"
        summary = "Selective sampling underperformed the baseline."
        reviewer.tool(
            "handoff",
            idea_id=child,
            recipient_id=c_id,
            expected_revision=inspected["revision"],
            question=question,
            summary=summary,
            next_action="Try mixed sampling.",
            source_ids=[evidence["id"], second["id"]],
            idempotency_key="handoff-1",
        )
        self.assertEqual(self.owner.api(f"/ideas/{child}")["owner_id"], c_id)

        # Only the channel ID and credential cross into the fresh client.
        successor = MCP(c)
        bounded = successor.tool(
            "get_context", channel_id=self.channel, max_tokens=4000
        )
        serialized = json.dumps(
            bounded, ensure_ascii=False, separators=(",", ":")
        ).encode()
        self.assertEqual(bounded["tokenizer"], "utf8_bytes")
        self.assertLessEqual(len(serialized), 4000)
        for reference in [
            PROJECT["context"],
            question,
            summary,
            finding,
            evidence["id"],
            second["id"],
        ]:
            self.assertIn(reference.encode(), serialized)
        short = successor.tool("get_context", channel_id=self.channel, max_tokens=512)
        self.assertGreater(short["omitted"], 0)
        self.assertIsNotNone(short["next_offset"])
        proposal = successor.tool(
            "create_idea",
            channel_id=self.channel,
            title="Mixed replay",
            hypothesis="Combine both samples.",
            links=[{"relation": "derived_from", "object_id": child}],
            idempotency_key="idea-1",
        )
        self.assertEqual(
            self.owner.api(f"/ideas/{proposal['id']}")["links"][0]["object_id"], child
        )


if __name__ == "__main__":
    stages = [
        ("core", Identity),
        ("research", Research),
        ("files", Files),
        ("all", Collaboration),
    ]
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
