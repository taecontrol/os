# ADR-0016: Named agents with unverified signatures

Date: 2026-12-10
Status: Accepted

## Context

A connection is an OAuth consent from one client (ADR-0004), and one connection often carries many bots. The owner's Cursor connection carries about ten, each with its own name and job. Connections also expire after 7, 30, or 90 days and get replaced. So a connection can't say which bot did something, and it can't own work that outlives it. The Tasks module needs a task owner that is either the user or a named bot, and it needs to show who wrote each comment. Notes may sign writes the same way later.

The owner decided that a bot is a representation inside the user's account, independent of how it connects; that the user and agents can both create these bots; and that a bot's name on a call is a claim OS can't verify.

## Decision

Core keeps a directory of **agents** per user. Core owns it rather than a module because the Inbox must show who acted even while a module is off, and modules can't reference each other's tables. An agent has a stable id and a name unique to its user regardless of case. Renaming keeps the id, so bylines follow the agent and always show its current name. Deleting an agent marks it deleted and frees its name; the row stays until its user is deleted, so history and module references keep pointing at it and read "(deleted)".

Core adds an optional `agent` argument to every tool, as it adds `space` (ADR-0009), and strips it before the tool parses its input. Every tool accepts it, so a bot that always signs never breaks on a tool that doesn't care. The gate checks the signature in its authorization transaction after liveness, the grant, the module state, and `ask` (ADR-0006), so a connection that can't run a tool never learns agent names. A name that isn't one of the user's live agents is refused with `unknown_agent` and the list of valid names, so a typo never becomes an author nobody can find. The audit entry records the agent's id and the name as sent, and the Inbox shows "Maxwell · via Cursor", marked unverified like purpose and session.

The signature grants nothing. The connection's grants decide what the call may do, and any bot on a connection can sign as any agent of its user. Separate credentials per bot are the only way to verify a bot, and they would multiply OAuth consents that expire.

`list_agents` is a discovery capability (ADR-0009): any connection with an `allow` or `ask` grant on a capability whose module is on can list the names it needs to sign with, without a second switch. `create_agent` needs an installation grant, so a connection creates agents only after the user allows it. Renaming and deleting happen only in OS under the user's session, so one bot can't erase another's identity. Each user keeps at most a configured number of live agents.

## Consequences

- Modules can attribute work to a named bot and the Inbox shows it, through one argument every tool shares.
- A bot can impersonate another bot on any connection of the same user, and the user sees the claim, not proof. The owner accepted this risk.
- Any connection with a reaching grant can read the user's agent names, in `list_agents` and in refusals.
- The global lock order gains agents after modules: connections, spaces, grants, modules, agents. Renaming or deleting an agent locks only its row.
- A module may never declare its own `agent` argument; OS refuses to boot if one does.
- Transfer redemptions re-enter the gate without a signature, because the ticket already carries the authorized call.

## Alternatives considered

- **A connection per bot.** It would verify identity, but it contradicts the owner's decision and multiplies consents that expire.
- **The Tasks module owns agents.** Notes could never sign, and turning Tasks off would hide signatures in the Inbox.
- **An explicit grant to list agents.** A connection could write but not find the names to sign with, the two-switch problem ADR-0009 rejected for `list_spaces`.
- **Signing only on tools that declare it.** Tools reject unknown arguments, so a bot that always signs would break on the tools that don't.
- **Binding the agent to the MCP session or a header.** The MCP server keeps no sessions, and some clients can't set headers.
- **Free-text names with no directory.** A typo would become an owner nobody can find.
- **Reserving a deleted agent's name forever.** It blocks reusing a name with no way back; the tombstone keeps history readable instead.

## References

- [ADR-0004](0004-serve-mcp-with-rmcp-and-authorize-agents-with-own-oauth-server.md)
- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [ADR-0009](0009-flat-spaces-and-space-scoped-grants.md)
- [Issue #74](https://github.com/taecontrol/os/issues/74)
