import { act } from "react";
import { expect, vi } from "vite-plus/test";
import { advance, appFixture, click, foreground, until } from "./app-fixture.tsx";

const encode = (bytes: Array<number>) =>
  btoa(String.fromCharCode(...bytes))
    .replace(/=+$/u, "")
    .replaceAll("+", "-")
    .replaceAll("/", "_");
const publicKey = encode([4, ...new Uint8Array(64)]);
const keys = { p256dh: publicKey, auth: encode([...new Uint8Array(16)]) };

export const offline = () => Promise.reject(new TypeError("Synthetic connection lost"));
export const lock = () => Response.json({ error: "owner_locked" }, { status: 503 });
export const signedOut = () => Response.json({ error: "unauthenticated" }, { status: 401 });

type Kind = "read" | "permission" | "subscribe" | "remove" | "PUT" | "DELETE";
type Outcome = "ok" | "reject" | "retain" | "drop" | "lost" | "locked" | "503" | "401" | "denied";
type Operation = { readonly kind: Kind; readonly complete: (outcome: Outcome) => void };
type Outcomes = Partial<Record<Kind, Outcome>>;

export const disabled = (button: Element) =>
  button.hasAttribute("disabled") || button.getAttribute("aria-disabled") === "true";

export const switchControl = () => document.querySelector('[role="switch"]');
export const checked = () => switchControl()?.getAttribute("aria-checked") === "true";
export const wall = () => document.querySelector(".wall h1")?.textContent;
export const hidden = () => document.querySelector(".frame-body")?.hasAttribute("hidden");
export const notice = (title: string) =>
  Array.from(document.querySelectorAll(".toast")).find((item) => item.textContent?.includes(title));
export const buttons = (label: string, root: Document | Element = document) =>
  Array.from(root.querySelectorAll("button")).filter(
    (button) => button.textContent?.trim() === label && !button.closest("[hidden]"),
  );
export const retry = async (root: Document | Element = document) =>
  click(await until(() => buttons("Try again", root)[0]));

