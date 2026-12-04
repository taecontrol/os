# PR evidence for the "This iPhone · Notifications" card (commit `ecaad81`)

All captures come from Chromium (Playwright) at commit `ecaad81`, driving a local installation started by `tests/browser/installation.ts`, signed in as the synthetic user Fran Molina (fran@example.com) with three active connections. Unless a line says otherwise, the phone is the synthetic push platform from `tests/browser/phone.ts` (iPhone user agent, opened from the Home Screen, permission granted). Viewport is 390×844 at 2× and the light theme unless the line names another. No push address or key appears in any capture.

## Screens

- `off.png`: Home with the card Off and its switch, before notifications were turned on.
- `on.png`: Home with the card On after a tap on the switch; OS holds this phone's address.
- `on-dark.png`: the same On state in the dark theme.
- `blocked.png`: E2, iOS reports permission `denied`; the card shows "Blocked in Settings" with the Settings path and no switch.
- `safari.png`: E26, OS opened in a Safari tab on iPhone (not from the Home Screen); the card shows "Unavailable in Safari" with the Add to Home Screen hint and no switch.
- `old-ios.png`: E25, OS opened from the Home Screen on an iOS 18.3 user agent without `window.pushManager`; the card shows "iOS update needed" and no switch.
- `other-browser.png`: E27, desktop Chromium; the card is labeled "This device" and shows "Unavailable here" with no switch.
- `not-set-up.png`: E28, an installation started with an empty push key; the card shows "Not set up" with "Notifications aren't set up on this OS yet." and no switch.
- `unknown.png`: E12, the card was On and the check on return to the app could not reach OS (request aborted); the card shows "Status unknown" with "OS couldn't check this iPhone." and Retry.
- `turn-on-failed.png`: E3, OS refused the save with HTTP 422; the card shows Off with "OS couldn't turn on notifications on this iPhone." and Retry.
- `320-on.png`: the On state at 320×844.
- `zoom-200-blocked.png`: the Blocked state with the page zoomed to 200% (CSS zoom), scrolled to the card; no horizontal overflow.

## GIFs

- `turn-on-off.gif`: E1/E6, Off, tap, "Turning on…" (the phone's subscribe is held for 1.5 s so the state is visible), On; tap, "Turning off…" (the removal request is delayed 1.5 s), Off. OS ends with 0 addresses and the phone with no subscription.
- `lost-reply-retry.gif`: E4, the tap reaches OS and OS saves the address, but the reply is replaced with a 504; the card shows "Status unknown" with Retry and no switch. A harness overlay shows OS holds 1 row. Retry sends the same subscription and the card shows On; the overlay shows OS still holds 1 row, not 2.
- `sign-out-cleans.gif`: E15, the card is On; a harness overlay shows the phone holds a subscription and OS holds 1 row for Fran. Sign out lands on Login; the overlay then shows the phone holds no subscription and OS holds 0 rows.
- `lost-logout-reply.gif`: the card is On; Sign out reaches OS and OS commits the sign-out (0 rows at that moment), but the reply is dropped (connection reset). The phone still lands on Login, and a harness overlay shows the phone holds no subscription and OS holds 0 rows.

The dark captions in the GIFs are a test-harness overlay drawn over the page, not part of OS.
