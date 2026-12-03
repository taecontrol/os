# ADR-0004: Serve MCP with rmcp behind Laravel and authorize agents with OS's own OAuth 2.1 server

Date: 2026-12-03
Status: Accepted

## Context

Every capability OS offers reaches a user's agents through MCP over HTTP. The agents the owner uses are claude.ai, Claude Code, and Codex. All three discover an authorization server from the MCP server and run OAuth 2.1 with PKCE as public clients. claude.ai also accepts a fixed request header, but on Team and Enterprise plans an Owner sets it and everyone in the organization shares that one credential, and changing it means removing the connector. OAuth gives each user their own connection, approved on a consent screen and revocable on its own, in all three agents, and the owner chose it over OS-issued bearer tokens on 2026-12-02. An earlier prototype connected Claude Code and Codex but never claude.ai, for reasons nobody found.

Laravel for Rust `0.x` ships neither an MCP transport nor an OAuth authorization server. The MCP specification publishes a new revision every few months, and each revision changes transport and authorization details. [ADR-0002](0002-native-laravel-rust-user-auth.md) requires agent credentials to stay separate from user sessions, unlisted clients to be rejected, and every user-owned record to cascade on user deletion. An installation serves several users, and the operator decides which apps may connect.

## Decision

Serve `/mcp` with rmcp, the official Rust MCP SDK, in its stateless JSON mode behind a Laravel route. A route middleware authenticates the agent first and hands rmcp the verified identity. rmcp's Host and Origin allowlists come from `APP_URL`. A foreign `Origin` on `/mcp` is refused before routing and authentication.

Make OS its own OAuth 2.1 authorization server, with these rules:

- Authorization code with PKCE `S256` only, for public clients.
- The resource indicator must name `<APP_URL>/mcp`.
- Every redirect carries `iss`.
- There is no dynamic client registration and no refresh token.

A successful authorization creates a connection with the name and lifetime (7, 30, or 90 days) the user approved on the consent page. It issues one opaque access token, stored only as a hash and checked against its connection on every request. A replayed authorization code revokes the connection it created.

Pin the client catalog in code, keyed by each client's metadata document URL and its redirect rule, and never fetch those documents. Installation configuration lists which catalog clients are allowed, and the default is none. A connection whose client is no longer allowed is blocked until the client is allowed again. Enforcement and the user's connections screen share one liveness rule: not revoked, not past its end, and its client allowed.

The authorization endpoint is a user route, because consent needs the signed-in user. It is answered by a native form post and a `303` redirect. The token endpoint and `/mcp` are machine routes outside sessions and CSRF.

## Consequences

- OS does not own MCP version negotiation. Following a new MCP revision means upgrading rmcp, which can change behavior OS relies on.
- OS owns security-critical OAuth code. Each endpoint needs tests against its RFC requirements and a review by a model other than the one that built it.
- A client outside the catalog cannot connect until a code change adds it. Generic MCP clients that rely on dynamic registration are refused.
- No refresh token means a stolen access token works until the user revokes its connection or the connection ends. Every agent request costs one database lookup, and a database outage answers `503` instead of signing agents out.
- rmcp checks the raw `Host` header, so `APP_URL` must be the exact public URL agents reach.
- Grants, the gate, and the audit log attach to the authenticated agent identity and the tool handlers without changing the transport or the OAuth flow. OS-issued bearer tokens attach inside the same credential owner.

## Alternatives considered

- **Hand-write the MCP transport.** Removes a dependency, but OS would own every MCP revision's transport changes.
- **Issue bearer tokens first.** Smaller, but a user would paste a long-lived secret into each agent, and on claude.ai Team and Enterprise plans one header credential is shared by the whole organization, so a connection would no longer belong to one user.
- **Fetch client metadata documents at authorization time.** Would admit any client that publishes one. It adds an outbound dependency to every authorization, and the operator allowlist still has to name each client.
- **Refresh tokens with rotation.** A retried refresh disconnects an unattended agent, or a grace window adds a chain of successor tokens. With a live connection check on every request, refreshing gives the user nothing.
- **Self-contained signed tokens.** Avoid the lookup, but revocation would no longer take effect on the next request.
- **A separate origin for machine routes.** Unneeded, because Laravel's ungrouped routes never read session cookies.

## References

- [MCP authorization specification](https://modelcontextprotocol.io/specification/latest/basic/authorization)
- [claude.ai custom connectors](https://claude.com/docs/connectors/custom)
- [ADR-0002: Authenticate users with native Laravel for Rust authentication](0002-native-laravel-rust-user-auth.md)