export const deviceFixture = (subscribed = false, initial: NotificationPermission = "granted") => {
  let sequence = 0;
  const nextEndpoint = () => `https://push.example.invalid/device-${++sequence}`;
  let phone = subscribed ? nextEndpoint() : null;
  let permission = initial;
  let observation: string | null | undefined;
  let lastKnownEndpoint: string | undefined;
  let latestWrite: { kind: "PUT" | "DELETE"; endpoint: string; outcome: Outcome } | undefined;
  const core = new Set<string>();
  const pending: Array<Operation> = [];
  const calls: Array<Kind> = [];
  const trace: Array<string> = [];
  const overlaps: Array<Kind> = [];
  const reloadsWithPending: Array<Array<Kind>> = [];
  let readConnections: (() => Response | Promise<Response>) | undefined;
  let sessionExpired = false;

  const observe = (endpoint: string | null) => {
    observation = endpoint;
    if (endpoint !== null) lastKnownEndpoint = endpoint;
  };
  const schedule = <T>(kind: Kind, answer: (outcome: Outcome) => T) => {
    calls.push(kind);
    trace.push(`start ${kind}`);
    if (kind !== "permission" && pending.some((item) => item.kind !== "permission")) {
      overlaps.push(kind);
    }
    const { promise, resolve, reject } = Promise.withResolvers<T>();
    pending.push({
      kind,
      complete(outcome) {
        trace.push(`complete ${kind} with ${outcome}`);
        try {
          resolve(answer(outcome));
        } catch (error) {
          reject(error);
        }
      },
    });
    return promise;
  };

  const subscription = (endpoint: string) => ({
    endpoint,
    toJSON: () => ({ endpoint, keys }),
    unsubscribe: () =>
      schedule("remove", (outcome) => {
        if (outcome === "reject") throw new Error("Native removal failed");
        if (outcome === "retain") return false;
        if (phone === endpoint) phone = null;
        if (outcome === "drop") return false;
        observe(null);
        return true;
      }),
  });

  vi.stubGlobal("PushManager", class {});
  vi.stubGlobal("pushManager", {
    getSubscription: () =>
      schedule("read", (outcome) => {
        if (outcome === "reject") throw new Error("Native read failed");
        observe(phone);
        return phone === null ? null : subscription(phone);
      }),
    subscribe: () =>
      schedule("subscribe", (outcome) => {
        if (permission !== "granted" || outcome === "reject")
          throw new Error("Native subscribe failed");
        phone = nextEndpoint();
        observe(phone);
        return subscription(phone);
      }),
  });
  vi.stubGlobal("Notification", {
    get permission() {
      return permission;
    },
    requestPermission: () =>
      schedule("permission", (outcome) => {
        if (outcome === "reject") throw new Error("Native permission request failed");
        permission = outcome === "denied" ? "denied" : "granted";
        return permission;
      }),
  });

  const write = async (kind: "PUT" | "DELETE", request: Request) => {
    const { endpoint } = (await request.json()) as { endpoint: string };
    return schedule(kind, (outcome) => {
      latestWrite = { kind, endpoint, outcome };
      if (outcome === "ok" || outcome === "lost") {
        if (kind === "PUT") core.add(endpoint);
        else core.delete(endpoint);
      }
      if (outcome === "locked") return lock();
      if (outcome === "401") return signedOut();
      if (outcome === "503") return Response.json({ error: "unavailable" }, { status: 503 });
      if (outcome !== "ok") throw new TypeError("Synthetic push response lost");
      return new Response(null, { status: 204 });
    });
  };
  const app = appFixture((request) => {
    const path = new URL(request.url).pathname;
    if (sessionExpired && request.method === "GET") return signedOut();
    if (path === "/api/connections") return readConnections?.();
    if (path === "/api/push/key") return Response.json({ publicKey });
    const method = request.method;
    if (path === "/api/push/subscription" && (method === "PUT" || method === "DELETE")) {
      return write(method, request);
    }
  });
  app.reload.mockImplementation(() => {
    if (pending.length !== 0) reloadsWithPending.push(pending.map(({ kind }) => kind));
  });

  const complete = async (operation: Operation, outcome: Outcome) => {
    pending.splice(pending.indexOf(operation), 1);
    act(() => operation.complete(outcome));
    await advance(30);
  };

  const hold = async (kind: Kind) => {
    for (let i = 0; i < 12; i++) {
      const next = await until(() => pending[0]);
      if (next.kind === kind) return next;
      await complete(next, "ok");
    }
    throw new Error(`No ${kind} call after ${trace.join(", ")}`);
  };
  const through = async (kind: Kind, outcome: Outcome = "ok") =>
    complete(await hold(kind), outcome);

  const drain = async (outcomes: Outcomes = {}) => {
    await advance(30);
    for (let i = 0; pending.length > 0; i++) {
      expect(i, trace.join(", ")).toBeLessThan(20);
      const next = pending[0]!;
      await complete(next, outcomes[next.kind] ?? "ok");
    }
  };

  return {
    ...app,
    boot: async () => {
      observation = undefined;
      lastKnownEndpoint = undefined;
      await app.mount("/settings");
      await until(switchControl);
      await advance(40);
    },
    foreground: () => {
      trace.push("foreground");
      foreground();
    },
    toggle: () => {
      trace.push(checked() ? "tap Off" : "tap On");
      const control = switchControl();
      if (control === null) throw new Error("Missing notification switch");
      click(control);
    },
    setPermission: (next: NotificationPermission) => {
      trace.push(`permission ${next}`);
      permission = next;
    },
    drop: () => {
      trace.push("phone dropped subscription");
      phone = null;
    },
    readConnectionsWith: (reply?: () => Response | Promise<Response>) => {
      readConnections = reply;
    },
    expireSession: (expired: boolean) => {
      sessionExpired = expired;
    },
    get phone() {
      return phone;
    },
    get observation() {
      return observation;
    },
    get lastKnownEndpoint() {
      return lastKnownEndpoint;
    },
    get latestWrite() {
      return latestWrite;
    },
    core,
    pending,
    calls,
    trace,
    overlaps,
    reloadsWithPending,
    complete,
    hold,
    through,
    drain,
  };
};
