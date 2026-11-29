import { env } from "cloudflare:workers";
import { Effect, Result, Schema } from "effect";
import { expect, it, vi } from "vite-plus/test";
import { notificationsSend } from "../../src/core/capabilities.ts";
import { OwnerEmail } from "../../src/core/config.ts";
import { makeGate } from "../../src/core/gate.ts";
import { saveSubscription, sendNotification } from "../../src/core/notifications.ts";
import { Owner, readOwner } from "../../src/core/owner.ts";
import { auditRows, runCore, seedConnection } from "./connection-fixture.ts";
import { base64url, install, installationOrigin } from "./installation.ts";
import { accessKey, approve, issuedTokens, owner, redeem, startSignIn } from "./oauth-fixture.ts";

const keyPair = () =>
  crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, [
    "deriveBits",
  ]) as Promise<CryptoKeyPair>;
const rawPublic = async (key: CryptoKey) =>
  base64url(new Uint8Array((await crypto.subtle.exportKey("raw", key)) as ArrayBuffer));
const vapid = await keyPair();
const receiver = await keyPair();
const privateKey = (await crypto.subtle.exportKey("jwk", vapid.privateKey)) as JsonWebKey;
if (privateKey.d === undefined) throw new Error("Synthetic VAPID key has no private scalar");
const keys = {
  VAPID_PUBLIC_KEY: await rawPublic(vapid.publicKey),
  VAPID_PRIVATE_KEY: privateKey.d,
};
const subscriptionKeys = {
  p256dh: await rawPublic(receiver.publicKey),
  auth: base64url(crypto.getRandomValues(new Uint8Array(16))),
};

const host = "push.example.invalid";
const endpointFor = (name: string) => `https://${host}/subscriptions/${name}-private-endpoint`;
const tool = "send_notification";
const sent = "Sent to the owner's phone.";
const noDevice = "The owner has no device with notifications turned on.";
const unconfirmed =
  "OS could not confirm that the push service accepted the notification, so it may still arrive.";

const subscriptions = async () => {
  const { results } = await env.DB.prepare(
    "SELECT endpoint FROM push_subscriptions ORDER BY endpoint",
  ).all<{ endpoint: string }>();
  return results.map(({ endpoint }) => endpoint);
};

const bodies = async () => (await env.DB.prepare("SELECT * FROM notifications").all()).results;

type PushReply = number | "transport" | { readonly status: number; readonly reason: string };

const pushInstallation = async () => {
  const replies = new Map<string, PushReply>();
  const attempts: Array<Request> = [];
  const installation = await install([accessKey], (request) => {
    if (new URL(request.url).host !== host) return;
    attempts.push(request);
    const reply = replies.get(request.url);
    if (reply === "transport") throw new TypeError("Synthetic transport failure");
    if (typeof reply === "number") return new Response(null, { status: reply });
    if (reply !== undefined)
      return Response.json({ reason: reply.reason }, { status: reply.status });
    throw new Error("Unexpected push endpoint");
  });
  const ownerHeaders = { ...owner, "content-type": "application/json" };
  const register = async (name: string, reply: PushReply = 201) => {
    const endpoint = endpointFor(name);
    replies.set(endpoint, reply);
    const response = await installation.request("/api/push/subscription", {
      method: "PUT",
      headers: ownerHeaders,
      body: JSON.stringify({ endpoint, keys: subscriptionKeys }),
    });
    expect(response.status).toBe(204);
    return endpoint;
  };
  return { installation, ownerHeaders, register, attempts };
};

type ToolResult = {
  readonly content: ReadonlyArray<{ readonly text: string }>;
  readonly isError?: boolean;
};
type ListedTool = {
  readonly name: string;
  readonly inputSchema: {
    readonly properties: Record<
      string,
      { readonly description: string; readonly maxLength?: number }
    >;
  };
};

const connectPushAgent = async (installation: Awaited<ReturnType<typeof install>>) => {
  const consent = await startSignIn(installation);
  const code = (await approve(installation, consent)).get("code");
  const { access_token } = await issuedTokens(await redeem(installation, consent, code));
  const responses: Array<string> = [];
  let sequence = 0;
  const rpc = async <T>(method: string, params: object) => {
    const id = ++sequence;
    const response = await installation.request("/mcp", {
      method: "POST",
      headers: {
        accept: "application/json, text/event-stream",
        "content-type": "application/json",
        "mcp-protocol-version": "2025-06-18",
        authorization: `Bearer ${access_token}`,
      },
      body: JSON.stringify({ jsonrpc: "2.0", id, method, params }),
      env: keys,
    });
    expect(response.status).toBe(200);
    const body = await response.text();
    responses.push(body);
    const json = response.headers.get("content-type")?.includes("text/event-stream")
      ? body
          .split("\n")
          .find((line) => line.startsWith("data: "))
          ?.slice(6)
      : body;
    expect(json).toBeDefined();
    const decoded = JSON.parse(json ?? "") as { id: number; result: T; error?: unknown };
    expect(decoded.error).toBeUndefined();
    expect(decoded).toMatchObject({ id, result: expect.any(Object) });
    return decoded.result;
  };
  return {
    list: () => rpc<{ tools: ReadonlyArray<ListedTool> }>("tools/list", {}),
    call: (input: object, name = tool) => rpc<ToolResult>("tools/call", { name, arguments: input }),
    responses,
  };
};

