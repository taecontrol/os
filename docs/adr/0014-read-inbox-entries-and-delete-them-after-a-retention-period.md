# ADR-0014: Mark Inbox entries read and delete them after a retention period

Date: 2026-12-08
Status: Accepted

## Context

Every agent attempt leaves an audit entry, and the Inbox shows every audit entry. Until now the audit log only grew: rows left it only when their user or connection was deleted. The owner wants to mark entries as read, mark everything read at once, and have read entries disappear for good after a while, including their audit entry.

Two forces shape the design. First, deleting audit rows is irreversible and weakens ADR-0006's record of what agents did, so the rule for what may be deleted must be narrow, owned in one place, and fail closed. Second, "mark all as read" must not mark an entry the user never saw. PostgreSQL assigns `bigserial` ids when a row is inserted, not when it commits, so an entry with a lower id can become visible after the user saw the list. Any boundary built from ids or timestamps can then mark, and later delete, an entry the user never saw.

## Decision

An entry is read once its user opens it in OS or marks all as read. Only the user can do it, through session routes; agents have no way to mark entries. Loading or prefetching a page never marks anything. The first read sets the time; reading again keeps it.

Each user has an Inbox position counter. Every audit insert takes the next position in the same transaction, and takes it first, before any other lock. The counter's row lock makes a user's positions follow commit order: a second attempt waits until the first commits or rolls back. "Mark all as read" sends the newest position the screen showed and marks every unread entry at or below it, including older pages. An entry committed later always has a higher position, so it stays unread. Locking the user row first matches the order in which deleting a user locks its rows, so the two cannot deadlock.

A daily Core task deletes every entry whose first read is at least `INBOX_RETENTION_DAYS` old (30 by default, from 1 to 3650). Deleting the audit entry cascades to everything attached to it, so nothing remains. Unread entries are never deleted. An invalid setting stops OS from booting, and the task deletes nothing if it ever meets one. The task is installation maintenance: it leaves no audit entry, and it runs whether or not any module is on.

Read entries that never received an outcome, shown as interrupted, are deleted like any other once their period passes. The owner accepted the consequence: if a paused process resumes after its entry is gone, its outcome is lost, and in the worst case a notification reaches the phone with no audit entry left behind. The retention period is at least a day, far longer than the gate's 30-second action budget, so this needs a process that pauses for longer than the whole period.

## Consequences

- The audit log is append-only except for this one deleter and the existing user and connection cascades. Any table that attaches data to an audit entry must reference it with a cascading foreign key, so that deletion stays total.
- The gate keeps ADR-0006's two transactions. It also gives every insert a position, and it no longer owns every column of `audit_entries`: the Inbox owns `read_at`.
- A user's concurrent admissions now take turns on the user row for the length of Transaction 1. Other users are unaffected.
- The global lock order starts with `users`: `users -> connections -> spaces -> grants -> modules`.
- A push for a deleted entry opens the same 404 as an unknown or foreign entry, with a link back to the Inbox.
- Refused attempts, including repeated attempts from revoked connections, disappear 30 days after they are read. Unread ones stay until read.
- Approvals (#20) must keep a pending approval, and its execution after approval, out of deletion for their whole life, with transitions serialized against the delete on the audit row. Reading an approval never decides it.
- The deleter only runs where the scheduler runs. Without one, nothing is deleted.

## Alternatives considered

- **Mark everything the screen rendered, plus everything older than the oldest rendered row.** Exact inside the loaded window, but a lower id that commits late, below the window, is marked read without being seen and is later deleted.
- **Mark everything up to the newest id or time shown.** Simpler, but it has the same out-of-order commit problem across the whole Inbox.
- **Mark read when the entry's page loads.** Prefetching, server rendering, and speculative loads would mark entries the user never saw.
- **Store a delete-after date when an entry is read.** A change to the retention setting would not apply to entries already read.
- **A separate table for read state and positions.** It would keep `audit_entries` fully the gate's, at the cost of a second row per attempt and a join on every Inbox read, with no contention measured to justify it.
- **Keep interrupted entries forever.** This protects a late outcome, but it keeps read crash records indefinitely. The owner chose deletion.

## References

- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [ADR-0009](0009-flat-spaces-and-space-scoped-grants.md)
- [Issue #20](https://github.com/taecontrol/os/issues/20)
