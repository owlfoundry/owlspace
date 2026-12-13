import { test as base, expect } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { createServer } from "node:net";
import process from "node:process";
import { fileURLToPath } from "node:url";

function docker(...args: string[]) {
  return execFileSync("docker", args, { encoding: "utf8" }).trim();
}

function psql(container: string, sql: string) {
  return docker(
    "exec",
    container,
    "psql",
    "-h",
    "127.0.0.1",
    "-U",
    "owlspace",
    "-d",
    "postgres",
    "-v",
    "ON_ERROR_STOP=1",
    "-c",
    sql,
  );
}

async function port() {
  const listener = createServer().listen(0, "127.0.0.1");
  await once(listener, "listening");
  const address = listener.address();
  if (!address || typeof address === "string")
    throw new Error("Could not allocate a test port");
  await new Promise<void>((resolve, reject) =>
    listener.close((error) => (error ? reject(error) : resolve())),
  );
  return address.port;
}

export const test = base.extend<{
  server: { origin: string; basePath: string };
}>({
  server: async ({ request }, use, info) => {
    const basePath = info.project.name.startsWith("subpath") ? "/app/" : "/";
    const container = process.env.OWLSPACE_E2E_PG_CONTAINER;
    const pgAddr = process.env.OWLSPACE_E2E_PG_ADDR;
    if (!container || !pgAddr) {
      throw new Error(
        "Shared Playwright PostgreSQL container was not initialized",
      );
    }
    const dbName = `owlspace_e2e_${randomUUID().replaceAll("-", "")}`;
    psql(container, `CREATE DATABASE ${dbName}`);
    try {
      const bind = `127.0.0.1:${await port()}`;
      const origin = `http://${bind}`;
      const postgres = `postgres://owlspace@${pgAddr}/${dbName}`;
      const binary =
        process.env.OWLSPACE_SERVER_BIN ??
        fileURLToPath(
          new URL("../../../../target/debug/owlspace-server", import.meta.url),
        );
      const server = spawn(
        binary,
        [
          "--mode",
          "all",
          "--bind",
          bind,
          "--migration-mode",
          "apply",
          "--pwa-base-path",
          basePath,
        ],
        {
          env: {
            PATH: process.env.PATH,
            OWLSPACE_PUBLIC_ORIGIN: origin,
            OWLSPACE_DATABASE_URL: postgres,
            OWLSPACE_MIGRATION_DATABASE_URL: postgres,
          },
          stdio: ["ignore", "pipe", "pipe"],
        },
      );
      let diagnostics = "";
      server.stdout?.setEncoding("utf8").on("data", (line: string) => {
        diagnostics += line;
      });
      server.stderr?.setEncoding("utf8").on("data", (line: string) => {
        diagnostics += line;
      });
      server.on("error", (error) => {
        diagnostics += error.message;
      });
      try {
        await expect
          .poll(
            async () => {
              try {
                return (await request.get(`${origin}/readyz`)).status();
              } catch {
                return 0;
              }
            },
            {
              timeout: 20_000,
              message: "Wait for PostgreSQL migrations and OwlSpace startup",
            },
          )
          .toBe(200);
        await use({ origin, basePath });
      } finally {
        if (
          server.pid &&
          server.exitCode === null &&
          server.signalCode === null
        ) {
          const stopped = once(server, "exit");
          server.kill("SIGTERM");
          await stopped;
        }
        await info.attach("owlspace-server", {
          body: diagnostics,
          contentType: "text/plain",
        });
      }
    } finally {
      try {
        psql(container, `DROP DATABASE IF EXISTS ${dbName} WITH (FORCE)`);
      } catch {
        // Best-effort per-test database cleanup before container teardown.
      }
    }
  },
});
export { expect } from "@playwright/test";
