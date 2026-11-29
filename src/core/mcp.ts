import {
  createMcpHandler,
  ProtocolError,
  ProtocolErrorCode,
  Server,
} from "@modelcontextprotocol/server";
import { Cause, Data, Effect, Exit, Option, Schema } from "effect";
import { HttpServerResponse } from "effect/http";
import { Bindings } from "./bindings.ts";
import { notificationsSend } from "./capabilities.ts";
import { readVapid } from "./config.ts";
import { AuthenticatedConnection } from "./connections.ts";
import { makeGate } from "./gate.ts";
import { sendNotification } from "./notifications.ts";
import { webRequest } from "./oauth.ts";
import { noStore, Unavailable } from "./refusal.ts";

const messageLimit = 200;
const detailsLimit = 10_000;
const messageLength = `1 to ${messageLimit} UTF-16 code units`;
const detailsLength = `up to ${detailsLimit.toLocaleString("en-US")} UTF-16 code units`;

const notificationTool = {
  name: "send_notification",
  description:
    "Send the owner a push notification on their phone. The title is your connection's name. `message` is the short text the phone shows; put anything longer in `details`, as Markdown, which the owner reads when they open it.",
  inputSchema: {
    type: "object" as const,
    properties: {
      message: {
        type: "string",
        minLength: 1,
        pattern: "\\S",
        description: `Non-blank plain text, ${messageLength}.`,
      },
      details: { type: "string", description: `Markdown, ${detailsLength}.` },
    },
    required: ["message"],
    additionalProperties: false,
  },
};

class InvalidInput extends Data.TaggedError("InvalidInput") {}

const decodeArguments = Schema.decodeUnknownEffect(
  Schema.Struct({
    message: Schema.String.check(Schema.isMaxLength(messageLimit), Schema.isPattern(/\S/u)),
    details: Schema.optionalKey(Schema.String.check(Schema.isMaxLength(detailsLimit))),
  }),
  { onExcessProperty: "error" },
);

const unavailable = "OS is unavailable.";
const unconfirmed =
  "OS could not confirm that the push service accepted the notification, so it may still arrive.";

const toolResult = (text: string, isError = false) => ({
  ...(isError ? { isError } : {}),
  content: [{ type: "text" as const, text }],
});

export const mcp = Effect.gen(function* () {
  const request = yield* webRequest;
  if (request.method !== "POST") {
    return noStore(HttpServerResponse.empty({ status: 405, headers: { allow: "POST" } }));
  }

  const env = yield* Bindings;
  const connection = yield* AuthenticatedConnection;
  const gate = makeGate(env.DB);
  const keys = yield* Effect.fromResult(readVapid(env));
  const handler = createMcpHandler(
    () => {
      const server = new Server({ name: "OS", version: "0.0.0" }, { capabilities: { tools: {} } });

      server.setRequestHandler("tools/list", async () => {
        const exit = await Effect.runPromiseExit(gate.visibleCapabilities(connection));
        if (Exit.isFailure(exit))
          throw new ProtocolError(ProtocolErrorCode.InternalError, unavailable);
        return { tools: exit.value.includes(notificationsSend) ? [notificationTool] : [] };
      });

      server.setRequestHandler("tools/call", async ({ params }) => {
        if (params.name !== notificationTool.name)
          return toolResult("This tool does not exist.", true);

        const exit = await Effect.runPromiseExit(
          Effect.suspend(() =>
            gate.run(connection, notificationsSend, {}, ({ auditEntryId }) =>
              decodeArguments(params.arguments).pipe(
                Effect.mapError(() => new InvalidInput()),
                Effect.flatMap((input) =>
                  sendNotification(env.DB, keys, auditEntryId, connection.name, input),
                ),
              ),
            ),
          ),
        );
        if (Exit.isSuccess(exit)) return toolResult("Sent to the owner's phone.");
        if (Cause.hasDies(exit.cause)) return toolResult(unconfirmed, true);
        const failure = Cause.findErrorOption(exit.cause);
        if (Option.isNone(failure)) return toolResult(unconfirmed, true);
        const error = failure.value;
        switch (error._tag) {
          case "Denied":
            return toolResult(
              error.reason === "approval_unavailable"
                ? "This call needs the owner's approval, which OS cannot ask for yet."
                : "This connection is not allowed to send notifications.",
              true,
            );
          case "InvalidInput":
            return toolResult(
              `Provide a non-blank message of ${messageLength} and optional details of ${detailsLength}.`,
              true,
            );
          case "NoDevice":
            return toolResult("The owner has no device with notifications turned on.", true);
          case "PushNotConfirmed":
            return toolResult(unconfirmed, true);
          case "Unavailable":
            return toolResult(unavailable, true);
        }
      });
      return server;
    },
    { legacy: "stateless" },
  );

  const response = yield* Effect.tryPromise({
    try: () => handler.fetch(request),
    catch: () => new Unavailable(),
  });
  return noStore(HttpServerResponse.fromWeb(response));
});
