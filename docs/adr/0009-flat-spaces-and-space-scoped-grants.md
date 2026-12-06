# ADR-0009: Scope grants to flat, user-owned Spaces in Core

Date: 2026-12-05
Status: Accepted

## Context

Every grant in OS was installation-wide, which fits sending notifications but not Memory, Secrets, or Google accounts. A user needs to keep what an agent can reach separate, such as `Personal`, `Proyectos`, and `Mamasan`, and give each connection only the compartments they choose. Hierarchical buckets with prefix inheritance were dropped on 2026-12-05 in favor of flat Spaces.

Every module tool passes through the gate of ADR-0006 and the module switch of ADR-0008. If each module parsed its own Space argument and checked ownership itself, one forgotten check would let an agent reach another Space, or learn that a Space it can't reach exists.

## Decision

A **Space** is a flat compartment one user owns, in a `spaces` table with a stable numeric `id` and a display `name`. Names are unique per user after Unicode NFC normalization, lowercasing, and collapsing whitespace, enforced by `UNIQUE (user_id, name_key)`. `UNIQUE (user_id, id)` lets every Space-owned row reference its Space through a composite foreign key `(user_id, space_id)` that cascades on delete, so a row can never point at another user's Space. New users start with no Spaces, and new Spaces start with no grants. Renaming changes only the name. Deleting a Space removes its module data and every grant on it in one cascading delete.

Each capability in the catalog declares a scope: `Installation`, `Space(Required)`, `Space(Optional)`, or `Discovery`. Grants stay in the single `grants` table with a nullable `space_id`. Installation grants have no Space and are unique per connection and capability through a partial unique index `WHERE space_id IS NULL`. Space grants are unique per connection, capability, and Space. Every reader and writer in `src/grants.rs` takes or checks the scope, so a row whose shape doesn't match its capability's scope is ignored and can't be written.

Core owns the `space` argument. It injects an integer `space` property into every Space-scoped tool's schema, removes it before the module parses the call, and refuses to boot when a module declares its own `space` argument. For one Space, the gate admits the call only through a grant row on that Space. A Space that is ungranted, deleted, another user's, malformed, or missing is refused with the same `not_granted` answer and leaves the audit entry's Space empty, so an agent can't tell those cases apart. An optional-Space read without `space` covers every Space the connection is allowed in, and the module filters by `user_id` and those Space ids in SQL before sorting, counting, or paginating. An invalid `space` is refused and never widens a read.

Core's read-only `list_spaces` tool (`spaces.list`, scope `Discovery`) needs no grant of its own. It appears and answers only when the connection reaches at least one Space through a capability whose module is on, and it returns each Space's id, name, and the capabilities granted there. Refusals for Space tools point the agent to `list_spaces`.

`audit_entries` gains plain nullable `space_id` and `space_name` columns, with no foreign key and no check. OS fills them only when a grant row has verified the Space, so the Inbox keeps the name after the Space is deleted. The Inbox shows the current name while the Space exists and `"<name> (deleted)"` after.

The global lock order becomes `connections -> spaces -> grants -> modules`. Gate Transaction 1 still locks `connections`, `grants`, then `modules`, because a Space delete cascades into `grants` and waits on the gate's `FOR SHARE` lock there. Granting on a Space locks the connection, then the Space, then writes the grant. Deleting a Space locks nothing else.

## Consequences

- An agent first calls `list_spaces`, then passes a Space id it returned. A Space created later stays closed until the user grants a connection on it.
- A module that stores Space data adds a cascading `(user_id, space_id)` foreign key to `spaces`, declares its capabilities as `Space(Required)` or `Space(Optional)`, and reads the admitted Spaces from the gate's `Admission`. It never parses `space` itself.
- If a Space is deleted after admission but before a module writes, the foreign key fails the insert and the attempt ends as an `internal` failure with no orphan rows.
- A multi-Space read records no Space on its audit entry. If Memory (#42) needs per-Space detail for cross-Space searches, a child table `audit_entry_spaces` can hold it.
- A later migration that rebuilds `grants` on SQLite must recreate the partial unique index, because the schema builder doesn't model it.
- `notifications.send` stays an installation-wide capability, unchanged for existing grants.

## Alternatives considered

- **A separate `space_grants` table.** Splits one permission concept across two tables, so tool visibility, the gate, the Inbox, and future approvals (#20) would have to union both.
- **A sentinel `space_id = 0` or a `COALESCE` expression index.** Needs a fake Space per user, which breaks the empty start, or hides a magic value in an index.
- **Decimal-string Space ids in JSON.** Inconsistent with every other id OS exposes, for an autoincrement key that won't approach `2^53`.
- **An explicit grant for `spaces.list`.** A second switch that can leave an agent able to write in a Space but unable to discover its id.
- **Locking `connections FOR UPDATE` in grant writes, or `spaces` in Gate Transaction 1.** Serializes every gate call behind grant edits or adds a lock to the hot path, while the cascade already waits on the gate's grant lock.
- **A JSON array of Spaces on `audit_entries`.** Hard to index the same way on PostgreSQL and SQLite for filtering the Inbox by Space.
- **`ON DELETE SET NULL` from `audit_entries` to `spaces`.** SQLite has no column-list `SET NULL`, so it would null `user_id` too.

## References

- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [ADR-0008](0008-package-and-toggle-modules-in-core.md)
- [Issue #41](https://github.com/taecontrol/os/issues/41)
- [Issue #42](https://github.com/taecontrol/os/issues/42)
