import { useSyncExternalStore } from "react";
import type { Failure } from "./api.ts";

export type Blocking =
  | { readonly kind: "sign-in-failed" }
  | { readonly kind: "refused"; readonly code: string; readonly missing: ReadonlyArray<string> }
  | { readonly kind: "unanswered" }
  | { readonly kind: "unexpected"; readonly status: number };

const reloadedForSignIn = "os.reloadedForSignIn";

const remembered = {
  get: () => {
    try {
      return sessionStorage.getItem(reloadedForSignIn) !== null;
    } catch {
      return false;
    }
  },
  set: (value: boolean) => {
    try {
      if (value) sessionStorage.setItem(reloadedForSignIn, "1");
      else sessionStorage.removeItem(reloadedForSignIn);
    } catch {
      return;
    }
  },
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

const signedOut = () => {
  if (reloading) return;
  if (remembered.get()) return block({ kind: "sign-in-failed" });
  reloading = true;
  remembered.set(true);
  window.location.reload();
};

export const reportSuccess = () => {
  if (!reloading) remembered.set(false);
};

export const reportFailure = (failure: Failure, scope: "everything" | "session-only") => {
  if (failure.kind === "signed-out") return signedOut();
  if (scope === "session-only") return;
  block(failure);
};

export const retryBlocked = async (refetch: () => Promise<void>) => {
  const before = blockedTimes;
  await refetch();
  if (blockedTimes === before) show(null);
};
