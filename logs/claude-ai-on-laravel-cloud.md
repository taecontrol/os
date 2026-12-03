# E4: claude.ai connects through a public HTTPS URL

Date: 2026-12-03. Commit `1135f4e` deployed to the Laravel Cloud environment `agents-31` (`https://os-agents-31-2vjuqd.laravel.cloud`), its own Postgres database `agents31`, `ALLOWED_CLIENTS=claude-ai`, edge cache bypassed, browser integrity check on. The owner created their user with `os user:create`, added a custom connector in claude.ai with `<APP_URL>/mcp`, signed in, and tapped Connect. claude.ai showed the connector connected.

Decisive lines from the environment's access log (UTC):

```
13:12:45 POST /mcp 401                                   python-httpx (claude.ai backend)
13:12:45 GET  /.well-known/oauth-protected-resource/mcp 200
13:12:45 GET  /.well-known/oauth-authorization-server 200
13:12:50 GET  /oauth/authorize?response_type=code&client_id=https%3A%2F%2Fclaude.ai%2Foauth%2Fmcp-oauth-client-metadata&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&code_challenge_method=S256&...&resource=https%3A%2F%2Fos-agents-31-2vjuqd.laravel.cloud%2Fmcp 302  (owner's browser, to sign-in)
13:13:08 POST /login 302
13:13:08 GET  /oauth/authorize?... 200                   consent page
13:13:13 POST /oauth/authorize 303                       native form, redirect to claude.ai callback
13:13:19 POST /oauth/token 200                           python-httpx (claude.ai backend)
13:13:19 POST /mcp 200                                   Claude-User
13:13:20 POST /mcp 200  (x3)                             Claude-User
13:13:43 POST /mcp 200  (x2)                             Claude-User
```

Observations:
- claude.ai sends `resource`, uses the pinned client ID metadata URL and its only callback, and sends no `Origin` to `/mcp`.
- rmcp's Host check accepts the Host behind Laravel Cloud's proxy (the `/mcp` 200s after the token).
- The browser integrity check did not block claude.ai's server-side calls (python-httpx, Claude-User).
- Found outside this change: Laravel Cloud's access log records the full request path with query, so the set-password link from `user:create` (token and signature) appears in the log. Not written down here. Belongs in a later issue.

## The connection on the consenting user's OS screen

`connections-claude-ai.png`: captured by the owner on 2026-12-03 at `https://os-agents-31-2vjuqd.laravel.cloud/connections`, signed in as the user who approved the consent above, on the deployed commit `1135f4e` (its minimal connections list). It shows one row, "Claude" (client Claude), connected Dec 3, 2026, ends Mar 3, 2027 (the 90-day default), status Active, with Revoke. The page header shows `https://os-agents-31-2vjuqd.laravel.cloud/mcp`. This closes E4's remaining observation.
