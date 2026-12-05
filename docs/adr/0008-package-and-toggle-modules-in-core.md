# ADR-0008: Package modules inside the OS binary and toggle them in Core

Date: 2026-12-05
Status: Accepted

## Context

OS grows by modules such as Memory, Secrets, and Google accounts. Each installation chooses which modules it runs, and the operator must be able to turn an installed module on or off for every user instantly, without a redeploy and without losing users' grants or stored data. ADR-0001 left open how modules are packaged inside the Laravel for Rust application.

Every module tool must still pass through the two-transaction gate of ADR-0006, so turning a module off has to serialize with in-flight authorization, not only hide tools. Laravel for Rust `0.1.3` discovers `#[command]` functions and `#[schedule::tasks]` crate-wide, so code compiled into the binary registers itself unless something prevents it. Laravel Cloud builds every installation with plain `cargo build --release`.

## Decision

Ship every module inside the single `os` binary, under `src/modules/<key>/`, as a `Module` value passed to `app::configure_shipping`. The `MODULES` environment variable names the installed modules; it defaults to none, and a key the binary doesn't ship stops OS from booting. One Core service provider mounts only installed modules (their migrations, user routes, schedules, commands, and capabilities) and rejects duplicate module, capability, or tool names. Module commands and schedules register through `Mount`, never through crate-wide discovery.

Core replaces its closed capability enum with an open catalog. Each capability has a persisted text key and an owner, Core or one module, and Core wraps every tool call in the gate, so a module cannot bypass authorization or audit.

Whether an installed module is on lives in one installation-wide `modules` table that Core alone writes, through `module:on` and `module:off`. A missing row means off, and every read goes to the database with no cache. Turning a module off never writes to `grants`. OS derives suspension from module state, so `tools/list` hides the module's tools and the gate refuses them with `module_off`. The gate checks connection liveness, then the grant, then module state, then `ask`. An agent without a grant cannot learn whether a module is on, and an off module never queues an approval. Transaction 1 locks `connections`, then `grants`, then `modules`. Users keep read access to a module's screens while it is off. Its write routes, jobs, and scheduled work stop.

## Consequences

- "Instantly" follows ADR-0006's cutoff. Once `module:off` commits, no new admission commits. Actions already admitted finish within the 30-second budget and close normally, and `module:off` reports how many are still running.
- The shipped binary contains every module's code even where it isn't installed. Uninstalled modules mount nothing and their tools are unknown to MCP. Their stored grants and audit entries still read cleanly in the Inbox.
- If OS can't read the `modules` table, it fails closed. Agent calls return unavailable and run nothing, module writes and jobs stop, and the console commands exit non-zero.
- Any queued job a module runs on behalf of an agent must re-check both the module's state and the user's grant when it starts, not rely on the check made when it was queued. This applies to Memory (#42) and every later module.
- Installing or removing a module is a configuration change plus deploy. Finish deploying every server and worker with the new `MODULES` value and its migrations before the first `module:on`, or an older instance may refuse or 404 a module that is already on.
- Module code under `src/modules/` must not use `#[command]` or `#[schedule::tasks]`; a test enforces this.
- Operator toggles are not audit entries, because audit entries belong to a user and a connection. Users see their effect as `module_off` refusals in the Inbox.

## Alternatives considered

- **A Cargo feature per module.** Leaves uninstalled code out of the binary, but needs a build command per installation, multiplies the CI matrix, and still doesn't toggle a running installation.
- **A workspace crate per module now.** Gives a compiler boundary, but forces Core into a library crate on a `0.x` framework before the first module exists. The `Module` value is the only seam, so extracting crates later stays open.
- **Feature flags or an environment variable for on and off.** A Laravel feature flag can't join Transaction 1 under a row lock and is memoized per request; an environment variable needs a redeploy.
- **Storing suspension on each grant.** Rewrites every user's grants on each toggle, contends with gate locks, and adds a restore step for state `modules` already holds.
- **Returning 404 for every module route while off.** Breaks Memory's requirement that users keep reading their memories while Memory is off.

## References

- [ADR-0001](0001-run-on-laravel-rust-and-laravel-cloud.md)
- [ADR-0006](0006-core-authorization-and-audit-gate.md)
- [Issue #40](https://github.com/taecontrol/os/issues/40)
- [Issue #7](https://github.com/taecontrol/os/issues/7)
