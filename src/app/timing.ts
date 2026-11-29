import { call } from "./api.ts";
import { isBlocked } from "./failures.ts";

declare const BUILD_ID: string;

type Kind = "cold-open" | "navigation";

const installed =
  window.matchMedia("(display-mode: standalone)").matches ||
  ("standalone" in navigator && navigator.standalone === true);

let samples: Array<{ readonly kind: Kind; readonly ms: number }> = [];
let launch: "waiting" | "painting" | "over" =
  window.location.pathname === "/" && document.visibilityState === "visible" ? "waiting" : "over";
let lastHidden = Number.NEGATIVE_INFINITY;
let tapping: { readonly at: number; readonly destination: string } | null = null;

const record = (kind: Kind, ms: number) => {
  if (!installed || ms < 0 || ms > 60_000) return;
  samples.push({ kind, ms: Math.round(ms) });
};

export const afterPaint = (run: (now: number) => void) =>
  requestAnimationFrame(() => setTimeout(() => run(performance.now()), 0));

export const coldOpenRendered = () => {
  if (launch !== "waiting" || isBlocked()) return;
  launch = "painting";
  afterPaint((now) => {
    if (launch !== "painting") return;
    if (isBlocked()) {
      launch = "waiting";
      return;
    }
    launch = "over";
    record("cold-open", now);
  });
};

export const coldOpenEnded = () => {
  launch = "over";
};

export const tapped = (event: { readonly timeStamp: number }, destination: string) => {
  tapping = { at: event.timeStamp, destination };
};

export const destinationRendered = (destination: string) => {
  const started = tapping;
  tapping = null;
  if (started === null || started.destination !== destination || isBlocked()) return;
  let mounted = true;
  afterPaint((now) => {
    if (mounted && !isBlocked() && lastHidden < started.at) record("navigation", now - started.at);
  });
  return () => {
    mounted = false;
  };
};

const send = () => {
  if (samples.length === 0) return;
  const batch = samples;
  samples = [];
  void call((owner) => owner.timings({ payload: { build: BUILD_ID, samples: batch } }), {
    keepalive: true,
  }).catch(() => undefined);
};

document.addEventListener("visibilitychange", () => {
  if (document.visibilityState !== "hidden") return;
  lastHidden = performance.now();
  coldOpenEnded();
  send();
});
window.addEventListener("pagehide", send);
