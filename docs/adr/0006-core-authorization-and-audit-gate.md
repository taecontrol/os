# ADR-0006: Authorize and audit every agent action through a two-transaction gate

Date: 2026-12-05
Status: Accepted

## Context

Every agent capability in OS must authorize against its user's grant, fail closed outside it, and leave an audit record before any side effect runs. Future modules will add more capabilities, and #20 will introduce `ask` approvals on the same grants and Inbox.

Holding a database transaction open while calling an external service (such as Apple's push service) blocks locks and exhausts the connection pool. Conversely, running the action before writing the audit row risks an unrecorded side effect if the process crashes or the database write fails. If an MCP client cancels its HTTP request mid-flight while the side effect is already running, dropping the handler future leaves the audit row unfinished even though the push may have reached the phone.

## Decision

Every capability enters Core through a single two-transaction gate:

1. **Transaction 1 (authorize and open):** Lock the connection and its grant row in the database, verify connection liveness (`revoked_at`, `expires_at`, and `ALLOWED_CLIENTS`) and the grant mode, and commit either a terminal refusal or an open audit entry (`outcome = NULL`, `finished_at = NULL`) together with the capability's valid payload. If this commit fails, the action never runs.
2. **Detached execution and Transaction 2 (record outcome):** Run the side effect and the closing update (`WHERE outcome IS NULL`) inside a detached task with a bounded execution budget, while the MCP handler awaits its result. If the client disconnects, the task still finishes and writes the final outcome.
3. **Read-time interrupted state:** An audit entry that remains open past the execution budget plus a grace window (120 seconds) is displayed as interrupted at read time rather than mutated by a background sweeper.

Authentication refusals for known revoked, expired, or blocked connections also write a refused audit entry (with no capability) without reading the request body; unknown bearer tokens write nothing so unauthenticated traffic cannot flood the audit log.

Grant storage already supports `allow`, `ask`, and `deny` (with no row meaning denied) so #20 needs no schema rewrite. Until #20 lands, `ask` fails closed in the gate and is not settable from the UI.

## Consequences

- No side effect can happen without a durable audit row committed first, and no database lock is held across external network I/O.
- Revoking a connection or removing a grant serializes cleanly against in-flight authorization checks in PostgreSQL.
- An audit entry whose process died before Transaction 2 stays open in the database and reads as interrupted after 120 seconds, honestly signaling that the external effect is unconfirmed.
- Every future capability implements the gate's attempt interface instead of writing its own authorization or audit code.

## Alternatives considered

- **Single transaction around the external call.** Simpler, but holds database locks and connections across multi-second network I/O and fails under slow push servers.
- **Run the action inside the request future.** Drops the closing write when an MCP client cancels its request, leaving false interrupted entries for completed deliveries.
- **Audit after the action finishes.** Risks unrecorded side effects whenever the server crashes or loses database connectivity after calling the external service.

## References

- [ADR-0004](0004-serve-mcp-with-rmcp-and-authorize-agents-with-own-oauth-server.md)
- [Issue #34](https://github.com/taecontrol/os/issues/34)
- [ADR-0015](0015-leave-successful-reads-out-of-the-audit-log.md) leaves successful calls to quiet tools out of the audit log.
