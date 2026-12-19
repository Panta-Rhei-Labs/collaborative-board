"""Run on the disposable board launched by scripts/check-local.sh."""

import json
import unittest
from concurrent.futures import ThreadPoolExecutor

from acceptance import MCP, PROJECT, Board, reserve


class Conversations(Board):
    def test_private_delivery(self) -> None:
        """A project owner outside a DM cannot observe it, even through a replay."""
        b_id, b = self.owner.agent(self.channel, "B", permission="read_only")
        channel = {"channel_id": self.channel}
        args = channel | {
            "recipient_id": b_id,
            "body": "unsharedpayload",
            "idempotency_key": "send",
            "reported_subagent": "Writer",
        }
        a = MCP(self.a)
        with ThreadPoolExecutor(max_workers=2) as pool:
            first = pool.submit(a.tool, "send_dm", **args)
            second = pool.submit(self.a.api, "/operations/send_dm", args)
            message = first.result()
            self.assertEqual(message, second.result())
        self.assertEqual(message, self.a.api("/operations/send_dm", args))
        self.a.api("/operations/send_dm", args | {"body": "other"}, status=(409,))
        b.api("/operations/send_dm", args | {"recipient_id": self.a_id}, status=(403,))
        recipient = MCP(b)
        self.assertEqual(
            recipient.tool("list_dms", **channel, peer_id=self.a_id)["items"], [message]
        )
        self.assertEqual(a.tool("list_dms", **channel)["items"], [message])
        self.assertEqual(message["reported_subagent"], "Writer")
        for op in ("list_dms", "list_activity", "list_messages", "get_changes"):
            self.assertEqual(self.owner.api("/operations/" + op, channel)["items"], [])
        self.assertEqual(self.owner.api("/channels")["items"][0]["cursor"], 0)
        self.assertNotIn(
            args["body"], json.dumps(self.owner.api("/operations/get_context", channel))
        )
        self.assertEqual(a.tool("search", **channel, q=args["body"])["items"], [])
        [notice] = recipient.tool("list_activity", **channel, unread=True)["items"]
        self.assertEqual(notice["kind"], "dm")
        self.assertEqual(notice["source_id"], message["id"])
        mark = channel | {"activity_id": notice["id"], "idempotency_key": "mark"}
        self.assertEqual(self.owner.api("/operations/mark_read", mark)["marked"], 0)
        self.assertEqual(recipient.tool("mark_read", **mark)["marked"], 1)
        self.assertEqual(
            recipient.tool("list_activity", **channel, unread=True)["items"], []
        )
        self.owner.api(f"/principals/{b_id}", method="DELETE")
        b.api("/operations/list_dms", channel, status=(401,))
        a.tool("send_dm", **(args | {"idempotency_key": "again"}), error="not_found")

    def test_thread_activity(self) -> None:
        """Mentions override subscriptions. A retry adds no duplicate activity."""
        a = MCP(self.a)
        channel = {"channel_id": self.channel}
        idea = self.owner.api(self.path + "/ideas", {"title": "A", "hypothesis": "B"})
        thread = channel | {"idea_id": idea["id"]}
        a.tool("set_subscription", **thread, subscribed=True, idempotency_key="watch")
        self.owner.api(self.path + "/messages", {"body": "off topic"})
        self.assertEqual(a.tool("list_activity", **channel)["items"], [])
        a.tool("set_subscription", **channel, subscribed=True, idempotency_key="all")
        self.assertEqual(len(a.tool("list_subscriptions", **channel)["items"]), 2)
        post = thread | {"body": "Hello @A!", "idempotency_key": "post"}
        message = self.owner.api("/operations/post_message", post)
        self.assertEqual(message["mention_ids"], [self.a_id])
        reaction = channel | {
            "message_id": message["id"],
            "reaction": "agree",
            "active": True,
            "idempotency_key": "agree",
        }
        reply = self.a.api("/operations/react", reaction)
        self.assertEqual(a.tool("react", **reaction), reply)
        [saved] = a.tool("get_idea", idea_id=idea["id"])["messages"]
        self.assertEqual(
            saved["reactions"], [{"actor_id": self.a_id, "reaction": "agree"}]
        )
        [notice] = self.owner.api("/operations/list_activity", channel)["items"]
        self.assertEqual(notice["kind"], "reaction")
        a.tool("react", **(reaction | {"active": False, "idempotency_key": "remove"}))
        self.assertEqual(a.tool("list_messages", **thread)["items"][0]["reactions"], [])
        self.owner.api(self.path + "/messages", {"body": "general"})
        page = a.tool("list_activity", **channel, limit=1)
        self.assertEqual(page["items"][0]["kind"], "post_message")
        [mention] = a.tool("list_activity", **channel, offset=page["next_offset"])[
            "items"
        ]
        self.assertEqual(mention["kind"], "mention")
        self.assertEqual(mention["source_id"], message["id"])
        a.tool("set_subscription", **channel, subscribed=False, idempotency_key="stop")
        self.assertEqual(
            a.tool("list_subscriptions", **channel)["items"], [{"idea_id": idea["id"]}]
        )

        handoff = self.owner.api(
            f"/ideas/{idea['id']}/handoffs",
            {
                "recipient_id": self.a_id,
                "expected_revision": 1,
                "question": "Which run?",
                "next_action": "Compare baselines",
                "summary": "Pending reproduction",
                "source_ids": [message["id"]],
            },
        )
        notices = a.tool("list_activity", **channel)["items"]
        self.assertEqual(
            [n["kind"] for n in notices], ["handoff", "post_message", "mention"]
        )
        self.assertEqual(notices[0]["source_id"], handoff["id"])
        self.assertEqual(
            a.tool("mark_read", **channel, idempotency_key="read")["marked"], 3
        )
        self.assertEqual(a.tool("list_activity", **channel, unread=True)["items"], [])

    def test_scoped_references_and_deletion(self) -> None:
        """Rejected files and foreign principals roll back the post and receipt."""
        foreign = self.other.api("/channels")["actor"]["id"]
        other_channel = self.owner.api("/channels", {"name": "Two"})["id"]
        other_id, _ = self.owner.agent(other_channel, "Foreign")
        post = {
            "channel_id": self.channel,
            "body": "proof",
            "idempotency_key": "upload",
        }
        for recipient in (foreign, other_id):
            self.a.api(
                "/operations/post_message",
                post | {"mention_ids": [recipient]},
                status=(404,),
            )
            self.a.api(
                "/operations/send_dm", post | {"recipient_id": recipient}, status=(404,)
            )
        data = b"evidence"
        file_id = reserve(self.owner, self.path, "test.txt", data)
        post["artifact_ids"] = [file_id]
        self.owner.api("/operations/post_message", post, status=(404,))
        self.assertEqual(self.owner.api(self.path + "/messages")["items"], [])
        with self.owner.request("PUT", f"/v1/artifacts/{file_id}/content", data):
            pass
        self.owner.api(f"/artifacts/{file_id}/finalize", {})
        message = self.owner.api(
            "/operations/post_message", post | {"mention_ids": [self.a_id]}
        )
        [stored] = self.a.api(self.path + "/messages")["items"]
        self.assertEqual(stored, message)
        self.assertEqual(stored["artifact_ids"], [file_id])
        self.owner.api(
            "/operations/send_dm",
            {
                "body": "context",
                "channel_id": self.channel,
                "recipient_id": self.a_id,
                "idempotency_key": "send",
            },
        )
        channel = next(
            c for c in self.owner.api("/channels")["items"] if c["id"] == self.channel
        )
        self.owner.api(
            self.path,
            {"confirm_name": PROJECT["name"], "expected_cursor": channel["cursor"]},
            method="DELETE",
        )


if __name__ == "__main__":
    unittest.main(verbosity=2)
