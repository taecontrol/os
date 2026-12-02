# ADR-0002: Authenticate users with native Laravel for Rust authentication

Date: 2026-12-01
Status: Accepted

## Context

An OS installation serves several users, and each user owns their own records: no user sees another user's data. Users and agent identities must stay strictly separate, so an agent holding its own credential can never approve its own requests or change a user's settings. The owner decided on several independent users on 2026-12-01; an earlier design pinned one owner per installation and tracked an "owner generation" to reset it.

With OS running on Laravel for Rust and Laravel Cloud ([ADR-0001](0001-run-on-laravel-rust-and-laravel-cloud.md)), sign-in can either sit behind an external edge proxy such as Cloudflare Access or use Laravel for Rust's built-in session authentication. OS is on the internet as soon as it is deployed, so it needs a sign-in that works from the installed iPhone app and a browser, recovers a lost password without losing data, and asks no external provider to be configured first.

## Decision

Use Laravel for Rust's built-in session authentication for users, and keep agent credentials strictly separate from user sessions.

Users sign in with email and password. The framework's remember-me cookie keeps a device signed in for up to 400 days. Signing out ends that device's session and stops the user's remember-me cookies on every device; another device stays signed in only until its own session ends. Setting a new password signs every other device out on its next request. OS sends no sign-in link or code by email or any other channel. An operator creates users and gets each set-password link from the console, then hands it to its user by a channel they choose. The same console link recovers a lost password. A link is signed, expires after 60 minutes, and carries a hash of the user's current password hash, so setting a password kills every outstanding link without storing links.

Every record a user owns references that user with a foreign key that cascades on delete. Deleting the user row deletes everything they own; there is no separate reset.

Core enforces one unified grant, approval, and audit gate across every agent action, failing closed outside explicit grants and recording every attempt before execution.

## Consequences

- Installing OS requires no external Zero Trust, identity, or email provider in front of Laravel Cloud.
- OS owns its login flow, session cookies, CSRF protection, rate limiting, and account recovery inside Laravel for Rust.
- Whoever can run console commands in production can mint a set-password link for any user and take over that account. That includes agents with Laravel Cloud access. Console output and request logs show live links; the owner accepted this.
- A password is the only factor. Passwords need at least 15 characters, and failed logins are throttled per email and IP.
- Every table a later module adds that holds user data needs the cascading `user_id` foreign key, or deleting a user leaves that data behind.
- User routes use Laravel's `web` session guard and CSRF protection, while machine routes (`/mcp`, OAuth endpoints, and agent APIs) use separate stateless token guards and refuse user session cookies.
- OAuth 2.1 authorization server support (including PKCE, Protected Resource Metadata, and client allowlisting) is not built into Laravel for Rust `0.x` and must be implemented and verified in Rust before hosted MCP clients can connect.

## Alternatives considered

- **Put Cloudflare Access in front of Laravel Cloud.** Keeps edge passkeys and Zero Trust policies outside OS, but adds a second infrastructure provider to configure and prevents evaluating Laravel for Rust's built-in authentication stack.
- **Sign in with Google.** Removes passwords and console links. A second opinion from another model recommended it; the owner chose email and password on 2026-12-01.
- **Let the operator supply a password hash.** Avoids set-password links. The owner chose email and password with links over it on 2026-12-01.

## References

- [ADR-0001: Run OS on Laravel for Rust and Laravel Cloud](0001-run-on-laravel-rust-and-laravel-cloud.md)
- [Laravel for Rust authentication documentation](https://laravel.com/rust/docs/authentication)
