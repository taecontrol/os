# Glossary

**Core**: the shared part of OS that owns owner identity, agent connections, capability grants, the audit log, approvals, and notifications. Every external request enters OS through Core.

**Module**: one capability area, such as Memory, Secrets, or Google accounts. The owner can turn an installed module on or off inside OS without losing stored data.

**Owner**: the one person an installation serves. They sign in to OS using native Laravel for Rust session authentication.

**Owner generation**: a monotonic number starting at 1 that increments on every owner reset. Owner-bound rows belong to one generation so an owner reset deletes them atomically.

**Owner reset**: the operator action that clears the current owner and deletes every owner-bound row from the prior generation.

**Owner route**: a browser route under Laravel's `web` session guard and CSRF protection. It acts only for the owner and refuses agent credentials.

**Machine route**: a non-browser route for agents and OAuth clients, such as `/mcp` or OAuth token endpoints. Agents authenticate with their own credentials and cannot use owner session cookies.

**Connection**: an owner-approved identity an agent uses to act in OS. It has a name, an expiry, a revocation state, and grants.

**Grant**: the owner's choice of `allow`, `ask`, or `deny` for one connection, capability, and scope. Without a grant, the gate denies the attempt.

**Capability**: an action an agent can ask OS to take. Core's catalog declares each capability and its scope.

**Gate**: the Core code that checks a connection and its grant before running a capability. It records the attempt before the action starts and the outcome after the action returns.

**Audit entry**: the record of one attempt. It includes the verified connection, the capability when known, timestamps, the outcome, a reason when applicable, and any unverified annotations from the client.

**Attempt**: an agent call that names a catalog capability, or an authentication check that finds a revoked or expired connection.

**Inbox**: the PWA screen that lists audit entries, newest first, including attempts Core refused, and holds pending `ask` approvals.

**Push subscription**: a browser-issued address and encryption keys for one device on one OS origin.

**Notification**: a message and optional details an agent sends to the owner's phone via Declarative Web Push, tied to the call's audit entry.
