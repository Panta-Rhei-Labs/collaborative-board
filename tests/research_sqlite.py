"""Exercise the SQLite research model on scripts/check-local.sh's disposable board."""

import unittest

from acceptance import MCP, Board


class ResearchSQLite(Board):
    def idea(self, title: str, *links: tuple[str, str]) -> str:
        return self.owner.api(
            self.path + "/ideas",
            {
                "title": title,
                "hypothesis": "Use paired trials",
                "links": [
                    {"relation": kind, "object_id": parent} for kind, parent in links
                ],
            },
        )["id"]

    def test_diamond_lineage_and_overlay(self) -> None:
        """Reject a transitive cycle through a merge, allow contradictory evidence."""
        root = self.idea("Baseline")
        a = self.idea("Branch A", ("derived_from", root))
        b = self.idea("Branch B", ("inspired_by", root))
        merge = self.idea("Combined", ("combines", a), ("combines", b))
        agent = MCP(self.a)
        edge = {
            "idea_id": root,
            "object_id": merge,
            "relation": "derived_from",
            "idempotency_key": "edge",
        }
        agent.tool("link_ideas", **edge, error="lineage_cycle")
        # A failed write leaves neither an edge nor a receipt.
        edge["relation"] = "contradicts"
        link = self.a.api("/operations/link_ideas", edge)
        self.assertEqual(link, agent.tool("link_ideas", **edge))
        self.assertEqual(link["revision"], 2)
        for relation, ids in [
            ("contradicts", [root, merge]),
            ("combines", [a, b, merge]),
            ("derived_from", [a, root]),
        ]:
            query = {"channel_id": self.channel, "relation": relation}
            found = self.a.api("/operations/search", query)
            self.assertEqual(found, agent.tool("search", **query))
            self.assertCountEqual([x["id"] for x in found["items"]], ids)
            self.other.api("/operations/search", query, status=(404,))

    def test_summary_retry_and_evidence_search(self) -> None:
        """The summary and cited experiment survive retry across HTTP and MCP."""
        parent = self.idea("Baseline")
        child = self.idea("Rerun", ("replicates", parent))
        agent = MCP(self.a)
        recipient, client = self.owner.agent(self.channel, "B")
        run = agent.tool(
            "record_experiment",
            idea_id=child,
            summary="Lower variance",
            metrics=[{"name": "latency", "unit": "ms", "value": 12.5}],
            source_revision="rev-938",
            outcome="completed",
            idempotency_key="trial",
        )
        args = {
            "idea_id": child,
            "recipient_id": recipient,
            "expected_revision": 1,
            "summary": "Reproduced on CPU",
            "question": "Does this transfer?",
            "next_action": "Validate on GPU",
            "source_ids": [parent, run["id"]],
            "idempotency_key": "transfer",
        }
        transfer = agent.tool("handoff", **args)
        self.assertEqual(self.a.api("/operations/handoff", args), transfer)
        self.a.api("/operations/handoff", args | {"summary": "Changed"}, status=(409,))
        successor = MCP(client)
        card = successor.tool("get_idea", idea_id=child)
        self.assertEqual(card["owner_id"], recipient)
        self.assertEqual(card["handoffs"], [transfer])
        self.assertEqual(card["experiments"], [run])
        snapshot = successor.tool(
            "get_context", channel_id=self.channel, sections=["handoffs"]
        )
        [summary] = snapshot["items"]
        self.assertEqual(summary["summary"], args["summary"])
        self.assertEqual(summary["source_ids"], args["source_ids"])
        for text, record in [
            ("REPRODUC", transfer),
            ("rev-938", run),
            ("latency", run),
        ]:
            query = {"channel_id": self.channel, "q": text, "relation": "replicates"}
            [hit] = successor.tool("search", **query)["items"]
            self.assertEqual(hit["id"], record["id"])
            query["relation"] = "contradicts"
            self.assertEqual(self.owner.api("/operations/search", query)["items"], [])

    def test_literal_search_reindex_and_rollback(self) -> None:
        """FTS syntax is literal, including quotes. Short terms bypass trigrams."""
        idea = self.idea('Q4 says "30%_gain"')
        agent = MCP(self.a)

        def hits(text: str) -> list[str]:
            result = agent.tool("search", channel_id=self.channel, q=text)
            return [row["id"] for row in result["items"]]

        for text in ["q4", "%_g", '"30%_gain"', "paired"]:
            self.assertEqual(hits(text), [idea])
        self.assertEqual(hits('x" OR *'), [])
        agent.tool(
            "update_idea",
            idea_id=idea,
            expected_revision=1,
            hypothesis="Measure cold starts",
            idempotency_key="edit",
        )
        self.assertEqual(hits("paired"), [])
        self.assertEqual(hits("cold"), [idea])
        self.owner.api(
            self.path + "/ideas",
            {
                "title": "Transient",
                "hypothesis": "Rollback",
                "links": [{"relation": "derived_from", "object_id": "absent"}],
            },
            status=(404,),
        )
        self.assertEqual(hits("Transient"), [])
        self.owner.api(f"/principals/{self.a_id}", method="DELETE")
        self.a.api("/operations/search", {"channel_id": self.channel, "q": "cold"}, status=(401,))


if __name__ == "__main__":
    unittest.main(verbosity=2)
