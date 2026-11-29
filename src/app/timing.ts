import { call } from "./api.ts";
import { isBlocked } from "./failures.ts";

declare const BUILD_ID: string;

type Kind = "cold-open" | "navigation";

const installed =
  window.matchMedia("(display-mode: standalone)").matches ||
  ("standalone" in navigator && navigator.standalone === true);

const coldOpenPath = window.location.pathname === "/" ? "/" : null;

let samples: Array<{ readonly kind: Kind; readonly ms: number }> = [];
let coldOpenRecorded = coldOpenPath === null;
let tapping: { readonly at: number; readonly destination: string } | null = null;

const record = (kind: Kind, ms: number) => {
  if (!installed || ms < 0 || ms > 60_000) return;
  samples.push({ kind, ms: Math.round(ms) });
};

const afterPaint = (run: (now: number) => void) =>
  requestAnimationFrame(() => setTimeout(() => run(performance.now()), 0));

export const coldOpenRendered = () => {
  if (coldOpenRecorded || isBlocked()) return;
  coldOpenRecorded = true;
  afterPaint((now) => {
    if (isBlocked()) coldOpenRecorded = false;
    else record("cold-open", now);
  });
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
    if (mounted && !isBlocked()) record("navigation", now - started.at);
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
  if (document.visibilityState === "hidden") send();
});
window.addEventListener("pagehide", send);
