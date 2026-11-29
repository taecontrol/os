import { Schema } from "effect";
import {
  HttpApi,
  HttpApiEndpoint,
  HttpApiGroup,
  HttpApiMiddleware,
  HttpApiSchema,
} from "effect/http-api";
import type { Bindings } from "./bindings.ts";
import { GrantMode, Grants } from "./capabilities.ts";
import { PushAuthKey, PushPublicKey } from "./config.ts";
import type { Owner } from "./owner.ts";
import { refusalSchema, SetupIncompleteResponse } from "./refusal.ts";

const ById = Schema.Struct({ id: Schema.String });
const ByGrant = Schema.Struct({ id: Schema.String, capability: Schema.String });
export const GrantPayload = Schema.Struct({ mode: GrantMode });

export const ConsentRequest = Schema.Struct({
  client: Schema.Struct({ name: Schema.String, domain: Schema.String }),
  redirect: Schema.Struct({ host: Schema.String, loopback: Schema.Boolean }),
  expiresInDays: Schema.Int,
  expiresAt: Schema.Int,
});

export const ConsentDecision = Schema.Union([
  Schema.Struct({
    decision: Schema.Literal("allow"),
    name: Schema.String,
    grants: Schema.optionalKey(Grants),
  }),
  Schema.Struct({ decision: Schema.Literal("deny") }),
]);

export const Capability = Schema.Struct({
  id: Schema.String,
  title: Schema.String,
  description: Schema.String,
  scope: Schema.Literal("installation"),
  modes: Schema.Array(GrantMode),
});

export const Connection = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  status: Schema.Literals(["active", "expired", "revoked"]),
  expiresAt: Schema.Int,
  revokedAt: Schema.NullOr(Schema.Int),
  lastUsedAt: Schema.NullOr(Schema.Int),
  grants: Grants,
});

export const AuditEntry = Schema.Struct({
  id: Schema.String,
  occurredAt: Schema.Int,
  finishedAt: Schema.NullOr(Schema.Int),
  connection: Schema.Struct({ id: Schema.String, name: Schema.String }),
  capability: Schema.NullOr(Schema.String),
  outcome: Schema.Literals(["denied", "succeeded", "failed", "unfinished"]),
  reason: Schema.NullOr(Schema.String),
  annotation: Schema.Struct({
    session: Schema.NullOr(Schema.String),
    purpose: Schema.NullOr(Schema.String),
  }),
});

export const AuditPage = Schema.Struct({
  entries: Schema.Array(AuditEntry),
  nextCursor: Schema.NullOr(Schema.String),
});

const PushEndpoint = Schema.String.check(
  Schema.makeFilter((value) => {
    const url = URL.parse(value);
    return url !== null && url.protocol === "https:" && !url.username && !url.password && !url.hash;
  }),
);
export const PushSubscriptionEndpoint = Schema.Struct({ endpoint: PushEndpoint });
export const PushSubscription = Schema.Struct({
  endpoint: PushEndpoint,
  keys: Schema.Struct({ p256dh: PushPublicKey, auth: PushAuthKey }),
});

export const Notification = Schema.Struct({
  message: Schema.String,
  details: Schema.NullOr(Schema.String),
});

const AuditQuery = Schema.Struct({
  connection: Schema.optionalKey(Schema.String),
  cursor: Schema.optionalKey(Schema.String),
  limit: Schema.optionalKey(Schema.NumberFromString.check(Schema.isInt(), Schema.isGreaterThan(0))),
});

export const timingKinds = ["cold-open", "navigation"] as const;

export const TimingReport = Schema.Struct({
  build: Schema.String.check(Schema.isPattern(/^[a-z0-9]{1,32}$/u)),
  samples: Schema.Array(
    Schema.Struct({
      kind: Schema.Literals(timingKinds),
      ms: Schema.Number.check(Schema.isFinite(), Schema.isBetween({ minimum: 0, maximum: 60_000 })),
    }),
  ).check(Schema.isNonEmpty()),
});

const connectionError = refusalSchema("ConnectionNotFound");
const consentError = refusalSchema("ConsentNotFound");
const invalidRequest = refusalSchema("InvalidRequest");
const grantErrors = [
  connectionError,
  refusalSchema("CapabilityNotFound"),
  refusalSchema("ConnectionRevoked"),
];

export class OwnerApiAccess extends HttpApiMiddleware.Service<
  OwnerApiAccess,
  { requires: Bindings; provides: Owner }
>()("os/core/OwnerApiAccess", {
  error: [
    SetupIncompleteResponse,
    refusalSchema("AgentCredentialRejected"),
    refusalSchema("Unauthenticated"),
    refusalSchema("NotOwner"),
    refusalSchema("OwnerLocked"),
    refusalSchema("Unavailable"),
  ],
}) {}

export const OwnerApiGroup = HttpApiGroup.make("owner")
  .add(
    HttpApiEndpoint.get("capabilities", "/api/capabilities", { success: Schema.Array(Capability) }),
    HttpApiEndpoint.get("connections", "/api/connections", { success: Schema.Array(Connection) }),
    HttpApiEndpoint.get("connection", "/api/connections/:id", {
      params: ById,
      success: Connection,
      error: connectionError,
    }),
    HttpApiEndpoint.post("revoke", "/api/connections/:id/revoke", {
      params: ById,
      success: Connection,
      error: connectionError,
    }),
    HttpApiEndpoint.put("putGrant", "/api/connections/:id/grants/:capability", {
      params: ByGrant,
      payload: GrantPayload,
      success: Connection,
      error: [...grantErrors, invalidRequest],
    }),
    HttpApiEndpoint.delete("deleteGrant", "/api/connections/:id/grants/:capability", {
      params: ByGrant,
      success: Connection,
      error: grantErrors,
    }),
    HttpApiEndpoint.get("audit", "/api/audit", {
      query: AuditQuery,
      success: AuditPage,
      error: invalidRequest,
    }),
    HttpApiEndpoint.get("auditEntry", "/api/audit/:id", {
      params: ById,
      success: AuditEntry,
      error: refusalSchema("AuditEntryNotFound"),
    }),
    HttpApiEndpoint.get("notification", "/api/notifications/:id", {
      params: ById,
      success: Notification,
      error: refusalSchema("NotificationNotFound"),
    }),
    HttpApiEndpoint.get("pushKey", "/api/push/key", {
      success: Schema.Struct({ publicKey: PushPublicKey }),
    }),
    HttpApiEndpoint.put("putPushSubscription", "/api/push/subscription", {
      payload: PushSubscription,
      success: HttpApiSchema.NoContent,
      error: invalidRequest,
    }),
    HttpApiEndpoint.delete("deletePushSubscription", "/api/push/subscription", {
      payload: PushSubscriptionEndpoint,
      success: HttpApiSchema.NoContent,
      error: invalidRequest,
    }),
    HttpApiEndpoint.get("consent", "/api/consent/:id", {
      params: ById,
      success: ConsentRequest,
      error: consentError,
    }),
    HttpApiEndpoint.post("decideConsent", "/api/consent/:id", {
      params: ById,
      payload: ConsentDecision,
      success: Schema.Struct({ redirectUrl: Schema.String }),
      error: [consentError, invalidRequest, refusalSchema("CapabilityNotFound")],
    }),
    HttpApiEndpoint.post("timings", "/api/timings", {
      payload: TimingReport,
      success: HttpApiSchema.NoContent,
      error: invalidRequest,
    }),
  )
  .middleware(OwnerApiAccess);

export const OwnerApi = HttpApi.make("os").add(OwnerApiGroup);
