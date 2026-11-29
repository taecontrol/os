import { Cause, Effect, Exit, Option } from "effect";
import { FetchHttpClient, HttpClient, HttpClientError, HttpClientRequest } from "effect/http";
import { HttpApiClient } from "effect/http-api";
import { OwnerApi } from "../core/owner-contract.ts";

const client = Effect.runSync(
  HttpApiClient.make(OwnerApi, {
    transformClient: HttpClient.mapRequest(
      HttpClientRequest.setHeader("x-requested-with", "XMLHttpRequest"),
    ),
  }).pipe(Effect.provide(FetchHttpClient.layer)),
);

export type OwnerClient = typeof client.owner;

export type Failure =
  | { readonly kind: "refused"; readonly code: string; readonly missing: ReadonlyArray<string> }
  | { readonly kind: "signed-out" }
  | { readonly kind: "unanswered" }
  | { readonly kind: "unexpected"; readonly status: number };

export class ApiFailure extends Error {
  constructor(readonly failure: Failure) {
    super(failure.kind === "refused" ? failure.code : failure.kind);
  }
}

const isRefusal = (
  error: unknown,
): error is { readonly error: string; readonly missing?: ReadonlyArray<string> } =>
  typeof error === "object" &&
  error !== null &&
  "error" in error &&
  typeof error.error === "string";

const classify = <E>(cause: Cause.Cause<E>): Failure => {
  const found = Cause.findErrorOption(cause);
  if (Option.isNone(found)) return { kind: "unexpected", status: 0 };
  const error: unknown = found.value;
  if (isRefusal(error)) {
    return error.error === "unauthenticated"
      ? { kind: "signed-out" }
      : { kind: "refused", code: error.error, missing: error.missing ?? [] };
  }
  if (HttpClientError.isHttpClientError(error)) {
    const status = error.response?.status;
    if (status === undefined) return { kind: "unanswered" };
    return status === 401 ? { kind: "signed-out" } : { kind: "unexpected", status };
  }
  return { kind: "unexpected", status: 0 };
};

export const call = async <A, E>(
  request: (owner: OwnerClient) => Effect.Effect<A, E>,
  init?: { readonly signal?: AbortSignal; readonly keepalive?: boolean },
): Promise<A> => {
  const effect = init?.keepalive
    ? Effect.provideService(request(client.owner), FetchHttpClient.RequestInit, {
        keepalive: true,
      })
    : request(client.owner);
  const exit = await Effect.runPromiseExit(effect, { signal: init?.signal });
  if (Exit.isSuccess(exit)) return exit.value;
  throw new ApiFailure(classify(exit.cause));
};

export const failureOf = (error: unknown): Failure =>
  error instanceof ApiFailure ? error.failure : { kind: "unexpected", status: 0 };

export const refusedWith = (error: unknown, ...codes: ReadonlyArray<string>) => {
  const failure = failureOf(error);
  return failure.kind === "refused" && codes.includes(failure.code);
};
