import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import { toast, type ToastDismissDetails } from "@ui-sdk/react/toast";
import * as React from "react";
import { call, failureOf } from "./api.ts";
import {
  getSignInNotice,
  holdSignInReload,
  releaseSignInReload,
  reportFailure,
  reportOwnerWriteFailure,
  reportSuccess,
  setSignInNotice,
  type SignInNotice,
} from "./failures.ts";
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
  readonly subscribed: boolean | undefined;
  readonly permission: NotificationPermission;
  readonly pending: Pending | null;
};
type SyncRequest = { retry: boolean; readonly done: Promise<void> };

let device: Device = { subscribed: undefined, permission: "default", pending: null };
const listeners = new Set<() => void>();
let lane = Promise.resolve();
let queuedSync: SyncRequest | undefined;
let runningRetry: Promise<void> | undefined;
let lastEndpoint: string | undefined;
let savedEndpoint: string | undefined;
const saveToast = "push-save";
const toggleToast = "push-toggle";
export const pushSyncRetry = Symbol("push-sync-retry");
export const pushToggleRetry = Symbol("push-toggle-retry");

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};

export const usePushTogglePending = () =>
  React.useSyncExternalStore(subscribe, () => device.pending !== null);

const show = (next: Partial<Device>) => {
  device = { ...device, ...next };
  for (const listener of listeners) listener();
};

const enqueue = (operation: () => Promise<void>) => {
  holdSignInReload();
  const step = lane.then(operation).catch((error: unknown) => {
    reportFailure(failureOf(error), "everything");
  });
  lane = step;
  void step.then(() => {
    if (lane === step) releaseSignInReload();
  });
  return step;
};

const observe = (subscription: PushSubscription | null | undefined) => {
  if (subscription === null) {
    savedEndpoint = undefined;
    toast.dismiss(saveToast);
    if (device.subscribed === true || getSignInNotice() !== "push-turn-on-removed") {
      setSignInNotice(null);
    }
    if (device.subscribed === true) toast.dismiss(toggleToast);
  } else if (subscription !== undefined) {
    lastEndpoint = subscription.endpoint;
  }
  show({
    permission: Notification.permission,
    subscribed: subscription === undefined ? device.subscribed : subscription !== null,
  });
};

const readSubscription = async (manager: PushManager) => {
  try {
    return await manager.getSubscription();
  } catch {
    return undefined;
  }
};

const read = async (manager: PushManager) => {
  const subscription = await readSubscription(manager);
  observe(subscription);
  return subscription;
};

const remove = async (manager: PushManager, subscription: PushSubscription) => {
  if (await subscription.unsubscribe().catch(() => false)) return null;
  return readSubscription(manager);
};

const save = async (subscription: PushSubscription) => {
  try {
    const { keys } = subscription.toJSON();
    const { p256dh, auth } = keys ?? {};
    if (p256dh === undefined || auth === undefined)
      throw new Error("Push subscription has no keys.");
    await call((owner) =>
      owner.putPushSubscription({
        payload: { endpoint: subscription.endpoint, keys: { p256dh, auth } },
      }),
    );
    savedEndpoint = subscription.endpoint;
    toast.dismiss(saveToast);
    setSignInNotice(null);
    reportSuccess();
    return true;
  } catch (error) {
    savedEndpoint = undefined;
    reportOwnerWriteFailure(failureOf(error));
    return false;
  }
};

const deleteLastEndpoint = async () => {
  const endpoint = lastEndpoint;
  if (endpoint === undefined) return;
  try {
    await call((owner) => owner.deletePushSubscription({ payload: { endpoint } }));
    lastEndpoint = undefined;
    reportSuccess();
  } catch (error) {
    const failure = failureOf(error);
    if (failure.kind === "unexpected" && failure.status === 503) {
      reportFailure(failure, "everything");
    } else {
      reportOwnerWriteFailure(failure);
    }
  }
};

const clearDismissedActivationNotice = ({ reason }: ToastDismissDetails) => {
  if (
    getSignInNotice() === "push-turn-on-removed" &&
    (reason === "close-press" || reason === "swipe" || reason === "escape-key")
  ) {
    setSignInNotice(null);
  }
};

const failedToggle = (client: QueryClient, failure: Pending | "unconfirmed-rollback") => {
  const unsaved = failure === "unconfirmed-rollback";
  const message = unsaved
    ? "Notifications may still be on."
    : failure === "on"
      ? "Couldn't turn on."
      : "Couldn't turn off.";
  if (unsaved) toast.dismiss(toggleToast);
  toast.error(message, {
    id: unsaved ? saveToast : toggleToast,
    duration: unsaved ? Number.POSITIVE_INFINITY : 6000,
    dismissible: !unsaved,
    data: pushToggleRetry,
    onDismiss: failure === "on" ? clearDismissedActivationNotice : undefined,
    action: {
      label: unsaved ? "Turn off" : "Try again",
      onAction: () => toggle(client, failure === "on" ? "on" : "off"),
      dismiss: false,
    },
  });
};

