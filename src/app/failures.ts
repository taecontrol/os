import { useSyncExternalStore } from "react";
import type { Failure } from "./api.ts";

export type Blocking = (
  | Exclude<Failure, { readonly kind: "signed-out" }>
  | { readonly kind: "sign-in-failed" }
) & { readonly reloadOnRetry?: true };

const reloadedForSignIn = "os.reloadedForSignIn";
type SignInNotice = "push-turn-on";
type FailureRecovery = Pick<Blocking, "reloadOnRetry"> & { readonly notice?: SignInNotice };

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
let reloading = false;
const listeners = new Set<() => void>();

const show = (next: Blocking | null) => {
  blocking = next;
  for (const listener of listeners) listener();
};

const block = (next: Blocking) => {
  blockedTimes += 1;
  show({ ...next, reloadOnRetry: next.reloadOnRetry ?? blocking?.reloadOnRetry });
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

export const useBlocking = () => useSyncExternalStore(subscribe, () => blocking);

export const isBlocked = () => blocking !== null;

const signedOut = (notice?: SignInNotice) => {
  if (reloading) return;
  if (remembered.get() !== null) return block({ kind: "sign-in-failed" });
  reloading = true;
  remembered.set(notice ?? "1");
  window.location.reload();
};

export const reportSuccess = () => {
  if (!reloading) remembered.set(null);
};

export const reportFailure = (
  failure: Failure,
  scope: "everything" | "session-only",
  recovery?: FailureRecovery,
) => {
  if (failure.kind === "signed-out") return signedOut(recovery?.notice);
  if (scope === "session-only") return;
  block({ ...failure, reloadOnRetry: recovery?.reloadOnRetry });
};

export const reportOwnerWriteFailure = (
  failure: Failure,
  options?: FailureRecovery & {
    readonly handlesRefusal?: (code: string) => boolean;
  },
) => {
  const blocks =
    failure.kind === "refused" &&
    ownerRefusals.has(failure.code) &&
    options?.handlesRefusal?.(failure.code) !== true;
  reportFailure(failure, blocks ? "everything" : "session-only", options);
};

export const retryBlocked = async (refetch: () => Promise<void>) => {
  const before = blockedTimes;
  await refetch();
  if (blockedTimes === before) show(null);
};
