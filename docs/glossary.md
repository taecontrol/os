# Glossary

**Core**: the `os-core` Worker. It owns identity, permissions, the audit log, approvals, and notifications, and every external request enters OS through it.

**Module**: one capability area, such as Memory, Secrets, or Google accounts. Each runs as its own private Worker behind Core, and the owner can turn an installed module on or off.

**Owner**: the one person an installation serves. They sign in through Cloudflare Access with the email in `OWNER_EMAIL`.

**Owner generation**: a number in Core D1 that starts at 1 and goes up by one on every owner reset. Every owner-bound row belongs to one generation, directly or through a parent row.

**Pinned owner**: the owner email recorded in Core D1 by the first verified sign-in. Only an owner reset clears it.

**Locked installation**: an installation whose pinned owner differs from `OWNER_EMAIL`. Owner and machine routes refuse every request until `OWNER_EMAIL` is restored or the owner is reset.

**Owner reset**: the operator command that clears the pinned owner, moves to the next owner generation, and in the same statement deletes every owner-bound row of the old generation.

**Owner route**: a route under `/api/`, and `/authorize`. It acts only for the pinned owner, verified from the Cloudflare Access assertion, and refuses any agent credential.

**Machine route**: a route that Cloudflare Access bypasses, under `/mcp`, `/oauth/token`, `/.well-known/`, or `/agent/`. Agents call it with their own credentials, and it refuses any Access assertion.

**Synthetic owner**: the identity Core uses under `vp dev` and Vitest in place of Cloudflare Access. It signs in as `OWNER_EMAIL` and goes through the same pinning and lock checks. Production builds do not contain it.

**Owner-bound row**: a row that belongs to one owner generation through a foreign key to the owner's generation, directly or through a parent row. An owner reset deletes it.

**Connection**: an owner-approved identity an agent uses to act in OS. It has a name, an expiry, a revocation state, and grants.

**Grant**: the owner's choice of `allow`, `ask`, or `deny` for one connection, capability, and scope. Without a grant, the gate denies the attempt.

**Capability**: an action an agent can ask OS to take. Core's catalog declares each capability and its scope.

**Gate**: the Core code that checks a connection and its grant before running a capability. It records the attempt before the action starts and the outcome after the action returns.

**Audit entry**: the record of one attempt. It includes the verified connection, the capability when known, timestamps, the outcome, a reason when applicable, and any unverified annotations from the client.

**Attempt**: an agent call that names a catalog capability, or an authentication check that finds a revoked or expired connection.

**OAuth client allowlist**: the Client ID Metadata Document URLs of the MCP clients that may connect through OAuth: Claude Code, Codex, and Claude. Core refuses any other client before it fetches anything for it, and shows the owner the client's name and domain from the allowlist.

**Consent request**: an allowlisted client's validated authorization request, waiting 10 minutes for the owner to allow it, with a connection name and grants, or deny it. Allowing it gives the client a code. During a valid code exchange, OS creates the connection before the provider issues tokens.

**Inbox**: the PWA screen that lists audit entries, newest first, including attempts Core refused. Agent notes show as the agent's words, apart from Core's facts.

**Push subscription**: a browser-issued address and encryption keys for one device on one OS origin. Turning notifications on saves the subscription in Core. An owner reset clears the subscriptions saved in Core.

**Notification**: the message and optional details an agent sends with `send_notification`. It belongs to the call's audit entry. The push carries the connection name and message, and the Inbox entry shows the message and details.
