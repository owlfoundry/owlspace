import { createHash, randomBytes } from "node:crypto";
import { createServer } from "node:http";
import { once } from "node:events";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixture";
import {
  assertSecretNotStored,
  owner,
  provision,
  screenshots,
  signIn,
  watchPage,
} from "./operations";

async function issue(page: Page, type: string, label: string) {
  await page
    .getByRole("button", { name: "Create credential", exact: true })
    .click();
  const dialog = page.getByRole("dialog", { name: "Create credential" });
  await dialog.getByLabel("Credential type").selectOption({ label: type });
  await dialog.getByLabel("Label", { exact: true }).fill(label);
  await dialog.getByRole("checkbox").first().check();
  await dialog.getByLabel("Confirm your password").fill(owner.password);
  await dialog
    .getByRole("button", { name: `Create ${type}`, exact: true })
    .click();
  const reveal = page.getByRole("dialog", { name: type, exact: true });
  await expect(reveal).toBeVisible();
  const secret = await reveal
    .getByLabel("One-time secret")
    .locator("code")
    .innerText();
  await assertSecretNotStored(page, secret);
  return { reveal, secret };
}

async function revoke(
  page: Page,
  action: string,
  label: string,
  confirmation: string,
) {
  await page
    .getByRole("button", { name: `${action} ${label}`, exact: true })
    .click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: confirmation, exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(
    page.getByRole("heading", { name: label, exact: true }),
  ).toHaveCount(0);
}

