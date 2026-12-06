# ADR-0010: Bind multiple tools to one capability and record the tool on audit entries

Date: 2026-12-06
Status: Accepted

## Context

Core previously mapped one grantable capability to one MCP tool and recorded only the capability key on each audit entry. That fit `notifications.send` and `spaces.list`, but breaks as soon as a module such as Notes exposes several operations behind a small permission set. Notes grants two permissions per Space, `notes.read` and `notes.write`, while agents call separate tools to search, read, list tags, create, update, and delete notes.

Under a one-to-one mapping, either users face six grant switches per Space per connection, or the module packs unrelated actions into one catch-all tool and duplicates permission and argument routing outside Core. Even with two grants, recording only `notes.write` in `audit_entries` would prevent the Inbox from telling the user whether an agent created, updated, or deleted a note.

Separately, the gate previously exposed admitted Spaces only as a slice and inferred an explicitly named single Space by checking whether that slice had length one. An optional-Space read that happens to have only one granted Space is not an explicit single-Space target, and conflating them risks admitting write-style assumptions on a multi-Space read.

## Decision

Keep the **capability** as the single grantable unit in `grants` and on the Spaces screen, and let each capability own one or more **tools** in Core's catalog:

1. **Grant scope vs tool reach.** A capability declares its grant scope (`Installation`, `Space`, or `Discovery`) and owns one or more tools. Each tool declares its own reach: installation-wide, discovery, or Space-scoped with `space` either required or optional. Typed capability builders make a mismatched tool reach fail to compile. Boot fails if a capability declares no tools, if two tools share a name, or if any tool declares its own `space` argument.
2. **Visibility and Space discovery.** A connection sees every tool belonging to a capability whose module is on and whose grant matches that capability's scope (`allow` or `ask`). `list_spaces` returns each reachable Space's available `tools` alongside its `capabilities`, derived from the same reaching capability set so agents do not have to guess which tools a capability unlocks.
3. **Explicit admitted target.** The gate passes an explicit admitted target (`Installation`, `One`, `EveryAllowed`, or `Discovery`) and the verified `connection_id` to modules. `One` is produced only when the caller explicitly named a verified Space; omitting `space` on an optional-Space tool always produces `EveryAllowed`, even when only one Space is granted.
4. **Tool attribution in Core audit without module content.** `audit_entries` gains a nullable `tool` column written by Core on every refused, invalid-input, and admitted tool call (remaining null only on pre-body authentication refusals). Inbox resolves the tool's display title from Core's catalog and falls back to the capability title or persisted tool name when a module is turned off or uninstalled, without joining module tables or copying module content such as note titles into Core.
5. **Generic domain failure reasons.** Core's gate failures and audit reasons add `not_found` and `version_conflict`. `version_conflict` carries no `current_version` value, so write-only connections cannot learn a resource's edit count or perform blind two-step overwrites or deletes.

## Consequences

- Every future module (Notes, Secrets, Google accounts) exposes concise user-facing grants while giving agents focused, well-typed MCP tools with per-tool Space requirements.
- Turning a module off or removing a grant hides all tools owned by that capability at once and refuses direct calls with ADR-0008's existing precedence.
- Permanently deleting a user's resource (such as a note) leaves no copy of its title or content inside Core's `audit_entries`, while Inbox still tells the user which tool ran and in which Space.
- If a future module needs richer per-entry Inbox labels, adding optional Core subject columns stays additive and must explicitly preserve the secret and deletion boundaries of `AGENTS.md`.
- Migrating `Capability` to own a list of tools changes Core's registration and gate signatures across built-in tools and the probe module.

## Alternatives considered

- **One capability per MCP tool.** Turns two user permissions into six switches per Space per connection, or pushes grouping into the UI where it can drift from the gate.
- **One multiplexed tool per capability (such as `manage_notes` with an `operation` field).** Forces modules to reimplement conditional schema validation, tool discovery, and audit attribution that belong in Core.
- **Copying resource titles into `audit_entries` (`subject_label`).** Makes Inbox rows more specific, but retains titles of permanently deleted notes inside Core and expands the boundary that future secret-bearing modules must guard.
- **Returning `current_version` on `version_conflict`.** Lets a write-only connection probe an item's version and follow immediately with a blind overwrite or delete.

## References

- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [ADR-0008](0008-package-and-toggle-modules-in-core.md)
- [ADR-0009](0009-flat-spaces-and-space-scoped-grants.md)
- [Issue #60](https://github.com/taecontrol/os/issues/60)
- [Issue #42](https://github.com/taecontrol/os/issues/42)
