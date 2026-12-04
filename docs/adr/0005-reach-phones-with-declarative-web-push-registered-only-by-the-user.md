# ADR-0005: Reach phones with Declarative Web Push, registered only by the user's tap

Date: 2026-12-03
Status: Accepted

## Context

Agents will notify users on their phones (issue #34), so OS needs a push address for each phone a user wants reached. Users run OS as an iPhone Home Screen app. On the owner's iPhone (iOS 27.2, 2026-11-27), Declarative Web Push showed notifications with no service worker, even with the app closed, and a tap opened the URL the push carried inside the installed app. WebKit can drop an origin's subscriptions after pushes that show nothing, which a declarative payload rules out.

An installation serves several users, and a phone can change hands. The Cloudflare prototype re-registered the phone every time the app opened. With several users, that silently undoes a removal: after a password reset for a lost phone, the next open puts the address back. A push address is a capability URL, and its `auth` secret is one of the inputs, with an ECDH shared secret, to the keys that encrypt each message sent to it.

## Decision

Send Declarative Web Push and ship no service worker. The app subscribes through `window.pushManager` and shows the setting as unavailable where that does not exist.

Only the user's tap on the switch registers a phone. Opening or returning to the app only checks whether OS holds this phone's address for the signed-in user. OS keeps an address only while its user wants it: turning off, signing out on that phone, setting a new password (every phone of that user, in the same transaction), and deleting the user remove it. An address another user holds is refused, never transferred. OS accepts only `https` addresses on `push.apple.com` and its subdomains, and treats addresses and their keys as secrets.

One setting holds the push key's private half; the public half the browser needs is derived from it, so a mismatched pair cannot be configured.

## Consequences

- Notifications need iOS 18.4 or later on a Home Screen app. Android and desktop browsers without Declarative Web Push see the setting as unavailable; supporting them means adding a service worker.
- A phone whose address OS removed shows Off until its user taps once. If Apple rotates an address without telling the app, the same tap recovers it; nothing re-registers on its own.
- Turning on must not wait on anything before the permission prompt, or iOS refuses it for lack of a user gesture.
- Accepting only Apple's push service keeps #34 from posting to arbitrary URLs a user submits. A new push service needs a code change.
- Replacing the push key leaves phones showing On while pushes fail, until each user turns notifications off and on.

## Alternatives considered

- **Classic Web Push with a service worker.** Reaches Android and desktop browsers, but adds a worker OS must keep in step with every deploy, for platforms no user has asked for.
- **Re-register the phone on every open.** Recovers silent address changes without a tap, but undoes removals by a password reset or another user.

## References

- [Meet Declarative Web Push](https://webkit.org/blog/16535/meet-declarative-web-push/)
- [Issue #36](https://github.com/taecontrol/os/issues/36)