const showRecovery = (client: QueryClient, notice: SignInNotice) => {
  setSignInNotice(notice);
  if (notice !== "push-save-failed") {
    failedToggle(client, notice === "push-turn-on-removed" ? "on" : "unconfirmed-rollback");
    return;
  }
  toast.error("Couldn't save.", {
    id: saveToast,
    duration: Number.POSITIVE_INFINITY,
    dismissible: false,
    data: pushSyncRetry,
    action: {
      label: "Try again",
      onAction: () => syncPush(client, "retry"),
      dismiss: false,
    },
  });
};

const sync = async (manager: PushManager, client: QueryClient, retry: boolean) => {
  const subscription = await read(manager);
  if (subscription === undefined) return;
  if (subscription === null) return deleteLastEndpoint();
  if ((!retry && subscription.endpoint === savedEndpoint) || (await save(subscription))) return;
  showRecovery(client, "push-save-failed");
};

export const syncPush = (client: QueryClient, reason?: "retry") => {
  const manager = declarativePush();
  if (manager === null) return;
  if (queuedSync !== undefined) {
    if (reason === "retry") queuedSync.retry = true;
    return queuedSync.done;
  }
  if (reason === "retry" && runningRetry === lane) return runningRetry;

  const request: SyncRequest = {
    retry: reason === "retry",
    done: enqueue(async () => {
      queuedSync = undefined;
      runningRetry = request.retry ? request.done : undefined;
      try {
        await sync(manager, client, request.retry);
      } finally {
        runningRetry = undefined;
      }
    }),
  };
  queuedSync = request;
  return request.done;
};

const publicKeyBytes = (base64url: string) =>
  Uint8Array.from(atob(base64url.replace(/-/gu, "+").replace(/_/gu, "/")), (char) =>
    char.charCodeAt(0),
  );

const startPermissionPrompt = async () => {
  try {
    await Notification.requestPermission();
    return true;
  } catch {
    return false;
  }
};

const createSubscription = async (manager: PushManager, client: QueryClient) => {
  const { publicKey } = await client.ensureQueryData(pushKeyQuery);
  return manager.subscribe({
    userVisibleOnly: true,
    applicationServerKey: publicKeyBytes(publicKey),
  });
};

const turnOn = async (manager: PushManager, client: QueryClient, prompted?: Promise<boolean>) => {
  const promptAnswered = await prompted;
  const observed = await read(manager);
  if (observed === undefined) return;
  if (device.permission !== "granted") {
    if (promptAnswered === false) failedToggle(client, "on");
    return;
  }
  const subscription = observed ?? (await createSubscription(manager, client).catch(() => null));
  if (subscription === null) {
    failedToggle(client, "on");
    return;
  }

  lastEndpoint = subscription.endpoint;
  if (await save(subscription)) {
    observe(subscription);
    toast.dismiss(toggleToast);
    return;
  }
  const remaining = await remove(manager, subscription);
  observe(remaining === undefined ? subscription : remaining);
  showRecovery(client, remaining === null ? "push-turn-on-removed" : "push-turn-on-unconfirmed");
};

const turnOff = async (manager: PushManager, client: QueryClient) => {
  const subscription = await read(manager);
  if (subscription === undefined) return;
  if (subscription !== null) {
    const remaining = await remove(manager, subscription);
    observe(remaining);
    if (remaining !== null) {
      failedToggle(client, "off");
      return;
    }
  }
  toast.dismiss(toggleToast);
  await deleteLastEndpoint();
};

const toggle = (client: QueryClient, target: Pending) => {
  if (device.pending !== null) return;
  const manager = declarativePush();
  if (manager === null) return;
  show({ pending: target });
  const prompted =
    target === "on" && Notification.permission === "default" ? startPermissionPrompt() : undefined;
  return enqueue(async () => {
    try {
      if (target === "on") await turnOn(manager, client, prompted);
      else await turnOff(manager, client);
    } finally {
      show({ pending: null });
    }
  });
};

export const usePushAtStart = () => {
  const client = useQueryClient();
  React.useEffect(() => {
    if (!supportsPush()) return;
    const notice = getSignInNotice();
    if (notice !== null) showRecovery(client, notice);
    let mounted = true;
    const resumed = () => {
      if (document.visibilityState === "visible") void syncPush(client);
    };
    const frame = afterPaint(() => {
      if (!mounted) return;
      document.addEventListener("visibilitychange", resumed);
      void syncPush(client);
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
  const { subscribed, permission, pending } = React.useSyncExternalStore(subscribe, () => device);
  const supported = supportsPush();
  const blocked = permission === "denied";
  const busy = pending !== null;
  const disabled = !supported || blocked || busy || subscribed === undefined;
  const note = !supported
    ? "Add OS to your Home Screen and open it from there to turn this on."
    : blocked
      ? "Blocked. Allow notifications for OS in iOS Settings."
      : subscribed === undefined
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
                checked={!blocked && subscribed === true}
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