const resultIs = (result: ToolResult, message: string) => {
  expect(result.isError ?? false).toBe(message !== sent);
  expect(result.content).toEqual([{ type: "text", text: message }]);
};

it("discovers the current grant and audits malformed notification calls at the MCP boundary", async () => {
  const { installation, ownerHeaders, register, attempts } = await pushInstallation();
  const agent = await connectPushAgent(installation);
  const { tools } = await agent.list();
  expect(tools.map(({ name }) => name)).toEqual([tool]);
  const fields = tools[0]?.inputSchema.properties;
  expect.soft(fields?.message?.description ?? "").toContain("200 UTF-16 code units");
  expect.soft(fields?.details?.description ?? "").toContain("10,000 UTF-16 code units");
  expect.soft(fields?.message?.maxLength).toBeUndefined();
  expect.soft(fields?.details?.maxLength).toBeUndefined();

  const connection = await env.DB.prepare("SELECT id FROM connections").first<{ id: string }>();
  const grantPath = `/api/connections/${connection?.id}/grants/notifications.send`;
  const changeGrant = async (method: "DELETE" | "PUT") => {
    const reply = await installation.request(grantPath, {
      method,
      headers: ownerHeaders,
      body: method === "PUT" ? JSON.stringify({ mode: "allow" }) : undefined,
    });
    expect(reply.status).toBe(200);
  };
  await register("authorized");
  await changeGrant("DELETE");
  expect(await agent.list()).toEqual({ tools: [] });
  const invalid = { message: "Report", details: false };
  expect.soft(await agent.call(invalid)).toMatchObject({
    isError: true,
    content: [{ type: "text", text: "This connection is not allowed to send notifications." }],
  });
  expect.soft(await auditRows()).toMatchObject([{ outcome: "denied", reason: "not_granted" }]);

  await changeGrant("PUT");
  const malformed = await agent.call(invalid);
  expect(malformed.isError).toBe(true);
  expect.soft(malformed.content[0]?.text).toContain("200 UTF-16 code units");
  expect.soft(malformed.content[0]?.text).toContain("10,000 UTF-16 code units");
  expect(await auditRows()).toMatchObject([
    { outcome: "denied", reason: "not_granted" },
    { outcome: "failed", reason: "InvalidInput" },
  ]);
  resultIs(await agent.call({ message: "Unused" }, "unknown_tool"), "This tool does not exist.");
  expect(await auditRows()).toHaveLength(2);
  expect(attempts).toHaveLength(0);
  expect(await bodies()).toEqual([]);

  const emoji = "😀";
  for (const [field, limit] of [
    ["message", 100],
    ["details", 5_000],
  ] as const) {
    resultIs(await agent.call({ message: "Report", [field]: emoji.repeat(limit) }), sent);
    const long = await agent.call({ message: "Report", [field]: emoji.repeat(limit + 1) });
    expect(long).toEqual(malformed);
  }
  expect(attempts).toHaveLength(2);
  expect(await bodies()).toHaveLength(2);
  expect((await auditRows()).map(({ reason }) => reason)).toEqual([
    "not_granted",
    "InvalidInput",
    null,
    "InvalidInput",
    null,
    "InvalidInput",
  ]);
});

