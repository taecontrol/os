# ADR-0008: Serve MCP with the official SDK in stateless mode

Date: 2026-11-27
Status: Accepted

## Context

The owner's two local clients use different revisions of MCP. Claude Code 2.1.332 uses 2026-07-28. Codex 0.172 uses 2025-06-18. A client's next request can land in a different Cloudflare Worker isolate, so an in-memory session cannot carry its identity or capabilities between requests.

Effect 4.1.7's request-scoped transport serves 2026-07-28. Its transport for the 2025 revisions keeps sessions in memory. The official MCP SDK 2.4.0 served both clients against local workerd without sessions.

## Decision

Use the official MCP SDK for the stateless HTTP transport and its low-level request handlers. Each POST uses the connection Core authenticated for that request. For a known tool call that passes the SDK's MCP envelope validation, Core checks the grant and records the attempt before validating the tool's input fields. The SDK's high-level registration would reject a call to a hidden tool or reject invalid arguments before Core could audit it.

## Consequences

OS adds one transport dependency while continuing to use Effect for authorization, storage, and delivery. OS owns tool discovery, input validation, and the text of errors it returns to clients. Revisit the transport when Codex supports MCP 2026-07-28 and can use Effect's request-scoped transport.

## References

- [ADR-0003: Authenticate the owner with Cloudflare Access and authorize agents through one core gate](0003-auth-and-grants.md)
- [Issue #18](https://github.com/taecontrol/os/issues/18)
