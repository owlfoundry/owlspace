import { execFileSync } from "node:child_process";
import process from "node:process";

function docker(...args: string[]) {
  return execFileSync("docker", args, { encoding: "utf8" }).trim();
}

export default async function globalSetup() {
  // Run one disposable PostgreSQL 17 container for the entire Playwright run so
  // concurrent workers do not churn Docker veth interfaces and trigger Linux
  // Chromium net::ERR_NETWORK_CHANGED aborts mid-test.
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
    "-c",
    "max_connections=200",
    "-c",
    "fsync=off",
    "-c",
    "synchronous_commit=off",
    "-c",
    "full_page_writes=off",
  );
  try {
    const deadline = Date.now() + 30_000;
    while (true) {
      try {
        const status = docker(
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
        if (status.includes("accepting connections")) break;
      } catch {
        // Container is still initializing PostgreSQL.
      }
      if (Date.now() > deadline) {
        throw new Error(
          "Timed out waiting for shared Playwright PostgreSQL 17 container",
        );
      }
      await new Promise((resolve) => setTimeout(resolve, 150));
    }
    const addr = docker("port", container, "5432/tcp")
      .split(/\r?\n/)[0]
      ?.trim();
    if (!addr) throw new Error("Could not resolve shared PostgreSQL port");
    process.env.OWLSPACE_E2E_PG_CONTAINER = container;
    process.env.OWLSPACE_E2E_PG_ADDR = addr;
  } catch (error) {
    try {
      docker("rm", "-f", container);
    } catch {
      // Best-effort cleanup if startup failed.
    }
    throw error;
  }
  return async () => {
    try {
      docker("rm", "-f", container);
    } catch {
      // Container may already have exited.
    }
  };
}
