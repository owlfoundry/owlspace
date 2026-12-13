import type { Page } from "@playwright/test";
import { expect, test } from "./fixture";

const owner = {
  email: "owner@example.test",
  name: "Test owner",
  password: "test owner strong phrase",
};
const guest = {
  email: "guest@example.test",
  name: "Test guest",
  password: "test guest strong phrase",
};
const nextPassword = "test new strong phrase";

async function enterIdentity(
  page: Page,
  who: typeof owner,
  registration: boolean,
) {
  if (registration)
    await page.getByLabel("Display name", { exact: true }).fill(who.name);
  await page.getByLabel("Email", { exact: true }).fill(who.email);
  await page.getByLabel("Password", { exact: true }).fill(who.password);
}

async function login(
  page: Page,
  who: typeof owner,
  heading = "Workspace overview",
) {
  await expect(
    page.getByRole("heading", { name: "Sign in to OwlSpace" }),
  ).toBeVisible();
  await enterIdentity(page, who, false);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(
    page.getByRole("heading", { name: heading, exact: true }),
  ).toBeVisible();
}

async function signOut(page: Page, workspaceUrl: string) {
  await page.goto(`${workspaceUrl}/account`);
  await page
    .getByRole("main")
    .getByRole("button", { name: "Sign out", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Sign in to OwlSpace" }),
  ).toBeVisible();
}

test("real PG bootstrap, auth, membership, recovery, and push-only delivery", async ({
  page,
  context,
  server,
}, info) => {
  const app = server.origin + server.basePath;
  const allowedInitialStatuses = [401, 404];
  const failures: string[] = [];
  context.on("weberror", (event) => failures.push(event.error().message));
  const consoleErrors: string[] = [];
  const observe = (target: Page) =>
    target.on("console", (event) => {
      if (
        event.type() === "error" &&
        !allowedInitialStatuses.some((status) =>
          event.text().includes(`status of ${status}`),
        )
      )
        consoleErrors.push(event.text());
    });
  observe(page);
  await context.exposeBinding(
    "recordCspViolation",
    (_source, message: string) => failures.push(message),
  );
  await context.addInitScript(() => {
    document.addEventListener("securitypolicyviolation", (event) => {
      const receiver = window as unknown as {
        recordCspViolation: (_message: string) => Promise<void>;
      };
      void receiver.recordCspViolation(
        `${event.violatedDirective} blocked ${event.blockedURI}`,
      );
    });
  });

  await page.goto(`${app}login`);
  await page.getByRole("link", { name: "Start setup" }).click();
  await expect(page).toHaveURL(`${app}setup`);
  await expect(
    page.getByRole("heading", { name: "Set up OwlSpace" }),
  ).toBeVisible();
  await enterIdentity(page, owner, true);
  await page.getByRole("button", { name: "Create owner account" }).click();
  await expect(
    page.getByText("Setup complete.", { exact: false }),
  ).toBeVisible();
  await login(page, owner);
  const workspace = page.url();
  expect(workspace.slice(app.length)).toMatch(/^[0-9a-f-]{36}$/);
  await expect(page.getByLabel("Switch Organization")).toHaveCount(0);
  await expect(page.locator("base")).toHaveAttribute("href", server.basePath);
  expect(await page.locator("[style],style,script:not([src])").count()).toBe(0);
  await page.screenshot({ path: info.outputPath("workspace-overview.png") });

  if (info.project.name.endsWith("mobile")) {
    await page.getByRole("button", { name: "Open navigation menu" }).click();
    await expect(
      page.getByRole("dialog", { name: "Navigation" }),
    ).toBeVisible();
    await page
      .getByRole("dialog")
      .getByRole("link", { name: "Members & invites" })
      .click();
  } else {
    await page.keyboard.press("Control+k");
    await page
      .getByRole("combobox", { name: "Search navigation" })
      .fill("Members");
    await page.keyboard.press("Enter");
  }
  await expect(page).toHaveURL(`${workspace}/members`);
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Members & invites" }),
  ).toBeVisible();
  await expect(
    page.getByText(owner.name, { exact: true }).last(),
  ).toBeVisible();
  await page
    .getByRole("button", { name: "Create invitation", exact: true })
    .click();
  await page.getByRole("button", { name: "Create invitation link" }).click();
  const invite = await page.getByRole("dialog").locator("code").textContent();
  expect(invite).toMatch(new RegExp(`^${app}invite/[a-f0-9]{64}$`));
  await page.getByRole("button", { name: "Close dialog" }).click();
  await signOut(page, workspace);
  await page.goto(invite ?? "");
  await expect(page.getByRole("heading", { name: /^Join / })).toBeVisible();
  await enterIdentity(page, guest, true);
  await page.getByRole("button", { name: "Create account and join" }).click();
  await expect(
    page.getByRole("heading", { name: "Workspace overview" }),
  ).toBeVisible();
  await signOut(page, workspace);
  await login(page, owner, "Account & theme");
  await page.goto(`${workspace}/members`);
  await page.getByRole("button", { name: "Organization", exact: true }).click();
  const guestRow = page.getByRole("listitem").filter({ hasText: guest.name });
  await guestRow.getByRole("button", { name: "Issue password reset" }).click();
  await page.getByLabel("Your password").fill(owner.password);
  await page
    .getByRole("button", { name: "Create password reset link" })
    .click();
  const reset = await page.getByRole("dialog").locator("code").textContent();
  expect(reset).toMatch(
    new RegExp(
      `^${app}reset-password/owls_reset_[a-f0-9-]{36}\\.[A-Za-z0-9_-]{43}$`,
    ),
  );
  await page.getByRole("button", { name: "Close dialog" }).click();

  const otherTab = await context.newPage();
  observe(otherTab);
  await otherTab.goto(`${workspace}/members`);
  await expect(
    otherTab.getByRole("heading", { name: "Members & invites" }),
  ).toBeVisible();
  await signOut(page, workspace);
  await expect(
    otherTab.getByRole("heading", { name: "Sign in to OwlSpace" }),
  ).toBeVisible();
  await otherTab.close();
  await page.goBack();
  await page.reload();
  await expect(
    page.getByRole("heading", { name: "Sign in to OwlSpace" }),
  ).toBeVisible();
  expect(
    (
      await page.request.get(`${server.origin}/api/browser/auth/session`)
    ).status(),
  ).toBe(401);
  await page.goto(reset ?? "");
  await page.getByLabel("New password").fill(nextPassword);
  await page
    .getByRole("button", { name: "Reset password", exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: "Password reset complete" }),
  ).toBeVisible();
  await page.getByRole("link", { name: "Back to sign in" }).click();
  await login(page, { ...guest, password: nextPassword });

  await page.goto(`${workspace}/account`);
  const theme = page.getByLabel("Theme preference", { exact: true });
  for (const mode of ["dark", "light", "system"]) {
    await theme.selectOption(mode);
    const expected =
      mode === "system"
        ? info.project.name.endsWith("mobile")
          ? "dark"
          : "light"
        : mode;
    await expect(page.locator("html")).toHaveAttribute("data-theme", expected);
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-theme", expected);
    expect(await page.locator("[style],style,script:not([src])").count()).toBe(
      0,
    );
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    ).toBe(true);
  }
  const manifest = await page.request.get(`${app}manifest.webmanifest`);
  expect(manifest.headers()["content-type"]).toBe("application/manifest+json");
  expect(manifest.headers()["cache-control"]).toBe("no-store");
  expect(await manifest.json()).toMatchObject({
    id: server.basePath,
    start_url: server.basePath,
    scope: server.basePath,
    display: "standalone",
  });
  const sw = await page.request.get(`${app}sw.js`);
  expect(sw.headers()["service-worker-allowed"]).toBe(server.basePath);
  expect(await sw.text()).not.toMatch(/\bfetch\b|\bcaches\b|CacheStorage/);
  await expect
    .poll(() =>
      page.evaluate(
        async () =>
          (await navigator.serviceWorker.getRegistration())?.active?.scriptURL,
      ),
    )
    .toBe(`${app}sw.js`);
  expect(await page.evaluate(() => caches.keys())).toEqual([]);
  expect(failures).toEqual([]);
  expect(consoleErrors).toEqual([]);
});
