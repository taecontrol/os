import { buildPushPayload, type VapidKeys } from "@block65/webcrypto-web-push";
import type { PushSubscription } from "./owner-contract.ts";

const appleReasons: ReadonlySet<string> = new Set([
  "BadAuthorizationHeader",
  "BadJwtToken",
  "BadPath",
  "BadTtl",
  "BadUrgency",
  "BadVapidPublicKey",
  "BadWebPushRequest",
  "BadWebPushTopic",
  "IdleTimeout",
  "InternalServerError",
  "MethodNotAllowed",
  "PayloadTooLarge",
  "ServiceUnavailable",
  "Shutdown",
  "TooManyRequests",
  "VapidPkHashMismatch",
]);

const readReason = async (response: Response) => {
  const body: unknown = await response.json().catch(() => null);
  if (typeof body !== "object" || body === null || !("reason" in body)) return undefined;
  return typeof body.reason === "string" && appleReasons.has(body.reason) ? body.reason : undefined;
};

export type Delivery = "accepted" | "dead" | "unconfirmed";

export const sendPush = async (
  subscription: typeof PushSubscription.Type,
  vapid: VapidKeys,
  data: string,
): Promise<Delivery> => {
  const { endpoint } = subscription;
  const { host } = new URL(endpoint);
  const request = await buildPushPayload(
    { data, options: { ttl: 86_400, urgency: "high" } },
    { ...subscription, expirationTime: null },
    vapid,
  );
  const signal = AbortSignal.timeout(5_000);
  let response: Response;
  try {
    response = await fetch(endpoint, { ...request, signal, redirect: "manual" });
  } catch {
    const transport = signal.aborted ? "timeout" : "connection";
    console.warn(JSON.stringify({ event: "push_unconfirmed", host, transport }));
    return "unconfirmed";
  }

  const { status } = response;
  if (status === 201 || status === 404 || status === 410) {
    void response.body?.cancel().catch(() => undefined);
    return status === 201 ? "accepted" : "dead";
  }
  const reason = await readReason(response);
  console.warn(JSON.stringify({ event: "push_unconfirmed", host, status, reason }));
  return "unconfirmed";
};
