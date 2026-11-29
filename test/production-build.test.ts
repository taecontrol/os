import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";
import { unstable_startWorker } from "wrangler";
import { describe, expect, it } from "vite-plus/test";
import { checkoutCopy, withoutVitest } from "./checkout-copy.ts";

const syntheticOwnerModule = "src/core/synthetic-owner.ts";

const ownerEmail = { OWNER_EMAIL: "owner@example.com" };
const completeConfig = {
  ...ownerEmail,
  ACCESS_ISSUER: "https://example-team.cloudflareaccess.com",
  ACCESS_AUDIENCE: "a".repeat(64),
};

function buildEnvironment(nodeEnv: string | undefined): NodeJS.ProcessEnv {
  const environment = withoutVitest({ NODE_ENV: nodeEnv });
  if (nodeEnv === undefined) delete environment.NODE_ENV;
  return environment;
}

function modulesInWorker(workerDir: string): ReadonlyArray<string> {
  expect(readdirSync(workerDir)).toEqual(expect.arrayContaining(["index.js", "index.js.map"]));
  const sourceMap = JSON.parse(readFileSync(join(workerDir, "index.js.map"), "utf8")) as {
    readonly sources: ReadonlyArray<string>;
  };
  return sourceMap.sources;
}

const initialAssetsBudget = 300 * 1024;

function initialAssetsGzipBytes(clientDir: string) {
  const html = readFileSync(join(clientDir, "index.html"), "utf8");
  const assets = [...html.matchAll(/(?:src|href)="\/(assets\/[^"]+\.(?:js|css))"/gu)].map(
    ([, path]) => path ?? "",
  );
  expect(new Set(assets.map((path) => path.split(".").at(-1)))).toEqual(new Set(["css", "js"]));
  return assets.reduce(
    (total, path) => total + gzipSync(readFileSync(join(clientDir, path))).byteLength,
    0,
  );
}

async function ownerResponse(workerDir: string, devVars: Record<string, string>) {
  writeFileSync(
    join(workerDir, ".dev.vars"),
    Object.entries(devVars)
      .map(([key, value]) => `${key}=${value}\n`)
      .join(""),
  );
  const worker = await unstable_startWorker({
    config: join(workerDir, "wrangler.json"),
    dev: { server: { port: 0 }, inspector: false, persist: false, logLevel: "none" },
  });
  try {
    const response = await worker.fetch("http://localhost/api/owner");
    return { status: response.status, body: await response.json() };
  } finally {
    await worker.dispose();
  }
}

describe.each([
  { label: "unset", nodeEnv: undefined },
  { label: "development", nodeEnv: "development" },
  { label: "test", nodeEnv: "test" },
])("vp build with NODE_ENV $label", ({ nodeEnv }) => {
  it("ships a Worker without the synthetic owner", { timeout: 120_000 }, async () => {
    const root = checkoutCopy("os-production-build-");
    try {
      const build = spawnSync("vp", ["build"], {
        cwd: root,
        env: buildEnvironment(nodeEnv),
        encoding: "utf8",
      });
      expect(build.status, build.stdout + build.stderr).toBe(0);

      const workerDir = join(root, "dist", "os_core");
      expect(
        modulesInWorker(workerDir).filter((module) => module.endsWith(syntheticOwnerModule)),
      ).toEqual([]);
      const deployed = JSON.parse(readFileSync(join(workerDir, "wrangler.json"), "utf8")) as {
        readonly observability?: { readonly redact_query_string?: unknown };
      };
      expect(deployed.observability?.redact_query_string).toBe(true);

      expect(await ownerResponse(workerDir, completeConfig)).toEqual({
        status: 401,
        body: { error: "unauthenticated" },
      });
      expect(await ownerResponse(workerDir, ownerEmail)).toEqual({
        status: 503,
        body: { error: "setup_incomplete", missing: ["ACCESS_ISSUER", "ACCESS_AUDIENCE"] },
      });
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

it("ships the initial JavaScript and CSS within 300 KB gzip", { timeout: 120_000 }, () => {
  const root = checkoutCopy("os-bundle-size-");
  try {
    const build = spawnSync("vp", ["build"], {
      cwd: root,
      env: buildEnvironment(undefined),
      encoding: "utf8",
    });
    expect(build.status, build.stdout + build.stderr).toBe(0);
    expect(initialAssetsGzipBytes(join(root, "dist", "client"))).toBeLessThanOrEqual(
      initialAssetsBudget,
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
