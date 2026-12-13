import { test as base, expect } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { mkdirSync } from "node:fs";
import {
  createServer as createHttpServer,
  request as proxyRequest,
} from "node:http";
import { createServer } from "node:net";
import process from "node:process";
import { fileURLToPath } from "node:url";

function docker(...args: string[]) {
  return execFileSync("docker", args, { encoding: "utf8" }).trim();
}

function psql(
  container: string,
  database: string,
  sql: string,
  tuplesOnly = false,
) {
  return docker(
    "exec",
    container,
    "psql",
    "-h",
    "127.0.0.1",
    "-U",
    "owlspace",
    "-d",
    database,
    ...(tuplesOnly ? ["-Atq"] : []),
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

async function objectStore(appOrigin: string) {
  const access = "owlspace";
  const key = "owlspace-test-secret";
  const bucket = "browser-files";
  const container = docker(
    "run",
    "--rm",
    "--detach",
    "--label",
    "org.owlspace.test-object-store=pwa",
    "--publish",
    "127.0.0.1::7070",
    "--env",
    `ROOT_ACCESS_KEY=${access}`,
    "--env",
    `ROOT_SECRET_KEY=${key}`,
    "versity/versitygw:v1.9.0",
    "--port",
    ":7070",
    "posix",
    "/tmp",
  );
  const upstream = new URL(`http://${docker("port", container, "7070/tcp")}`);
  // This is the isolated serving origin. It supplies bucket-edge CORS and nosniff,
  // while Versity checks the actual signature, checksum and GET response overrides.
  const edge = createHttpServer((incoming, outgoing) => {
    outgoing.setHeader("X-Content-Type-Options", "nosniff");
    if (incoming.headers.origin === appOrigin) {
      outgoing.setHeader("Access-Control-Allow-Origin", appOrigin);
      outgoing.setHeader("Vary", "Origin");
      outgoing.setHeader(
        "Access-Control-Allow-Methods",
        "PUT, GET, HEAD, OPTIONS",
      );
      outgoing.setHeader(
        "Access-Control-Allow-Headers",
        "content-type, x-amz-checksum-sha256",
      );
    }
    if (incoming.method === "OPTIONS") {
      outgoing.writeHead(204).end();
      return;
    }
    const proxy = proxyRequest(
      {
        hostname: upstream.hostname,
        port: upstream.port,
        path: incoming.url,
        method: incoming.method,
        headers: incoming.headers,
      },
      (response) => {
        outgoing.writeHead(response.statusCode ?? 502, response.headers);
        response.pipe(outgoing);
      },
    );
    proxy.on("error", () => outgoing.writeHead(502).end());
    incoming.pipe(proxy);
  });
  try {
    edge.listen(0, "127.0.0.1");
    await once(edge, "listening");
    const address = edge.address();
    if (!address || typeof address === "string")
      throw new Error("Could not allocate S3 edge port");
    const endpoint = `http://127.0.0.1:${address.port}`;
    await expect
      .poll(
        () => {
          try {
            return execFileSync(
              "curl",
              [
                "--silent",
                "--show-error",
                "--output",
                "/dev/null",
                "--write-out",
                "%{http_code}",
                "--aws-sigv4",
                "aws:amz:us-east-1:s3",
                "--user",
                `${access}:${key}`,
                "--request",
                "PUT",
                `${upstream.origin}/${bucket}`,
              ],
              { encoding: "utf8" },
            );
          } catch {
            return "waiting";
          }
        },
        { timeout: 10_000 },
      )
      .toBe("200");
    return {
      endpoint,
      env: {
        OWLSPACE_STORAGE_S3_ENDPOINT: endpoint,
        OWLSPACE_STORAGE_S3_BUCKET: bucket,
        OWLSPACE_STORAGE_S3_ACCESS_KEY: access,
        OWLSPACE_STORAGE_S3_SECRET_KEY: key,
      },
      close: async () => {
        await new Promise<void>((resolve) => edge.close(() => resolve()));
        docker("rm", "-f", container);
      },
    };
  } catch (error) {
    edge.close();
    docker("rm", "-f", container);
    throw error;
  }
}

export const test = base.extend<{
  s3: boolean;
  server: {
    origin: string;
    basePath: string;
    s3Origin?: string;
    sql: (_sql: string) => string;
  };
}>({
  s3: [false, { option: true }],
  server: async ({ request, s3 }, use, info) => {
    const basePath = info.project.name.startsWith("subpath") ? "/app/" : "/";
    const container = process.env.OWLSPACE_E2E_PG_CONTAINER;
    const pgAddr = process.env.OWLSPACE_E2E_PG_ADDR;
    if (!container || !pgAddr) {
      throw new Error(
        "Shared Playwright PostgreSQL container was not initialized",
      );
    }
    const dbName = `owlspace_e2e_${randomUUID().replaceAll("-", "")}`;
    psql(container, "postgres", `CREATE DATABASE ${dbName}`);
    let storage: Awaited<ReturnType<typeof objectStore>> | undefined;
    try {
      const appPort = await port();
      const bind = `127.0.0.1:${appPort}`;
      const origin = s3 ? `http://localhost:${appPort}` : `http://${bind}`;
      if (s3) storage = await objectStore(origin);
      const local = info.outputPath("payloads");
      if (!storage) mkdirSync(local, { recursive: true });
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
            OWLSPACE_WEBHOOK_ENCRYPTION_KEY: Buffer.alloc(32, 42).toString(
              "base64url",
            ),
            ...(storage?.env ?? { OWLSPACE_STORAGE_LOCAL_DIR: local }),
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
        await use({
          origin,
          basePath,
          ...(storage && { s3Origin: storage.endpoint }),
          sql: (statement) => psql(container, dbName, statement, true),
        });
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
        await storage?.close();
      } finally {
        try {
          psql(
            container,
            "postgres",
            `DROP DATABASE IF EXISTS ${dbName} WITH (FORCE)`,
          );
        } catch {
          // Best-effort per-test database cleanup before container teardown.
        }
      }
    }
  },
});
export { expect } from "@playwright/test";
