# ADR-0007: Send Web Push with ring and a private HTTP client

Date: 2026-12-05
Status: Accepted

## Context

Sending a Declarative Web Push notification requires RFC 8291 (`aes128gcm`) payload encryption, RFC 8292 (ES256 VAPID) signing, and an HTTPS POST to each phone's Apple push endpoint.

OS's secrets invariant forbids secret values from entering logs, tracing spans, error messages, or audit entries. Apple's Web Push endpoints carry their capability token in the URL path, so the endpoint URL itself is a secret. Inspecting `laravel-rust-client` 0.1.3 showed that `laravel::http::client` opens a tracing span recording `url` and `url.full` without redacting paths. In addition, the project already depends on `ring` for P-256 push keys, while third-party Web Push crates add transitive crypto and HTTP dependencies that duplicate `ring` and obscure URL handling.

## Decision

Implement RFC 8291 encryption and RFC 8292 VAPID signing directly on `ring`, and send push requests through a dedicated `PushTransport` trait backed by a private `reqwest::Client` (`https_only`, redirects disabled, proxies disabled, explicit connect and request timeouts). Wrap endpoint URLs and outgoing requests in redacted types whose `Debug` output never prints the URL or `Authorization` header, and log only the subscription ID, HTTP status, and validated Apple reason codes.

Clean up permanently rejected subscriptions (`404` or `410`) only when both `user_id`, `id`, and a monotonically incremented `revision` column still match, so a stale delivery failure cannot delete a phone that re-subscribed concurrently.

## Consequences

- Push endpoint paths, VAPID keys, and encryption secrets never enter `laravel::http::client` spans or tracing output, even at trace verbosity.
- No new cryptographic or Web Push crate dependencies are added; encryption and signing are verified directly against the RFC 8291 Appendix A test vector and ES256 signature verification.
- Push delivery cannot use `laravel::http::client` fakes directly; tests swap the `PushTransport` singleton in the service container instead.
- If a future `laravel::http::client` version adds redacting request options, this decision can be revisited without changing callers of `PushTransport`.

## Alternatives considered

- **Send through `laravel::http::client`.** Keeps one HTTP client across the app, but leaks Apple push capability URLs into tracing spans.
- **Use a third-party `web-push` crate.** Saves ~250 lines of crypto code, but pulls in a second crypto/HTTP stack and exposes secret endpoint URLs to third-party error formatting.

## References

- [ADR-0005](0005-reach-phones-with-declarative-web-push-registered-only-by-the-user.md)
- [RFC 8291: Message Encryption for Web Push](https://www.rfc-editor.org/rfc/rfc8291)
- [RFC 8292: Voluntary Application Server Identification (VAPID)](https://www.rfc-editor.org/rfc/rfc8292)
- [Issue #34](https://github.com/taecontrol/os/issues/34)
