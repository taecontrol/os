import { Data, Effect, Schema } from "effect";
import { Bindings } from "./bindings.ts";
import { readVapid } from "./config.ts";
import { decodeStored, query } from "./d1.ts";
import { Owner } from "./owner.ts";
import { Notification, type PushSubscription } from "./owner-contract.ts";
import { sendPush } from "./push.ts";
import { NotificationNotFound } from "./refusal.ts";
import { truncateUtf8 } from "./text.ts";

export class NoDevice extends Data.TaggedError("NoDevice") {}
export class PushNotConfirmed extends Data.TaggedError("PushNotConfirmed") {}

const decodeNotification = decodeStored(Notification);

const decodeSubscriptions = decodeStored(
  Schema.Array(
    Schema.Struct({
      endpoint: Schema.String,
      p256dh: Schema.String,
      auth: Schema.String,
      app_origin: Schema.String,
    }),
  ),
);

export const pushKey = Effect.gen(function* () {
  const env = yield* Bindings;
  const { VAPID_PUBLIC_KEY } = yield* Effect.fromResult(readVapid(env));
  return { publicKey: VAPID_PUBLIC_KEY };
});

export const saveSubscription = (subscription: typeof PushSubscription.Type, origin: string) =>
  Effect.gen(function* () {
    const { DB } = yield* Bindings;
    const { generation } = yield* Owner;
    yield* query(() =>
      DB.prepare(`INSERT INTO push_subscriptions (endpoint, p256dh, auth, app_origin, owner_generation)
        VALUES (?, ?, ?, ?, ?) ON CONFLICT (endpoint) DO UPDATE SET
        p256dh = excluded.p256dh, auth = excluded.auth, app_origin = excluded.app_origin,
        owner_generation = excluded.owner_generation`)
        .bind(
          subscription.endpoint,
          subscription.keys.p256dh,
          subscription.keys.auth,
          origin,
          generation,
        )
        .run(),
    );
  });

export const deleteSubscription = (endpoint: string) =>
  Effect.gen(function* () {
    const { DB } = yield* Bindings;
    const { generation } = yield* Owner;
    yield* query(() =>
      DB.prepare("DELETE FROM push_subscriptions WHERE endpoint = ? AND owner_generation = ?")
        .bind(endpoint, generation)
        .run(),
    );
  });

export const getNotification = (id: string) =>
  Effect.gen(function* () {
    const { DB } = yield* Bindings;
    const { generation } = yield* Owner;
    const row = yield* query(() =>
      DB.prepare(`SELECT n.message, n.details FROM notifications n
        JOIN audit_entries a ON a.id = n.audit_entry_id WHERE a.id = ? AND a.owner_generation = ?`)
        .bind(id, generation)
        .first(),
    );
    if (row === null) return yield* new NotificationNotFound();
    return yield* decodeNotification(row);
  });

const removeDeadSubscription = (db: D1Database, endpoint: string, auditEntryId: string) =>
  query(() =>
    db
      .prepare(`DELETE FROM push_subscriptions WHERE endpoint = ?
      AND owner_generation = (SELECT owner_generation FROM audit_entries WHERE id = ?)`)
      .bind(endpoint, auditEntryId)
      .run(),
  ).pipe(Effect.ignore);

export const sendNotification = (
  db: D1Database,
  keys: { readonly VAPID_PUBLIC_KEY: string; readonly VAPID_PRIVATE_KEY: string },
  auditEntryId: string,
  connectionName: string,
  { message, details }: { readonly message: string; readonly details?: string },
) =>
  Effect.gen(function* () {
    const [, read] = yield* query(() =>
      db.batch([
        db
          .prepare(`INSERT INTO notifications (audit_entry_id, message, details)
          SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM audit_entries WHERE id = ?1)`)
          .bind(auditEntryId, message, details ?? null),
        db
          .prepare(`SELECT s.endpoint, s.p256dh, s.auth, s.app_origin FROM push_subscriptions s
          JOIN audit_entries a ON a.owner_generation = s.owner_generation WHERE a.id = ?`)
          .bind(auditEntryId),
      ]),
    );
    const subscriptions = yield* decodeSubscriptions(read?.results);
    if (subscriptions.length === 0) return yield* new NoDevice();

    const title = truncateUtf8(connectionName, 1_000);
    const outcomes = yield* Effect.promise(() =>
      Promise.allSettled(
        subscriptions.map(async ({ endpoint, p256dh, auth, app_origin: origin }) => {
          const data = JSON.stringify({
            web_push: 8030,
            notification: { title, body: message, navigate: `${origin}/inbox/${auditEntryId}` },
          });
          const delivery = await sendPush(
            { endpoint, keys: { p256dh, auth } },
            {
              subject: origin,
              publicKey: keys.VAPID_PUBLIC_KEY,
              privateKey: keys.VAPID_PRIVATE_KEY,
            },
            data,
          );
          if (delivery === "dead")
            await Effect.runPromise(removeDeadSubscription(db, endpoint, auditEntryId));
          return delivery;
        }),
      ),
    );
    if (outcomes.some((outcome) => outcome.status === "fulfilled" && outcome.value === "accepted"))
      return;
    if (outcomes.some((outcome) => outcome.status === "rejected")) {
      return yield* Effect.die("Notification delivery failed");
    }
    if (
      outcomes.some((outcome) => outcome.status === "fulfilled" && outcome.value === "unconfirmed")
    ) {
      return yield* new PushNotConfirmed();
    }
    return yield* new NoDevice();
  });