it("decides delivery from all push replies and keeps private data out of MCP, audit and logs", async ({
  onTestFinished,
}) => {
  const { installation, register, attempts, ownerHeaders } = await pushInstallation();
  const { call, responses } = await connectPushAgent(installation);
  const captures = (["warn", "info", "error", "log"] as const).map((level) =>
    vi.spyOn(console, level).mockImplementation(() => undefined),
  );
  onTestFinished(() => captures.forEach((capture) => capture.mockRestore()));

  const cases: ReadonlyArray<{
    readonly replies: ReadonlyArray<PushReply>;
    readonly text: string;
    readonly reason: string | null;
    readonly keep: ReadonlyArray<number>;
    readonly failPrune?: boolean;
  }> = [
    { replies: [], text: noDevice, reason: "NoDevice", keep: [] },
    { replies: [404, 410], text: noDevice, reason: "NoDevice", keep: [] },
    { replies: [410, 201], text: sent, reason: null, keep: [1] },
    { replies: [410, 429], text: unconfirmed, reason: "PushNotConfirmed", keep: [1] },
    {
      replies: [
        { status: 403, reason: `Unknown reason for ${endpointFor("4-0")}` },
        { status: 429, reason: "TooManyRequests" },
        500,
        "transport",
      ],
      text: unconfirmed,
      reason: "PushNotConfirmed",
      keep: [0, 1, 2, 3],
    },
    { replies: [410, 201], text: sent, reason: null, keep: [0, 1], failPrune: true },
  ];
  const privateEndpoints: Array<string> = [];
  for (const [index, example] of cases.entries()) {
    await env.DB.prepare("DELETE FROM push_subscriptions").run();
    attempts.length = 0;
    const devices = await Promise.all(
      example.replies.map((reply, n) => register(`${index}-${n}`, reply)),
    );
    privateEndpoints.push(...devices);
    if (example.failPrune) {
      await env.DB.prepare(`CREATE TRIGGER reject_prune BEFORE DELETE ON push_subscriptions
        BEGIN SELECT RAISE(ABORT, 'prune refused by fixture'); END`).run();
    }
    const result = await call({ message: `Delivery case ${index}` });
    resultIs(result, example.text);
    expect(attempts.map(({ url }) => url).sort()).toEqual(devices);
    expect(await subscriptions()).toEqual(example.keep.map((n) => devices[n]));
    const latest = (await auditRows()).at(-1);
    expect(latest).toMatchObject({
      outcome: example.text === sent ? "succeeded" : "failed",
      reason: example.reason,
    });
    if (index === 0) {
      if (typeof latest?.id !== "string") throw new Error("Missing audit ID for the delivery");
      const saved = await installation.request(`/api/notifications/${latest.id}`, {
        headers: ownerHeaders,
      });
      expect(await saved.json()).toEqual({ message: "Delivery case 0", details: null });
    }
    if (example.failPrune) {
      await env.DB.prepare("DROP TRIGGER reject_prune").run();
      const headers = attempts[0]?.headers;
      expect(headers?.get("ttl")).toBe("86400");
      expect(headers?.get("urgency")).toBe("high");
      expect(headers?.get("topic")).toBeNull();
    }
  }

  await env.DB.prepare("DELETE FROM push_subscriptions").run();
  const defective = await register("oversized");
  privateEndpoints.push(defective);
  await env.DB.prepare("UPDATE push_subscriptions SET app_origin = ? WHERE endpoint = ?")
    .bind(`https://${"a".repeat(4_500)}.invalid`, defective)
    .run();
  attempts.length = 0;
  resultIs(await call({ message: "Encryption should fail before fetch" }), unconfirmed);
  expect((await auditRows()).at(-1)).toMatchObject({ outcome: "failed", reason: "defect" });
  expect(attempts).toHaveLength(0);

  const logs = captures.flatMap(({ mock }) => mock.calls);
  expect(logs).toContainEqual([
    JSON.stringify({ event: "push_unconfirmed", host, status: 429, reason: "TooManyRequests" }),
  ]);
  const disclosure = JSON.stringify([
    responses,
    await auditRows(),
    logs.map((parts) => parts.map((part) => (part instanceof Error ? String(part) : part))),
  ]);
  for (const [label, materials] of [
    ["VAPID signing material", [keys.VAPID_PRIVATE_KEY]],
    ["subscription endpoint", privateEndpoints],
    ["subscription keys", Object.values(subscriptionKeys)],
  ] as const) {
    expect(
      materials.some((value) => disclosure.includes(value)),
      label,
    ).toBe(false);
  }
  expect(logs).toContainEqual([JSON.stringify({ event: "push_unconfirmed", host, status: 403 })]);
});

it("keeps a send and a stale subscription write with the owner that authorized them", async () => {
  const { register, attempts } = await pushInstallation();
  const connection = await seedConnection("Build bot before reset");
  const { generation } = await runCore(readOwner(env.DB));
  const email = Schema.decodeUnknownSync(OwnerEmail)(env.OWNER_EMAIL);
  const oldEndpoint = await register("old-owner");
  const send = makeGate(env.DB).run(connection, notificationsSend, {}, ({ auditEntryId }) =>
    Effect.promise(async () => {
      expect(await subscriptions()).toEqual([oldEndpoint]);
      expect(await auditRows()).toMatchObject([{ id: auditEntryId, outcome: null }]);

      const reset = await env.DB.prepare(
        "REPLACE INTO owner (id, generation, email) VALUES (1, ?, NULL)",
      )
        .bind(generation + 1)
        .run();
      expect(reset.success).toBe(true);
      expect.soft(await subscriptions()).toEqual([]);
      const replacement = await register("new-owner");
      const delivery = await Effect.runPromise(
        Effect.result(
          sendNotification(env.DB, keys, auditEntryId, connection.name, { message: "Old send" }),
        ),
      );
      expect(Result.isFailure(delivery) ? delivery.failure._tag : "sent").toBe("NoDevice");

      const stale = await runCore(
        Effect.result(
          saveSubscription(
            { endpoint: replacement, keys: subscriptionKeys },
            installationOrigin,
          ).pipe(Effect.provideService(Owner, { email, generation })),
        ),
      );
      expect(Result.isFailure(stale) ? stale.failure._tag : "saved").toBe("Unavailable");
      expect(await subscriptions()).toEqual([replacement]);
      expect(await auditRows()).toEqual([]);
      expect(await bodies()).toEqual([]);
      expect(attempts).toEqual([]);
    }),
  );
  await Effect.runPromise(send);
});
