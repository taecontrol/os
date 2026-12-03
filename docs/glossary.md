# Glossary

**Core**: the shared part of OS that owns user identity, agent connections, capability grants, the audit log, approvals, and notifications. Every external request enters OS through Core.

**Module**: one capability area, such as Memory, Secrets, or Google accounts. The operator turns an installed module on or off for every user inside OS without losing stored data.

**User**: a person an installation serves. They sign in to OS with email and password and own their records; no user sees another user's data. Deleting a user deletes everything they own.

**Operator**: whoever runs an installation and its console commands. The operator creates and deletes users, gets their set-password links, and installs modules and turns them on or off for every user.

**Set-password link**: a signed link the operator hands to a user so they can choose a password. It works for 60 minutes and only until the user's password changes.

**User route**: a browser route under Laravel's `web` session guard and CSRF protection. It acts only for the signed-in user and refuses agent credentials.

**Machine route**: a non-browser route for agents and OAuth clients, such as `/mcp` or OAuth token endpoints. Agents authenticate with their own credentials and cannot use user session cookies.

**Connection**: a user-approved identity an agent uses to act in OS. It has a name, a client, an end the user chose at consent (7, 30, or 90 days), a revocation state, and grants. A connection is active while it is not revoked, its end has not passed, and its client is allowed; blocked while its client is not allowed; and ended once it is revoked or expired. An ended connection never works again.

**Agent**: the verified identity of a request on a machine route: one active connection of one user. An agent is never a user and cannot use a user's session.

**Client catalog**: the MCP clients OS knows (claude.ai, Claude Code, and Codex), each pinned in code with its client ID and the callbacks it may return to.

**Allowed clients**: the catalog clients the operator lets connect to an installation, set in `ALLOWED_CLIENTS`. The default is none. Removing a client blocks its existing connections until it is allowed again.

**Consent page**: the page where a signed-in user approves or denies a client's request to connect, and names the connection and chooses how long it lasts.

**Grant**: the user's choice of `allow`, `ask`, or `deny` for one connection, capability, and scope. Without a grant, the gate denies the attempt.

**Capability**: an action an agent can ask OS to take. Core's catalog declares each capability and its scope.

**Gate**: the Core code that checks a connection and its grant before running a capability. It records the attempt before the action starts and the outcome after the action returns.

**Audit entry**: the record of one attempt. It includes the verified connection, the capability when known, timestamps, the outcome, a reason when applicable, and any unverified annotations from the client.

**Attempt**: an agent call that names a catalog capability, or an authentication check that finds a revoked or expired connection.

**Inbox**: the PWA screen that lists audit entries, newest first, including attempts Core refused, and holds pending `ask` approvals.

**Push subscription**: a browser-issued address and encryption keys for one device on one OS origin.

**Notification**: a message and optional details an agent sends to the user's phone via Declarative Web Push, tied to the call's audit entry.
