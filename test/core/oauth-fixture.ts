import { expect } from "vite-plus/test";
import {
  base64url,
  claudeCode,
  type Installation,
  installationOrigin,
  makeKey,
  signedBy,
} from "./installation.ts";

export const accessKey = await makeKey("access");
export const owner = await signedBy(accessKey);

export const callback = "http://localhost:51234/callback";
export const state = "client-state";
export const formEncoded = { "content-type": "application/x-www-form-urlencoded" };
export const approval = {
  decision: "allow",
  name: "Claude Code on laptop",
  grants: [{ capability: "notifications.send", mode: "allow" }],
} as const;

export const form = (
  fields: Record<string, string>,
  clientIds: ReadonlyArray<string> = [claudeCode],
) => {
  const params = new URLSearchParams(fields);
  for (const clientId of clientIds) params.append("client_id", clientId);
  return params.toString();
};

export const pkce = async () => {
  const verifier = base64url(crypto.getRandomValues(new Uint8Array(32)));
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return { verifier, challenge: base64url(new Uint8Array(digest)) };
};

export const authorizePath = (
  challenge: string,
  clientIds: ReadonlyArray<string>,
  origin: string,
) =>
  `/authorize?${form(
    {
      response_type: "code",
      redirect_uri: callback,
      code_challenge: challenge,
      code_challenge_method: "S256",
      state,
      resource: `${origin}/mcp`,
    },
    clientIds,
  )}`;

export const startSignIn = async (installation: Installation, origin = installationOrigin) => {
  const { verifier, challenge } = await pkce();
  const response = await installation.request(authorizePath(challenge, [claudeCode], origin), {
    headers: owner,
    origin,
  });
  const location = response.headers.get("location") ?? "";
  const id = /^\/consent\/([0-9a-f]+)$/u.exec(location)?.[1];
  if (id === undefined) throw new Error(`authorize answered ${response.status} ${location}`);
  return { id, verifier, origin };
};

type Consent = Awaited<ReturnType<typeof startSignIn>>;

export const approve = async (
  installation: Installation,
  consent: Consent,
  origin = consent.origin,
) => {
  const response = await installation.request(`/api/consent/${consent.id}`, {
    method: "POST",
    headers: { ...owner, "content-type": "application/json" },
    body: JSON.stringify(approval),
    origin,
  });
  expect(response.status).toBe(200);
  return new URL(((await response.json()) as { redirectUrl: string }).redirectUrl).searchParams;
};

export const tokenRequest = (
  installation: Installation,
  fields: Record<string, string>,
  origin = installationOrigin,
) =>
  installation.request("/oauth/token", {
    method: "POST",
    headers: formEncoded,
    body: form({ ...fields, resource: `${origin}/mcp` }),
    origin,
  });

export const redeem = (installation: Installation, consent: Consent, code: string | null) =>
  tokenRequest(
    installation,
    {
      grant_type: "authorization_code",
      code: code ?? "",
      code_verifier: consent.verifier,
      redirect_uri: callback,
    },
    consent.origin,
  );

export const issuedTokens = async (response: Response) => {
  expect(response.status).toBe(200);
  return (await response.json()) as {
    access_token: string;
    refresh_token: string;
    expires_in: number;
  };
};