test("real OAuth approval, token exchange, denial and account credential lifecycle", async ({
  server,
  page,
  browser,
  request,
}, info) => {
  const { origin, basePath } = server;
  const check = await watchPage(page, [
    { path: "/api/browser/auth/session", status: 401 },
  ]);
  await provision(request, origin);
  const callback = createServer((_req, res) =>
    res
      .writeHead(200, {
        "Content-Type": "text/plain",
        "Cache-Control": "no-store",
      })
      .end("MCP callback"),
  );
  callback.listen(0, "127.0.0.1");
  await once(callback, "listening");
  try {
    const addr = callback.address();
    if (!addr || typeof addr === "string")
      throw new Error("Missing OAuth callback address");
    const redirect = `http://127.0.0.1:${addr.port}/callback?existing=one`;
    const registration = await request.post(`${origin}/api/oauth/register`, {
      data: {
        client_name: "Studio MCP",
        redirect_uris: [redirect],
        token_endpoint_auth_method: "none",
        grant_types: ["authorization_code", "refresh_token"],
      },
    });
    expect(registration.status()).toBe(201);
    const { client_id } = await registration.json();
    const verifier = randomBytes(32).toString("base64url");
    const resource = `${origin}/api/mcp`;
    const query = new URLSearchParams({
      client_id,
      redirect_uri: redirect,
      response_type: "code",
      code_challenge_method: "S256",
      code_challenge: createHash("sha256").update(verifier).digest("base64url"),
      resource,
      scope: "mcp",
      state: "client state + /&?",
    });
    const authorize = `${origin}${basePath}oauth/authorize?${query}`;
    const redirectResponse = await request.get(authorize, { maxRedirects: 0 });
    expect(redirectResponse.status()).toBe(303);
    const consent = new URL(redirectResponse.headers().location ?? "", origin);
    expect(consent.pathname).toBe(`${basePath}oauth/consent`);
    expect(Object.fromEntries(consent.searchParams)).toEqual(
      Object.fromEntries(query),
    );
    await page.goto(authorize);
    await expect(page).toHaveURL(consent.href);
    await signIn(page, "Sign in to review access");
    await expect(page).toHaveURL(consent.href);
    await expect(
      page.getByRole("heading", { name: "Authorize an MCP client" }),
    ).toBeVisible();
    await expect(page.getByText("Studio MCP", { exact: true })).toBeVisible();
    await expect(page.getByText(redirect, { exact: true })).toBeVisible();
    await expect(page.getByText(owner.email, { exact: true })).toBeVisible();
    await page.getByRole("checkbox").first().check();
    await screenshots(page, info, "oauth-consent", check);
    const confirmed = page.waitForResponse(
      (response) =>
        response.url() === `${origin}/api/browser/auth/confirm-password` &&
        response.status() === 204,
    );
    await page.getByLabel("Confirm your password").fill(owner.password);
    await page.getByRole("button", { name: "Approve access" }).click();
    await confirmed;
    await page.waitForURL(
      (url) => url.href.startsWith(redirect) && url.searchParams.has("code"),
    );
    const approved = new URL(page.url());
    expect(approved.searchParams.get("state")).toBe(query.get("state"));
    const token = await request.post(`${origin}/api/oauth/token`, {
      form: {
        grant_type: "authorization_code",
        client_id,
        redirect_uri: redirect,
        code: approved.searchParams.get("code") ?? "",
        code_verifier: verifier,
        resource,
      },
    });
    expect(token.status()).toBe(200);
    expect((await token.json()).access_token).toBeTruthy();

    await page.goto(`${origin}${basePath}`);
    await expect(
      page.getByRole("heading", { name: "Workspace overview" }),
    ).toBeVisible();
    await page.keyboard.press("Control+k");
    await page
      .getByRole("dialog")
      .getByText("Credentials", { exact: true })
      .click();
    await expect(
      page.getByRole("heading", { name: "Credentials", exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole("heading", { name: "Studio MCP" }),
    ).toBeVisible();
    const key = await issue(page, "MCP API key", "Studio API key");
    await key.reveal.getByRole("button", { name: "Done" }).click();
    await expect(page.getByText(key.secret, { exact: true })).toHaveCount(0);
    const pat = await issue(page, "Scoped PAT", "Release automation");
    await page.reload();
    await expect(page.getByText(pat.secret, { exact: true })).toHaveCount(0);
    await expect(
      page.getByRole("heading", { name: "Release automation" }),
    ).toBeVisible();
    const setup = await issue(page, "One-time setup code", "Terminal profile");
    const command = setup.reveal.getByLabel("Terminal command");
    await expect(command).toContainText(
      "owlspace auth exchange --profile default",
    );
    await expect(command).not.toContainText(setup.secret);
    const setupId = await setup.reveal
      .getByText("Setup ID")
      .locator("code")
      .innerText();
    await setup.reveal.getByRole("button", { name: "Done" }).click();
    const pending = page
      .getByRole("listitem")
      .filter({ has: page.getByRole("heading", { name: "Terminal profile" }) });
    await expect(pending).toContainText(setupId);
    await expect(pending).toContainText("Pending setup code");
    await expect(
      pending.getByText("Code expires", { exact: true }),
    ).toBeVisible();
    const exchange = await request.post(`${origin}/api/machine/pat-exchange`, {
      data: { code: setup.secret },
    });
    expect(exchange.status()).toBe(200);
    expect((await exchange.json()).pat.setup_id).toBe(setupId);
    await page.reload();
    await expect(pending).toContainText("Personal access token");
    await expect(pending).toContainText(setupId);
    const cancel = await issue(page, "One-time setup code", "Spare setup");
    await cancel.reveal.getByRole("button", { name: "Close dialog" }).click();
    await expect(page.getByText(cancel.secret, { exact: true })).toHaveCount(0);
    await screenshots(page, info, "account-credentials", check);
    await revoke(page, "Revoke", "Studio MCP", "Revoke");
    await revoke(page, "Revoke", "Release automation", "Revoke");
    await revoke(page, "Cancel", "Spare setup", "Cancel code");
    const unavailable = await request.post(
      `${origin}/api/machine/pat-exchange`,
      { data: { code: cancel.secret } },
    );
    expect(unavailable.status()).toBe(401);
    await check();

    // Start a new session with no password confirmation. Denial must still redirect.
    const context = await browser.newContext({
      viewport: page.viewportSize(),
      isMobile: info.project.name.endsWith("mobile"),
      hasTouch: info.project.name.endsWith("mobile"),
      colorScheme: info.project.use.colorScheme,
    });
    try {
      const denial = await context.newPage();
      const checkDenial = await watchPage(denial, [
        { path: "/api/browser/auth/session", status: 401 },
      ]);
      const confirmations: string[] = [];
      denial.on("request", (req) => {
        if (req.url().endsWith("/confirm-password"))
          confirmations.push(req.url());
      });
      await denial.goto(authorize);
      await signIn(denial, "Sign in to review access");
      await denial.getByRole("button", { name: "Deny access" }).click();
      await denial.waitForURL(
        (url) => url.href.startsWith(redirect) && url.searchParams.has("error"),
      );
      const denied = new URL(denial.url());
      expect(denied.searchParams.get("state")).toBe(query.get("state"));
      expect(denied.searchParams.get("error")).toBe("access_denied");
      expect(confirmations).toEqual([]);
      await denial.goto(`${origin}${basePath}oauth/consent?state=invalid`);
      await expect(denial.getByRole("alert")).toContainText(
        "Start a new connection from your MCP client",
      );
      await checkDenial();
    } finally {
      await context.close();
    }
  } finally {
    await new Promise<void>((resolve, reject) =>
      callback.close((error) => (error ? reject(error) : resolve())),
    );
  }
});

test("keeps the one-time credential dialog open through verification and issuance", async ({
  server,
  page,
  request,
}) => {
  const { origin, basePath } = server;
  const check = await watchPage(page, [
    { path: "/api/browser/auth/session", status: 401 },
    { path: "/api/browser/setup", status: 404 },
  ]);
  await provision(request, origin);
  await page.goto(`${origin}${basePath}`);
  await signIn(page, "Sign in to OwlSpace");
  await expect(
    page.getByRole("heading", { name: "Workspace overview" }),
  ).toBeVisible();
  await page.goto(`${page.url()}/credentials`);
  await page
    .getByRole("button", { name: "Create credential", exact: true })
    .click();
  const dialog = page.getByRole("dialog", { name: "Create credential" });
  const close = dialog.getByRole("button", { name: "Close dialog" });
  await expect(close).toBeEnabled();
  await dialog.getByLabel("Label", { exact: true }).fill("Keep this key");
  await dialog.getByRole("checkbox").first().check();
  await dialog.getByLabel("Confirm your password").fill(owner.password);

  const confirmation = Promise.withResolvers<void>();
  const issuance = Promise.withResolvers<void>();
  const confirmUrl = `${origin}/api/browser/auth/confirm-password`;
  const issueUrl = `${origin}/api/browser/pats`;
  await page.route(
    confirmUrl,
    async (route) => {
      await confirmation.promise;
      await route.continue();
    },
    { times: 1 },
  );
  await page.route(
    issueUrl,
    async (route) => {
      await issuance.promise;
      await route.continue();
    },
    { times: 1 },
  );

  async function cannotDismiss() {
    await expect(close).toBeDisabled();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeVisible();
    // Exercise the actual pointer targets; there must be no dismissal even if clicked.
    await close.click({ force: true });
    await expect(dialog).toBeVisible();
    await page.mouse.click(2, 2);
    await expect(dialog).toBeVisible();
  }

  try {
    const confirming = page.waitForRequest(confirmUrl);
    await dialog
      .getByRole("button", { name: "Create MCP API key", exact: true })
      .click();
    await confirming;
    await cannotDismiss();
    const issuing = page.waitForRequest(issueUrl);
    confirmation.resolve();
    await issuing;
    await cannotDismiss();

    const issued = page.waitForResponse(issueUrl);
    issuance.resolve();
    const result = await issued;
    expect(result.status()).toBe(201);
    const { token } = await result.json();
    const reveal = page.getByRole("dialog", {
      name: "MCP API key",
      exact: true,
    });
    await expect(
      reveal.getByLabel("One-time secret").locator("code"),
    ).toHaveText(token);
    await expect(dialog).toHaveCount(0);
    await assertSecretNotStored(page, token);
    await reveal.getByRole("button", { name: "Done" }).click();
    await expect(page.getByText(token, { exact: true })).toHaveCount(0);
    await expect(
      page.getByRole("heading", { name: "Keep this key", exact: true }),
    ).toHaveCount(1);
    await check();
  } finally {
    confirmation.resolve();
    issuance.resolve();
  }
});
