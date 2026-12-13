import type { APIRequestContext, Page, TestInfo } from "@playwright/test";
import { fileURLToPath } from "node:url";
import { expect } from "./fixture";

export const owner = {
  email: "operator@example.test",
  display_name: "Morgan Lee",
  password: "test-operator-strong-password",
};

export async function provision(request: APIRequestContext, origin: string) {
  const setup = await request.post(`${origin}/api/browser/setup`, {
    headers: { Origin: origin },
    data: owner,
  });
  expect(setup.status()).toBe(201);
}

export async function signIn(page: Page, heading: string) {
  await expect(
    page.getByRole("heading", { name: heading, exact: true }),
  ).toBeVisible();
  await page.getByLabel("Email", { exact: true }).fill(owner.email);
  await page.getByLabel("Password", { exact: true }).fill(owner.password);
  await page.getByRole("button", { name: "Sign in", exact: true }).click();
}

export async function watchPage(
  page: Page,
  expectedHttpErrors: { path: string; status: number }[],
) {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    const url = message.location().url;
    const expected =
      url &&
      expectedHttpErrors.some(
        ({ path, status }) =>
          new URL(url).pathname === path &&
          message.text().startsWith("Failed to load resource:") &&
          message.text().includes(`status of ${status}`),
      );
    if (!expected) errors.push(`${url}: ${message.text()}`);
  });
  await page.addInitScript(() => {
    document.addEventListener("securitypolicyviolation", (event) =>
      console.error(`CSP violation: ${event.violatedDirective}`),
    );
  });
  return async () => {
    expect(errors).toEqual([]);
    await expect(
      page.locator(
        "[style], style, script:not([src]), [src^='data:'], [href^='data:']",
      ),
    ).toHaveCount(0);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth),
    ).toBeLessThanOrEqual(page.viewportSize()?.width ?? 0);
  };
}

export async function screenshots(
  page: Page,
  info: TestInfo,
  view: string,
  check: () => Promise<void>,
) {
  const directory = fileURLToPath(
    new URL(
      "../../../../target/pwa-validation/screenshots-44-2/",
      import.meta.url,
    ),
  );
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await expect(page.locator("html")).toHaveAttribute(
      "data-theme",
      colorScheme,
    );
    await check();
    await page.screenshot({
      path: `${directory}${view}-${info.project.name}-${colorScheme}.png`,
      fullPage: true,
      caret: "initial",
    });
  }
}

export async function assertSecretNotStored(page: Page, value: string) {
  expect(value.length).toBeGreaterThan(16);
  expect(
    await page.evaluate((secret) => {
      return [
        location.href,
        JSON.stringify(localStorage),
        JSON.stringify(sessionStorage),
      ].some((source) => source.includes(secret));
    }, value),
  ).toBe(false);
}
