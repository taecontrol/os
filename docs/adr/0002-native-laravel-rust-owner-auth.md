# ADR-0002: Authenticate the owner with native Laravel for Rust authentication

Date: 2026-12-01
Status: Accepted

## Context

OS serves one owner and lets that owner's AI agents act across core capabilities and optional modules. Owner and agent identities must stay strictly separate so an agent holding its own credential can never approve its own requests or change owner settings.

With OS running on Laravel for Rust and Laravel Cloud ([ADR-0001](0001-run-on-laravel-rust-and-laravel-cloud.md)), owner sign-in can either sit behind an external edge proxy such as Cloudflare Access or use Laravel for Rust's built-in session authentication. On 2026-12-01, the owner chose to use Laravel for Rust's native authentication while preserving OS's core security invariants: single-owner isolation, strict separation between owner sessions and agent credentials, a unified fail-closed grant and audit gate, and no secret values in model context.

## Decision

Use Laravel for Rust's built-in session authentication for the owner, and keep agent credentials strictly separate from owner sessions.

Core enforces one unified grant, approval, and audit gate across every agent action, failing closed outside explicit owner grants and recording every attempt before execution.

Exact owner login mechanisms (such as password, social login restricted to the configured owner email, or WebAuthn passkeys), single-owner pinning and reset on PostgreSQL, and the Rust implementation of OAuth 2.1 and OS-issued bearer tokens for MCP clients remain open for their own specs.

## Consequences

- Installing OS requires no external Zero Trust or edge authentication provider in front of Laravel Cloud.
- OS owns its owner login flow, session cookies, CSRF protection, rate limiting, and account recovery posture inside Laravel for Rust.
- Owner routes use Laravel's `web` session guard and CSRF protection, while machine routes (`/mcp`, OAuth endpoints, and agent APIs) use separate stateless token guards and refuse owner session cookies.
- OAuth 2.1 authorization server support (including PKCE, Protected Resource Metadata, and client allowlisting) is not built into Laravel for Rust `0.x` and must be implemented and verified in Rust before hosted MCP clients can connect.

## Alternatives considered

- **Put Cloudflare Access in front of Laravel Cloud.** Keeps edge passkeys and Zero Trust policies outside OS, but adds a second infrastructure provider to configure and prevents evaluating Laravel for Rust's built-in authentication stack.

## References

- [ADR-0001: Run OS on Laravel for Rust and Laravel Cloud](0001-run-on-laravel-rust-and-laravel-cloud.md)
- [Laravel for Rust authentication documentation](https://laravel.com/rust/docs/authentication)
