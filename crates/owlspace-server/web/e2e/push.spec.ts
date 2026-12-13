import { expect, test } from "./fixture";

test("focused public pages do not suppress generic tagged reminders", async ({
  page,
  context,
  server,
}, info) => {
  const scope = server.origin + server.basePath;
  await context.grantPermissions(["notifications"], { origin: server.origin });
  await page.goto(`${scope}login`);
  await expect(
    page.getByRole("heading", { name: "Sign in to OwlSpace" }),
  ).toBeVisible();
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  const devtools = await context.newCDPSession(page);
  let registrationId: string | undefined;
  devtools.on(
    "ServiceWorker.workerRegistrationUpdated",
    ({ registrations }) => {
      registrationId =
        registrations.find(
          (entry) => !entry.isDeleted && entry.scopeURL === scope,
        )?.registrationId ?? registrationId;
    },
  );
  await devtools.send("ServiceWorker.enable");
  await expect.poll(() => registrationId).toBeDefined();
  const send = async (data: string) => {
    if (!registrationId)
      throw new Error("Service worker registration not found");
    await devtools.send("ServiceWorker.deliverPushMessage", {
      origin: server.origin,
      registrationId,
      data,
    });
  };
  const visible = () =>
    page.evaluate(async () => {
      const registration = await navigator.serviceWorker.ready;
      return (await registration.getNotifications()).map((notification) => ({
        tag: notification.tag,
        title: notification.title,
        body: notification.body,
        timestamp: (notification as Notification & { timestamp: number })
          .timestamp,
      }));
    });
  const first = "a".repeat(64);
  const second = "b".repeat(64);
  const fallback = "owlspace-inbox-reminder";
  const reminder = {
    title: "OwlSpace",
    body: "You have a new update. Open your inbox to see it.",
  };
  const expectTags = async (...tags: string[]) => {
    await expect
      .poll(async () => (await visible()).map(({ tag }) => tag).sort())
      .toEqual(tags.sort());
    for (const notification of await visible())
      expect(notification).toMatchObject(reminder);
  };
  const timestamp = async (tag: string) =>
    (await visible()).find((notification) => notification.tag === tag)
      ?.timestamp ?? 0;

  await page.bringToFront();
  await expect.poll(() => page.evaluate(() => document.hasFocus())).toBe(true);
  await page.screenshot({ path: info.outputPath("focused-login.png") });
  const firstPayload = JSON.stringify({
    tag: first,
    title: "Private title",
    body: "Private details",
    target: "https://untrusted.example/",
    badge: 42,
  });
  await send(firstPayload);
  await expectTags(first);
  const before = await timestamp(first);
  await send(firstPayload);
  await expect.poll(() => timestamp(first)).toBeGreaterThan(before);
  await expectTags(first);

  if (server.basePath !== "/") {
    const outside = await context.newPage();
    // Model a public page mounted at / by the host, outside the embedded app.
    await outside.route(`${server.origin}/`, (route) =>
      route.fulfill({ contentType: "text/html", body: "<h1>Public home</h1>" }),
    );
    await outside.goto(server.origin);
    await outside.bringToFront();
    await expect
      .poll(() => outside.evaluate(() => document.hasFocus()))
      .toBe(true);
    await send(JSON.stringify({ tag: second }));
    await expectTags(first, second);
    await outside.close();
  } else {
    await send(JSON.stringify({ tag: second }));
    await expectTags(first, second);
  }

  await send("{}");
  await expectTags(first, second, fallback);
  for (const invalid of [
    JSON.stringify({ tag: first.toUpperCase() }),
    "{broken JSON",
  ]) {
    const previous = await timestamp(fallback);
    await send(invalid);
    await expect.poll(() => timestamp(fallback)).toBeGreaterThan(previous);
    await expectTags(first, second, fallback);
  }
});
