import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import { toast } from "@ui-sdk/react/toast";
import * as React from "react";
import { call, failureOf } from "./api.ts";
import { reportOwnerWriteFailure, reportSuccess, takeSignInNotice } from "./failures.ts";
import { Spinner } from "./icons.tsx";
import { pushKeyQuery } from "./queries.ts";
import { afterPaint } from "./timing.ts";

const declarativePush = () =>
  typeof Notification !== "undefined" && "PushManager" in window && "pushManager" in window
    ? (window.pushManager as PushManager)
    : null;

export const supportsPush = () => declarativePush() !== null;

type Pending = "on" | "off";
type Device = {
  readonly subscription: PushSubscription | null | undefined;
  readonly permission: NotificationPermission;
  readonly pending: Pending | null;
};

let device: Device = { subscription: undefined, permission: "default", pending: null };
const listeners = new Set<() => void>();

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

const show = (next: Partial<Device>) => {
  device = { ...device, ...next };
  for (const listener of listeners) listener();
};

const save = async (subscription: PushSubscription) => {
  const { keys } = subscription.toJSON();
  const { p256dh, auth } = keys ?? {};
  if (p256dh === undefined || auth === undefined) throw new Error("Push subscription has no keys.");
  await call((owner) =>
    owner.putPushSubscription({
      payload: { endpoint: subscription.endpoint, keys: { p256dh, auth } },
    }),
  );
  reportSuccess();
};

const publicKeyBytes = (base64url: string) =>
  Uint8Array.from(atob(base64url.replace(/-/gu, "+").replace(/_/gu, "/")), (char) =>
    char.charCodeAt(0),
  );

const turnOn = async (manager: PushManager, client: QueryClient) => {
  const permission = await Notification.requestPermission();
  show({ permission });
  if (permission !== "granted") return;
  const { publicKey } = await client.ensureQueryData(pushKeyQuery);
  const subscription = await manager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: publicKeyBytes(publicKey),
  });
  try {
    await save(subscription);
  } catch (error) {
    const failure = failureOf(error);
    if (failure.kind !== "signed-out") reportOwnerWriteFailure(failure);
    const removed = await subscription.unsubscribe().catch(() => false);
    if (!removed) show({ subscription });
    if (failure.kind === "signed-out") throw error;
    failedToggle(client, "on");
    return;
  }
  show({ subscription });
};

const turnOff = async (manager: PushManager, subscription: PushSubscription) => {
  if (!(await subscription.unsubscribe())) {
    const current = await manager.getSubscription();
    if (current !== null) {
      show({ subscription: current });
      throw new Error("Push subscription was not removed.");
    }
  }
  show({ subscription: null, pending: null });
  void call((owner) =>
    owner.deletePushSubscription({ payload: { endpoint: subscription.endpoint } }),
  )
    .then(reportSuccess)
    .catch((error: unknown) => reportOwnerWriteFailure(failureOf(error)));
};

const failedToggle = (client: QueryClient, target: Pending) => {
  if (target === "on" && device.subscription != null) {
    toast.error("Notifications may still be on.", {
      duration: 6000,
      action: { label: "Turn off", onAction: () => toggle(client, "off") },
    });
    return;
  }
  toast.error(target === "on" ? "Couldn't turn on." : "Couldn't turn off.", {
    duration: 6000,
    action: { label: "Try again", onAction: () => toggle(client, target) },
  });
};

const toggle = (client: QueryClient, target: Pending) => {
  const manager = declarativePush();
  const { subscription, pending } = device;
  if (
    manager === null ||
    subscription === undefined ||
    pending !== null ||
    Notification.permission === "denied"
  )
    return;
  if ((target === "on") !== (subscription === null)) return;

  show({ pending: target });
  const operation =
    subscription === null ? turnOn(manager, client) : turnOff(manager, subscription);
  void operation
    .catch((error: unknown) => {
      failedToggle(client, target);
      reportOwnerWriteFailure(failureOf(error), {
        notice: target === "on" ? "push-turn-on" : undefined,
      });
    })
    .finally(() => {
      if (device.pending === target) show({ pending: null });
    });
};

export const usePushAtStart = () => {
  const client = useQueryClient();
  React.useEffect(() => {
    const manager = declarativePush();
    if (manager === null) return;
    let mounted = true;
    const read = async () => {
      const before = device;
      if (before.pending !== null) return;
      const subscription = await manager.getSubscription().catch(() => undefined);
      if (!mounted || device !== before) return;
      const permission = Notification.permission;
      if (subscription === undefined) {
        if (permission !== before.permission) show({ permission });
        return;
      }
      show({ subscription, permission });
      if (takeSignInNotice("push-turn-on")) failedToggle(client, "on");
      if (before.subscription === undefined && subscription !== null) {
        void save(subscription).catch((error: unknown) =>
          reportOwnerWriteFailure(failureOf(error), { reloadOnRetry: true }),
        );
      }
    };
    const resumed = () => {
      if (document.visibilityState === "visible") void read();
    };
    const frame = afterPaint(() => {
      if (!mounted) return;
      document.addEventListener("visibilitychange", resumed);
      void read();
    });
    return () => {
      mounted = false;
      cancelAnimationFrame(frame);
      document.removeEventListener("visibilitychange", resumed);
    };
  }, [client]);
};

export const SettingsScreen = () => {
  const client = useQueryClient();
  const { subscription, permission, pending } = React.useSyncExternalStore(subscribe, () => device);
  const supported = supportsPush();
  const blocked = permission === "denied";
  const busy = pending !== null;
  const disabled = !supported || blocked || busy || subscription === undefined;
  const note = !supported
    ? "Add OS to your Home Screen and open it from there to turn this on."
    : blocked
      ? "Blocked. Allow notifications for OS in iOS Settings."
      : subscription === undefined
        ? "Waiting for this device's notification status."
        : null;

  return (
    <div className="scroll">
      <div className="page settings-page">
        <header className="head">
          <h1>Settings</h1>
        </header>
        <section className="panel">
          <div className="setting">
            <label className="setting-main">
              <span className="setting-title">Notifications on this device</span>
              <Switch
                checked={!blocked && subscription != null}
                disabled={disabled}
                aria-busy={busy}
                aria-describedby={note === null ? undefined : "push-note"}
                data-turning-on={pending === "on" ? "" : undefined}
                onCheckedChange={(next) => toggle(client, next ? "on" : "off")}
              >
                <SwitchThumb>{busy && <Spinner />}</SwitchThumb>
              </Switch>
            </label>
            <span className="sr-only" role="status">
              {pending === "on" ? "Turning on" : pending === "off" ? "Turning off" : ""}
            </span>
            {note !== null && (
              <p className="setting-note" id="push-note">
                {note}
              </p>
            )}
          </div>
        </section>
      </div>
    </div>
  );
};
