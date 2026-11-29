# ADR-0009: Display notifications with Declarative Web Push

Date: 2026-11-27
Status: Accepted

## Context

The owner needs notifications while the OS app is closed or the Access session has expired. WebKit can remove an origin's subscriptions after repeated pushes that show nothing. In local trials over HTTPS, iOS 27.2 displayed declarative notifications with OS force-quit. Tapping one opened the installed app at the notification's entry URL.

## Decision

Send Declarative Web Push and let iOS display it from the payload. Use no service worker. The phone needs no request to OS between receiving the push and showing the notification. A tap opens a URL inside the app's scope, where normal owner sign-in applies.

## Consequences

The installed Home Screen app needs iOS 18.4 or later. Push was verified on the owner's iOS 27.2. Browsers without Declarative Web Push show the setting as unavailable. Supporting them would require a service worker to display the push and handle the tap.

## References

- [Declarative Web Push in WebKit](https://webkit.org/blog/16535/meet-declarative-web-push/)
- [Issue #18](https://github.com/taecontrol/os/issues/18)
