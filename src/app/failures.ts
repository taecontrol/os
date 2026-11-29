import { useSyncExternalStore } from "react";
import type { Failure } from "./api.ts";

export type Blocking =
  | Exclude<Failure, { readonly kind: "signed-out" }>
  | { readonly kind: "signing-in" | "sign-in-failed" };

const reloadedForSignIn = "os.reloadedForSignIn";
type SignInNotice = "push-turn-on-removed" | "push-turn-on-unconfirmed";

export const ownerRefusals: ReadonlySet<string> = new Set([
  "not_owner",
  "owner_locked",
  "setup_incomplete",
  "unavailable",
]);

const remembered = {
  get: () => {
    try {
      return sessionStorage.getItem(reloadedForSignIn);
    } catch {
      return null;
    }
  },
  set: (value: string | null) => {
    try {
      if (value !== null) sessionStorage.setItem(reloadedForSignIn, value);
      else sessionStorage.removeItem(reloadedForSignIn);
    } catch {
      return;
    }
  },
};

let signInNotice = remembered.get();

export const takeSignInNotice = (notice: SignInNotice) => {
  if (signInNotice !== notice) return false;
  signInNotice = null;
  if (remembered.get() === notice) remembered.set("1");
  return true;
};

let blocking: Blocking | null = null;
let blockedTimes = 0;
let signIn: "idle" | "held" | "waiting" | "reloading" = "idle";
const listeners = new Set<() => void>();

const show = (next: Blocking | null) => {
  blocking = next;
  for (const listener of listeners) listener();
};

const block = (next: Blocking) => {
  blockedTimes += 1;
  show(next);
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

export const useBlocking = () => useSyncExternalStore(subscribe, () => blocking);

export const isBlocked = () => blocking !== null;

export const reloadForSignIn = () => {
  if (signIn === "held") {
    signIn = "waiting";
    block({ kind: "signing-in" });
    return;
  }
  if (signIn !== "idle") return;
  signIn = "reloading";
  window.location.reload();
};

export const holdSignInReload = () => {
  if (signIn === "idle") signIn = "held";
};

export const rememberSignInNotice = (notice: SignInNotice | null) => {
  if (signIn === "waiting") remembered.set(notice ?? "1");
};

export const releaseSignInReload = () => {
  if (signIn === "held") signIn = "idle";
  if (signIn === "waiting") {
    signIn = "idle";
    reloadForSignIn();
  }
};

const signedOut = () => {
  if (signIn === "waiting" || signIn === "reloading") return;
  if (remembered.get() !== null) return block({ kind: "sign-in-failed" });
  remembered.set("1");
  reloadForSignIn();
};

export const reportSuccess = () => {
  if (signIn === "idle" || signIn === "held") remembered.set(null);
};

export const reportFailure = (failure: Failure, scope: "everything" | "session-only") => {
  if (failure.kind === "signed-out") return signedOut();
  if (scope === "everything" && signIn !== "waiting" && signIn !== "reloading") block(failure);
};

export const reportOwnerWriteFailure = (
  failure: Failure,
  options?: {
    readonly handlesRefusal?: (code: string) => boolean;
  },
) => {
  const blocks =
    failure.kind === "refused" &&
    ownerRefusals.has(failure.code) &&
    options?.handlesRefusal?.(failure.code) !== true;
  reportFailure(failure, blocks ? "everything" : "session-only");
};

export const retryBlocked = async (refetch: () => Promise<void>) => {
  if (blocking?.kind === "sign-in-failed") return reloadForSignIn();
  if (blocking?.kind === "signing-in") return;
  const before = blockedTimes;
  await refetch();
  if (blockedTimes === before) show(null);
};
