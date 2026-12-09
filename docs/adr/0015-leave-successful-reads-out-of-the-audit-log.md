# ADR-0015: Leave successful reads out of the audit log

Date: 2026-12-08
Status: Accepted

## Context

ADR-0006 records every agent attempt before its action runs, and the Inbox shows every audit entry. Agents search and read notes many times per session, so the Inbox filled with rows like "Cursor · Search notes · Succeeded" every few minutes. Those rows buried the entries the owner needs to see: writes, deletions, notifications, transfers, and refusals. The owner chose to audit only what is sensitive.

A successful read inside OS changes nothing, and the agent already sees what it read. Refusals and failures still matter: a refusal shows a connection reaching outside its grant, and a failure shows something going wrong.

## Decision

A tool can declare itself **quiet**. The gate still authorizes every call to a quiet tool against its grant, in the same transaction and lock order as any other call. It writes an audit entry only when the call is refused, has invalid input, or fails. A successful call leaves no audit entry, no Inbox row, and no live update.

Tools are audited unless they declare otherwise, so a new tool fails closed into the audit log. A tool may be quiet only when it changes nothing and its only result is the answer it returns to the calling agent. Today that is `search_notes`, `get_note`, `list_note_tags`, `read_note_attachment`, and `list_spaces`. `download_note_attachment` stays audited because its link lets whoever holds it fetch the bytes outside the call, and every write stays audited. Processing the operator set up for the whole installation doesn't make a tool sensitive: `search_notes` may send its query text to the embedding provider, under the same acceptance ADR-0012 records for sending every note's text there.

Because a quiet call has no side effect, the gate does not open its entry before the action runs. When the action fails, times out, or panics, the detached task that ran it writes the failed entry afterwards, even if the agent has already disconnected, taking the next Inbox position in its own transaction as ADR-0014 requires.

## Consequences

- The Inbox shows writes, notifications, transfers, refusals, and failures, and no successful reads.
- No record shows what a connection read successfully. If a connection's token leaks, the Inbox can't tell the owner which notes it read. Revoking the connection still ends its access.
- A quiet call that crashes before finishing leaves nothing behind instead of an interrupted entry. Nothing changed, so nothing is lost.
- A failed entry for a quiet call can be lost if the database rejects the write after the action ran. The gate logs the error.
- A quiet call still takes an Inbox position in its authorization transaction, so positions can skip numbers. "Mark all as read" compares positions and doesn't need them to be consecutive.
- Approvals (#20) must open an entry for a quiet call that waits on the user, because a pending approval lives on its audit entry.

## Alternatives considered

- **Record quiet calls but hide them from the Inbox.** This keeps a full trail, but hidden entries are never read, so ADR-0014's retention would never delete them, and the audit log would grow without bound. Marking them read at insert would break ADR-0014's rule that only the user marks entries read.
- **Group repeated calls into one Inbox row.** It reduces the clutter without removing it, and every call still costs an insert and a live update.
- **Open the entry before a quiet call and delete it on success.** It keeps ADR-0006's write-first order, but every read would insert and delete a row, and the Inbox would flash an in-progress row for each read.

## References

- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [ADR-0012](0012-semantic-notes-search-with-openrouter-adapter-and-portable-vectors.md)
- [ADR-0014](0014-read-inbox-entries-and-delete-them-after-a-retention-period.md)
