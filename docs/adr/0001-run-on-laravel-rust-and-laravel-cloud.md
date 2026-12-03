# ADR-0001: Run OS on Laravel for Rust and Laravel Cloud

Date: 2026-12-01
Status: Accepted

## Context

OS is a public application that gives its users' AI agents tools to act on areas each user cares about, such as memory, secrets, and Google accounts, while keeping each user in control from a mobile-first PWA. An installation serves several users ([ADR-0002](0002-native-laravel-rust-user-auth.md)). Anyone must be able to install OS for themselves without installation-specific values in code.

An earlier four-day prototype ran on Cloudflare Workers with TypeScript and Effect (preserved at the git tag `archive/cloudflare-ts`). On 2026-12-01, with no external users, no modules built, and no real data migrated from Nook or google-accounts-mcp, the owner chose to reset OS onto Laravel for Rust (`0.x` beta) and Laravel Cloud to evaluate the full Laravel Rust and Laravel Cloud stack from the ground up.

## Decision

Build OS as a single Laravel for Rust application deployed to Laravel Cloud, using PostgreSQL in production and SQLite as an optional local development and fallback test driver.

This decision settles the server runtime, framework, and hosting platform. How OS packages optional modules inside the Rust application (for example Cargo workspace crates, Cargo features, or Laravel service providers), how the MCP HTTP transport is implemented in Rust, and how each module's storage is structured remain open for their own decisions.

## Consequences

- OS compiles to a single async Rust binary on Tokio and Axum, with built-in routing, migrations, queues, workflows, scheduler, broadcasting, encryption, and testing helpers.
- Core and modules can share one PostgreSQL database, enabling atomic SQL transactions across authorization, audit logging, and module writes.
- Laravel Cloud handles builds (`cargo build --release` and `pnpm install --frozen-lockfile && pnpm run build`), single-run deploy migrations (`os migrate --force`), managed PostgreSQL, queues, scheduler, Reverb WebSockets, and Flex compute scale-to-zero.
- Laravel for Rust is in `0.x` beta, so OS must absorb breaking framework API and configuration changes before 1.0.
- The 1 s mobile cold-open target on 4G must be measured on Laravel Cloud with scale-to-zero enabled for both compute and serverless PostgreSQL; if cold wakes exceed the budget, compute or database sleep settings will need adjustment.

## Alternatives considered

- **Continue on Cloudflare Workers with TypeScript and Effect.** Keeps the four-day prototype and Cloudflare's edge pricing, but does not let the owner evaluate Laravel for Rust and Laravel Cloud end to end on a live project.
- **Start a separate repository for Laravel for Rust.** Keeps the Cloudflare prototype on `main` during beta evaluation, but splits the product and its GitHub issue tracker across two repositories while OS has no users or deployed modules.

## References

- [Laravel for Rust documentation](https://laravel.com/rust/docs/installation)
- [OS agent instructions](../../AGENTS.md)
