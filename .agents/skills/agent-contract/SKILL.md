---
name: agent-contract
description: Add or review a Collaborative Board operation shared by REST and MCP. Use for changes to agent tools, authorization, event cursors, retries, context or handoffs.
---

# Check a shared operation

1. Find the operation in the [contract](../../../docs/specs/agents.md) and identify its [acceptance case](../../../docs/specs/mvp.md). Write a caller example with actor, scope, payload and expected result.
2. Trace both adapters to the same application operation. Derive identity from credentials. Keep wire conversions and error mapping at the edges.
3. Test both entrances with equivalent principals in a disposable workspace. Compare stable resource IDs, error codes, visible events and stored state. Include a second tenant and a revoked principal.
4. For writes, simulate a lost response. Retry through the other transport with the same key. Expect one mutation and one event. Change the payload under that key and expect a conflict.
5. For reads, page across a concurrent write. Check that the cursor resumes correctly and rechecks access. For bounded context, verify citations, truncation and omitted counts.
6. Update the public schemas and the contract together. Identify any missing transport or database coverage in the handoff.
