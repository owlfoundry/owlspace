import { test as base, expect } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:net";
import process from "node:process";
import { fileURLToPath } from "node:url";

function docker(...args: string[]) {
  return execFileSync("docker", args, { encoding: "utf8" }).trim();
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
    const container = docker(
      "run",
      "--rm",
      "--detach",
      "--label",
      "org.owlspace.test-postgres=pwa",
      "--publish",
      "127.0.0.1::5432",
      "--tmpfs",
      "/var/lib/postgresql/data",
      "--env",
      "POSTGRES_USER=owlspace",
      "--env",
      "POSTGRES_HOST_AUTH_METHOD=trust",
      "postgres:17-bookworm",
    );
    try {
      await expect
        .poll(() => {
          try {
            return docker(
              "exec",
              container,
              "pg_isready",
              "-h",
              "127.0.0.1",
              "-U",
              "owlspace",
              "-d",
              "postgres",
            );
          } catch {
            return "waiting";
          }
        })
        .toContain("accepting connections");
      const bind = `127.0.0.1:${await port()}`;
      const origin = `http://${bind}`;
      const postgres = `postgres://owlspace@${docker("port", container, "5432/tcp")}/postgres`;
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
      docker("rm", "-f", container);
    }
  },
});
export { expect } from "@playwright/test";
