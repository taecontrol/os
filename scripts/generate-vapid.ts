import { writeFile } from "node:fs/promises";

const output = process.argv[2];
if (output === undefined) throw new Error("Usage: node scripts/generate-vapid.ts <file.json>");

const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, [
  "sign",
  "verify",
]);
const [publicKey, privateKey] = await Promise.all([
  crypto.subtle.exportKey("raw", pair.publicKey),
  crypto.subtle.exportKey("jwk", pair.privateKey),
]);
if (privateKey.d === undefined) throw new Error("Could not export the VAPID key pair.");

const keys = {
  VAPID_PUBLIC_KEY: Buffer.from(publicKey).toString("base64url"),
  VAPID_PRIVATE_KEY: privateKey.d,
};
await writeFile(output, `${JSON.stringify(keys, null, 2)}\n`, { mode: 0o600, flag: "wx" });
