import type {
  APIRequestContext,
  APIResponse,
  Page,
  TestInfo,
} from "@playwright/test";
import { randomUUID } from "node:crypto";
import { fileURLToPath } from "node:url";
import type { components } from "../src/generated/browser-api";
import { expect, test } from "./fixture";
import { owner, provision, watchPage } from "./operations";

type Schema<K extends keyof components["schemas"]> = components["schemas"][K];
const colleague = {
  display_name: "Drew Rivera",
  email: "colleague@example.test",
  password: "test-colleague-strong-password",
};
const viewer = {
  display_name: "Reese Park",
  email: "viewer@example.test",
  password: "test-viewer-strong-password",
};
async function json<T>(response: APIResponse, status = 200): Promise<T> {
  expect(
    response.status(),
    response.ok() ? response.url() : await response.text(),
  ).toBe(status);
  return response.json() as Promise<T>;
}
async function session(request: APIRequestContext, origin: string) {
  return json<Schema<"SessionContext">>(
    await request.get(`${origin}/api/browser/auth/session`),
  );
}
async function authenticate(request: APIRequestContext, origin: string) {
  const response = await request.post(`${origin}/api/browser/auth/login`, {
    headers: { Origin: origin },
    data: { email: owner.email, password: owner.password },
  });
  expect(response.ok()).toBe(true);
  return session(request, origin);
}
function ownerScope(current: Schema<"SessionContext">, origin: string) {
  const org = current.organizations[0];
  const workspace = org?.workspaces.find((workspace) => workspace.is_default);
  if (!org || !workspace) throw new Error("Expected a default Workspace");
  const root = `${origin}/api/browser/organizations/${org.organization_id}/workspaces/${workspace.workspace_id}`;
  return {
    root,
    workspace: workspace.workspace_id,
    headers: { Origin: origin, "x-owlspace-csrf": current.csrf_token },
  };
}
async function invite(
  request: APIRequestContext,
  auth: ReturnType<typeof ownerScope>,
  target: APIRequestContext,
  person: typeof colleague,
  role: "member" | "viewer",
) {
  const issued = await json<Schema<"CreatedInvite">>(
    await request.post(`${auth.root}/invites`, {
      headers: auth.headers,
      data: {
        role,
        max_uses: 1,
        expires_at: new Date(Date.now() + 3600_000).toISOString(),
      },
    }),
    201,
  );
  expect(
    (
      await target.post(
        `${auth.headers.Origin}/api/browser/auth/invite-registration`,
        {
          headers: { Origin: auth.headers.Origin },
          data: { token: issued.token, registration: person },
        },
      )
    ).status(),
  ).toBe(200);
  const context = await session(target, auth.headers.Origin);
  return {
    account: context.account_id,
    headers: {
      Origin: auth.headers.Origin,
      "x-owlspace-csrf": context.csrf_token,
    },
  };
}
async function cardByNumber(
  request: APIRequestContext,
  root: string,
  id: string | number,
) {
  return json<Schema<"CardSnapshot">>(await request.get(`${root}/cards/${id}`));
}
async function addCard(
  request: APIRequestContext,
  auth: ReturnType<typeof ownerScope>,
  boardId: string,
  title: string,
  position: number,
  priority: Schema<"Priority"> = "none",
) {
  const board = await json<Schema<"Board">>(
    await request.get(`${auth.root}/boards/${boardId}`),
  );
  const columns = await json<Schema<"Column">[]>(
    await request.get(`${auth.root}/boards/${boardId}/columns`),
  );
  const backlog = columns.find(({ category }) => category === "backlog");
  if (!backlog) throw new Error("Missing Backlog column");
  return json<Schema<"Card">>(
    await request.post(`${auth.root}/boards/${boardId}/cards`, {
      headers: auth.headers,
      data: {
        title,
        priority,
        column_id: backlog.id,
        position,
        expected_board_revision: board.revision,
        expected_column_revision: backlog.revision,
      },
    }),
    201,
  );
}
async function capture(
  page: Page,
  info: TestInfo,
  surface: string,
  check: () => Promise<void>,
  themes: readonly ("light" | "dark")[] = ["light", "dark"],
) {
  const folder = fileURLToPath(
    new URL(
      "../../../../target/pwa-validation/screenshots-44-3/",
      import.meta.url,
    ),
  );
  for (const colorScheme of themes) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await expect(page.locator("html")).toHaveAttribute(
      "data-theme",
      colorScheme,
    );
    await check();
    await page.screenshot({
      path: `${folder}${surface}-${info.project.name}-${colorScheme}.png`,
      caret: "initial",
    });
  }
}

test("Board workflow, colleague authority, fenced drafts, and live navigation", async ({
  page,
  browser,
  server,
  request,
}, info) => {
  page.setDefaultTimeout(12_000);
  const { origin, basePath } = server;
  await provision(request, origin);
  const auth = ownerScope(await authenticate(page.request, origin), origin);
  const second = await browser.newContext();
  const third = await browser.newContext();
  try {
    const writer = await invite(
      page.request,
      auth,
      second.request,
      colleague,
      "member",
    );
    await invite(page.request, auth, third.request, viewer, "viewer");
    const base = `${origin}${basePath}${auth.workspace}`;
    const expectedHttpErrors: { path: string; status: number }[] = [];
    const clean = await watchPage(page, expectedHttpErrors);
    let connects = 0;
    page.on("websocket", (socket) => {
      if (new URL(socket.url()).pathname === "/api/browser/ws") connects++;
    });
    await page.addInitScript(() => {
      const sockets = new Set<WebSocket>();
      window.WebSocket = class extends WebSocket {
        constructor(url: string | URL, protocols?: string | string[]) {
          super(url, protocols);
          if (new URL(url).pathname !== "/api/browser/ws") return;
          sockets.add(this);
          this.addEventListener("close", () => sockets.delete(this));
        }
      };
      window.addEventListener("owlspace-test-disconnect", () => {
        sockets.forEach((socket) => socket.close(4000, "test reconnect"));
      });
    });
    await page.goto(`${base}/boards`);
    await page.getByRole("button", { name: "New Board" }).click();
    await page.getByLabel("Board name").fill("Release Studio");
    await page
      .getByRole("button", { name: "Create Board", exact: true })
      .click();
    await expect(
      page.getByRole("heading", { name: "Release Studio", exact: true }),
    ).toBeVisible();
    const boardUrl = page.url();
    const boardId = new URL(boardUrl).pathname.split("/").at(-1)!;
    await page.getByRole("button", { name: "New column" }).click();
    await page.getByLabel("Column name").fill("Triage");
    await page
      .getByRole("combobox", { name: "Category", exact: true })
      .selectOption("backlog");
    await page.getByRole("button", { name: "Create column" }).click();
    await expect(
      page.getByRole("heading", { name: "Triage", exact: true }),
    ).toBeAttached();
    await page.getByRole("button", { name: "New Card", exact: true }).click();
    await page.getByLabel("Card title").fill("Prepare release notes");
    await page
      .getByRole("combobox", { name: "Priority", exact: true })
      .selectOption("high");
    await page
      .getByRole("button", { name: "Create Card", exact: true })
      .click();
    await expect(
      page.locator(".board-card").filter({ hasText: "Prepare release notes" }),
    ).toBeVisible();
    const card = await cardByNumber(page.request, auth.root, 1);
    expectedHttpErrors.push({
      path: new URL(`${auth.root}/cards/${card.id}`).pathname,
      status: 409,
    });
    const backlog = page.getByRole("region", { name: "Backlog column" });
    const ready = page.getByRole("region", { name: "Ready column" });
    const cardFace = page
      .locator(".board-card")
      .filter({ hasText: card.title });
    await expect(backlog.locator(".board-card")).toContainText(card.title);
    await cardFace.dragTo(ready, { targetPosition: { x: 20, y: 60 } });
    await expect(ready.locator(".board-card")).toContainText(card.title);
    const move = ready.getByRole("combobox", { name: "Move #1" });
    if (info.project.name.endsWith("desktop")) {
      await move.focus();
      await page.keyboard.press("ArrowDown");
    } else await move.selectOption({ label: "Backlog" });
    await expect(backlog.locator(".board-card")).toContainText(card.title);
    await backlog
      .getByRole("combobox", { name: "Move #1" })
      .selectOption({ label: "Ready" });
    await expect(ready.locator(".board-card")).toContainText(card.title);
    await page.getByLabel("Search cards").fill("Prepare");
    await cardFace.getByRole("link").click();
    const inspector = page.getByRole("complementary", { name: "Card details" });
    await expect(
      inspector.getByRole("heading", { name: card.title }),
    ).toBeVisible();
    await inspector.getByRole("button", { name: "Back to Board" }).click();
    await expect(page.getByLabel("Search cards")).toHaveValue("Prepare");
    await expect(cardFace.getByRole("link")).toBeFocused();
    await page.goto(`${base}/cards/by-number/1`);
    await expect(
      inspector.getByRole("heading", { name: card.title }),
    ).toBeVisible();
    await page.reload();
    await expect(
      inspector.getByRole("heading", { name: card.title }),
    ).toBeVisible();
    await inspector
      .getByRole("button", { name: "Unfollow Card", exact: true })
      .click();
    await expect(
      inspector.getByRole("button", { name: "Follow Card", exact: true }),
    ).toBeVisible();
    await inspector
      .getByRole("button", { name: "Follow Card", exact: true })
      .click();
    await expect(
      inspector.getByRole("button", { name: "Unfollow Card", exact: true }),
    ).toBeVisible();
    await inspector.getByRole("button", { name: "Edit title" }).click();
    const draft = "Prepare rollout notes (draft)";
    await inspector.getByLabel("Edit title").fill(draft);
    const latest = await cardByNumber(second.request, auth.root, 1);
    expect(
      (
        await second.request.patch(`${auth.root}/cards/${card.id}`, {
          headers: writer.headers,
          data: {
            action: "update",
            expected_revision: latest.revision,
            title: "Updated by Drew",
          },
        })
      ).status(),
    ).toBe(200);
    await inspector.getByRole("button", { name: "Save title" }).click();
    await expect(
      inspector.getByText("Title changed on the server"),
    ).toBeVisible();
    await expect(inspector.getByLabel("Edit title")).toHaveValue(draft);
    await inspector.getByRole("button", { name: "Reload / Compare" }).click();
    await expect(
      inspector.getByText("Updated by Drew", { exact: true }),
    ).toBeVisible();
    await inspector
      .getByRole("button", { name: /Retry against revision/ })
      .click();
    await expect(
      inspector.getByRole("heading", { name: draft, exact: true }),
    ).toBeVisible();
    const colleaguePage = await second.newPage();
    await colleaguePage.goto(`${base}/cards/${card.id}`);
    await colleaguePage
      .getByText("Manage human assignees", { exact: true })
      .click();
    await colleaguePage
      .getByRole("checkbox", { name: colleague.display_name })
      .click();
    await expect(
      colleaguePage
        .locator(".inspector-property")
        .filter({ hasText: "Assignees" }),
    ).toContainText(colleague.display_name);
    await inspector.getByRole("button", { name: "Open Blocking Gate" }).click();
    await inspector
      .getByLabel("Decision question")
      .fill("Approve the staged release before publishing?");
    await inspector
      .getByRole("button", { name: "Open gate", exact: true })
      .click();
    const gate = inspector.getByRole("region", { name: "Open Blocking Gate" });
    await expect(gate).toContainText(colleague.display_name);
    await capture(page, info, "inspector", clean);
    const secondCard = await addCard(
      second.request,
      { ...auth, headers: writer.headers },
      boardId,
      "Smoke-test staged docs",
      80,
    );
    await inspector.getByRole("button", { name: "Back to Board" }).click();
    await expect(
      page.getByText(secondCard.title, { exact: true }),
    ).toBeAttached();
    const spareAction = page.getByRole("combobox", {
      name: `Move #${secondCard.card_number}`,
    });
    await spareAction.selectOption({ label: "Ready" });
    await expect(
      ready.getByText(secondCard.title, { exact: true }),
    ).toBeAttached();
    await expect(
      spareAction.getByRole("option", { name: "Blocked" }),
    ).toHaveCount(0);
    await page.locator(".gate-cue").scrollIntoViewIfNeeded();
    await capture(page, info, "board", clean);
    await expect(
      colleaguePage.getByRole("region", { name: "Open Blocking Gate" }),
    ).toBeVisible();
    await colleaguePage
      .getByRole("combobox", { name: "Resolve into", exact: true })
      .selectOption("backlog");
    await colleaguePage.getByRole("button", { name: "Resolve gate" }).click();
    await expect(
      colleaguePage.getByRole("region", { name: "Open Blocking Gate" }),
    ).toHaveCount(0);
    await expect(page.locator(".gate-cue")).toHaveCount(0);
    await colleaguePage.goto(boardUrl);
    await colleaguePage.getByText("Filters", { exact: true }).click();
    await colleaguePage
      .getByRole("combobox", { name: "Filter by assignee", exact: true })
      .selectOption({ label: colleague.display_name });
    await expect(
      colleaguePage.getByText(draft, { exact: true }),
    ).toBeAttached();
    await expect(
      colleaguePage.getByText(secondCard.title, { exact: true }),
    ).toHaveCount(0);
    const viewerPage = await third.newPage();
    await viewerPage.goto(`${base}/cards/${card.id}`);
    await expect(
      viewerPage.getByRole("heading", { name: draft, exact: true }),
    ).toBeVisible();
    await expect(
      viewerPage.getByRole("button", { name: "Edit title" }),
    ).toHaveCount(0);
    await expect(
      viewerPage.getByLabel("Execution Agent", { exact: true }),
    ).toHaveCount(0);
    await page.getByText("Filters", { exact: true }).click();
    await page
      .getByRole("combobox", { name: "Filter by priority", exact: true })
      .selectOption("urgent");
    await expect(
      page.getByRole("heading", { name: "No cards match current filter" }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Clear filters" }).click();
    await expect(page.getByText(draft, { exact: true })).toBeAttached();
    await page.getByRole("button", { name: "Manage views" }).click();
    const manager = page.getByRole("dialog", { name: "Manage Saved Views" });
    await manager.getByLabel("New view name").fill("My release view");
    await manager.getByRole("button", { name: "Create saved view" }).click();
    await expect(
      manager.getByRole("heading", { name: /My release view Personal/ }),
    ).toBeVisible();
    await manager.getByRole("button", { name: "Set personal default" }).click();
    await expect(
      manager.getByRole("button", { name: "Clear personal default" }),
    ).toBeVisible();
    await manager.getByLabel("New view name").fill("Team release view");
    await manager
      .getByRole("combobox", { name: "Visibility", exact: true })
      .selectOption("shared");
    await manager.getByRole("button", { name: "Create saved view" }).click();
    await expect(
      manager.getByRole("heading", { name: /Team release view Shared/ }),
    ).toBeVisible();
    await manager.getByRole("button", { name: "Set shared default" }).click();
    await expect
      .poll(async () =>
        (
          await json<Schema<"SavedView">[]>(
            await page.request.get(`${auth.root}/saved-views`),
          )
        ).some(
          (view) =>
            view.name === "Team release view" && view.owner_account_id === null,
        ),
      )
      .toBe(true);
    await manager.getByRole("button", { name: "Close dialog" }).click();
    const previous = connects;
    expect(previous).toBeGreaterThan(0);
    await page.evaluate(() =>
      window.dispatchEvent(new Event("owlspace-test-disconnect")),
    );
    await expect(
      page.getByText("Reconnecting · Showing last loaded data"),
    ).toBeVisible();
    await addCard(
      second.request,
      { ...auth, headers: writer.headers },
      boardId,
      "Visible after reconnect",
      81,
    );
    await expect.poll(() => connects).toBeGreaterThan(previous);
    await expect(
      page.getByText("Visible after reconnect", { exact: true }),
    ).toBeAttached();
    const focusSession = page.waitForRequest(
      (req) =>
        new URL(req.url()).pathname === "/api/browser/auth/session" &&
        req.method() === "GET",
    );
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await focusSession;
    await page.keyboard.press("Control+k");
    await page
      .getByRole("combobox", { name: "Search navigation" })
      .fill("Visible after reconnect");
    await expect(
      page.getByRole("option", { name: /Visible after reconnect/ }),
    ).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(
      inspector.getByRole("heading", {
        name: "Visible after reconnect",
        exact: true,
      }),
    ).toBeVisible();
    await clean();
  } finally {
    await second.close();
    await third.close();
  }
});

test("Inbox refreshes live and changes only rendered notices", async ({
  page,
  browser,
  request,
  server,
}, info) => {
  page.setDefaultTimeout(12_000);
  const { origin, basePath } = server;
  await provision(request, origin);
  const current = await authenticate(page.request, origin);
  const auth = ownerScope(current, origin);
  const second = await browser.newContext();
  try {
    const writer = await invite(
      page.request,
      auth,
      second.request,
      colleague,
      "member",
    );
    const board = await json<Schema<"ResourceRevision">>(
      await page.request.post(`${auth.root}/boards`, {
        headers: auth.headers,
        data: { name: "Inbox triage" },
      }),
      201,
    );
    const card = await addCard(
      page.request,
      auth,
      board.id,
      "Prepare go-live checklist",
      0,
    );
    const clean = await watchPage(page, []);
    await page.goto(`${origin}${basePath}inbox`);
    await expect(
      page.getByRole("heading", { name: "Inbox", exact: true }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Mentions", exact: true }).click();
    await expect(
      page.getByRole("heading", { name: "You’re all caught up" }),
    ).toBeVisible();
    // The second authenticated human generates real persisted native notices.
    async function mention(index: number) {
      const latest = await cardByNumber(second.request, auth.root, card.id);
      const response = await second.request.post(
        `${auth.root}/cards/${card.id}/comments`,
        {
          headers: { ...writer.headers, "Idempotency-Key": randomUUID() },
          data: {
            expected_revision: latest.revision,
            body: `Request for review ${index}`,
            mentioned_account_ids: [current.account_id],
          },
        },
      );
      expect(response.status(), await response.text()).toBe(201);
    }
    await mention(1);
    const group = page.locator(".inbox-group");
    await expect(group).toHaveCount(1);
    for (let i = 2; i <= 7; i++) await mention(i);
    await expect(group.locator(".notice-list li")).toHaveCount(5);
    const noticesUrl = `${auth.root}/inbox/notices?anchor_kind=card&anchor_id=${card.id}&category=mention`;
    const before = await json<Schema<"InboxNoticesResponse">>(
      await page.request.get(noticesUrl),
    );
    expect(before.notices).toHaveLength(7);
    await capture(page, info, "inbox", clean);
    await group.getByRole("link").first().click();
    await expect(page).toHaveURL(new RegExp(`/cards/${card.id}$`));
    await expect
      .poll(
        async () =>
          (
            await json<Schema<"InboxNoticesResponse">>(
              await page.request.get(noticesUrl),
            )
          ).notices.filter((notice) => !!notice.read_at).length,
      )
      .toBe(1);
    await page.goto(`${origin}${basePath}inbox`);
    await page.getByRole("button", { name: "Mentions", exact: true }).click();
    await group.getByRole("button", { name: /Expand/ }).click();
    await expect(group.locator(".notice-list li")).toHaveCount(7);
    await group.getByRole("button", { name: /Collapse/ }).click();
    await group.getByRole("button", { name: "Mark shown read" }).click();
    await expect
      .poll(
        async () =>
          (
            await json<Schema<"InboxNoticesResponse">>(
              await page.request.get(noticesUrl),
            )
          ).notices.filter((notice) => !!notice.read_at).length,
      )
      .toBe(5);
    await group.getByRole("button", { name: "Done with shown" }).click();
    await expect(group.locator(".notice-list li")).toHaveCount(2);
    await page.getByRole("button", { name: "Done", exact: true }).click();
    await expect(group.locator(".notice-list li")).toHaveCount(5);
    await group.getByRole("button", { name: "Reopen shown" }).click();
    await expect(group).toHaveCount(0);
    for (const name of ["Needs action", "System", "Updates"])
      await page.getByRole("button", { name, exact: true }).click();
    expect(await page.evaluate(() => caches.keys())).toEqual([]);
    await clean();
  } finally {
    await second.close();
  }
});

async function createBoard(
  request: APIRequestContext,
  auth: ReturnType<typeof ownerScope>,
  name: string,
) {
  return json<Schema<"ResourceRevision">>(
    await request.post(`${auth.root}/boards`, {
      headers: auth.headers,
      data: { name },
    }),
    201,
  );
}

test("Board and Column settings retain fenced drafts through concurrent edits", async ({
  page,
  browser,
  request,
  server,
}) => {
  const { origin, basePath } = server;
  await provision(request, origin);
  const auth = ownerScope(await authenticate(page.request, origin), origin);
  const board = await createBoard(page.request, auth, "Launch operations");
  const boardApi = `${auth.root}/boards/${board.id}`;
  const [column] = await json<Schema<"Column">[]>(
    await page.request.get(`${boardApi}/columns`),
  );
  if (!column) throw new Error("Missing initial Column");
  const columnApi = `${boardApi}/columns/${column.id}`;
  const peer = await browser.newContext();
  try {
    const writer = await invite(
      page.request,
      auth,
      peer.request,
      colleague,
      "member",
    );
    const clean = await watchPage(page, [
      { path: new URL(columnApi).pathname, status: 409 },
    ]);
    await page.goto(`${origin}${basePath}${auth.workspace}/boards/${board.id}`);
    await page
      .getByRole("button", { name: "Board settings", exact: true })
      .click();
    const settings = page.getByRole("dialog", { name: "Board settings" });
    const name = settings.getByLabel("Board name");
    await name.fill("Launch desk draft");
    const starting = await json<Schema<"Board">>(
      await peer.request.get(boardApi),
    );
    expect(
      (
        await peer.request.patch(boardApi, {
          headers: writer.headers,
          data: {
            name: "Colleague board name",
            assigned_agent_attention: "all",
            expected_revision: starting.revision,
          },
        })
      ).status(),
    ).toBe(200);
    const boardConflict = settings.locator(".product-conflict");
    await expect(boardConflict).toContainText("Colleague board name");
    await expect(name).toHaveValue("Launch desk draft");
    await expect(
      settings.getByRole("button", { name: "Save Board settings" }),
    ).toBeDisabled();
    await boardConflict
      .getByRole("button", { name: "Reload / Compare" })
      .click();
    await expect(name).toHaveValue("Launch desk draft");
    await boardConflict.getByRole("button", { name: "Retry changes" }).click();
    await expect(boardConflict).toHaveCount(0);
    await expect
      .poll(async () => {
        const saved = await json<Schema<"Board">>(
          await page.request.get(boardApi),
        );
        return [saved.name, saved.assigned_agent_attention];
      })
      .toEqual(["Launch desk draft", "all"]);

    await settings.getByText("Columns", { exact: true }).click();
    const columnSettings = settings
      .locator(".column-settings")
      .filter({ hasText: "Backlog" });
    const columnName = columnSettings.getByLabel("Name", { exact: true });
    await columnName.fill("Intake draft");
    await page.route(
      columnApi,
      async (route) => {
        if (route.request().method() !== "PATCH") {
          await route.continue();
          return;
        }
        const latest = await json<Schema<"Board">>(
          await peer.request.get(boardApi),
        );
        const columns = await json<Schema<"Column">[]>(
          await peer.request.get(`${boardApi}/columns`),
        );
        const current = columns.find(({ id }) => id === column.id)!;
        expect(
          (
            await peer.request.patch(columnApi, {
              headers: writer.headers,
              data: {
                expected_board_revision: latest.revision,
                expected_column_revision: current.revision,
                name: "Colleague column name",
                position: current.position,
                make_default: current.is_default_for_category,
              },
            })
          ).status(),
        ).toBe(200);
        await route.continue();
      },
      { times: 1 },
    );
    const conflictResponse = page.waitForResponse(
      (response) => response.url() === columnApi && response.status() === 409,
    );
    await columnSettings.getByRole("button", { name: "Save column" }).click();
    await conflictResponse;
    const columnConflict = columnSettings.locator(".product-conflict");
    await expect(columnConflict).toContainText("Colleague column name");
    await expect(columnName).toHaveValue("Intake draft");
    await columnConflict.getByRole("button", { name: "Discard edits" }).click();
    await expect(columnName).toHaveValue("Colleague column name");
    await expect(columnConflict).toHaveCount(0);
    await clean();
  } finally {
    await peer.close();
  }
});

async function createView(
  request: APIRequestContext,
  auth: ReturnType<typeof ownerScope>,
  data: Schema<"CreateSavedView">,
) {
  return json<Schema<"SavedView">>(
    await request.post(`${auth.root}/saved-views`, {
      headers: auth.headers,
      data,
    }),
    201,
  );
}

async function setViewDefault(
  request: APIRequestContext,
  auth: ReturnType<typeof ownerScope>,
  kind: "personal" | "workspace",
  id: string,
  board?: string,
) {
  const response = await request.put(
    `${auth.root}/saved-view-defaults/${kind}${board ? `?board_id=${board}` : ""}`,
    { headers: auth.headers, data: { view_id: id, expected_view_id: null } },
  );
  expect(response.ok(), await response.text()).toBe(true);
}

test("Saved View defaults refresh active Cards, overlay CSV filters, and resolve Workspace anchors", async ({
  page,
  request,
  server,
}, info) => {
  const { origin, basePath } = server;
  await provision(request, origin);
  const auth = ownerScope(await authenticate(page.request, origin), origin);
  const board = await createBoard(page.request, auth, "Release planning");
  const second = await createBoard(page.request, auth, "Support operations");
  const firstCard = await addCard(
    page.request,
    auth,
    board.id,
    "Publish deployment checklist",
    0,
    "high",
  );
  await addCard(page.request, auth, board.id, "Tidy release notes", 1, "low");
  await addCard(
    page.request,
    auth,
    second.id,
    "Review customer escalations",
    0,
    "high",
  );
  await addCard(
    page.request,
    auth,
    second.id,
    "Refresh runbook index",
    1,
    "low",
  );
  const requestContext = page.request;
  const boardDefault = await createView(requestContext, auth, {
    name: "Board priorities",
    board_id: board.id,
    visibility: "personal",
    definition: {
      display: {},
      filters: { categories: ["backlog", "ready"], priorities: ["high"] },
    },
  });
  await setViewDefault(
    requestContext,
    auth,
    "personal",
    boardDefault.id,
    board.id,
  );
  const shared = await createView(requestContext, auth, {
    name: "Workspace high priority",
    visibility: "shared",
    definition: { display: {}, filters: { priorities: ["high"] } },
  });
  await setViewDefault(requestContext, auth, "workspace", shared.id);
  const personal = await createView(requestContext, auth, {
    name: "Workspace low priority",
    visibility: "personal",
    definition: { display: {}, filters: { priorities: ["low"] } },
  });
  await setViewDefault(requestContext, auth, "personal", personal.id);
  const boardPath = `${origin}${basePath}${auth.workspace}/boards`;
  const clean = await watchPage(page, []);
  await page.goto(`${boardPath}/${board.id}`);
  await expect(
    page.getByRole("link", { name: /Publish deployment checklist/ }),
  ).toBeAttached();
  await expect(
    page.getByRole("link", { name: /Tidy release notes/ }),
  ).toHaveCount(0);
  await page.getByText("Filters", { exact: true }).click();
  const csv = page.waitForResponse((response) => {
    const url = new URL(response.url());
    return (
      url.pathname.endsWith(`/boards/${board.id}/cards`) &&
      url.searchParams.has("priorities")
    );
  });
  await page.getByLabel("Filter by priority").selectOption("low");
  const overlay = await csv;
  expect(overlay.status()).toBe(200);
  expect(new URL(overlay.url()).searchParams.getAll("categories")).toEqual([
    "backlog,ready",
  ]);
  await expect(
    page.getByRole("link", { name: /Tidy release notes/ }),
  ).toBeAttached();
  await expect(
    page.getByRole("link", { name: /Publish deployment checklist/ }),
  ).toHaveCount(0);
  await page.getByLabel("Filter by priority").selectOption("");
  await expect(
    page.getByRole("link", { name: /Publish deployment checklist/ }),
  ).toBeAttached();
  await page.getByRole("button", { name: "Manage views" }).click();
  const manager = page.getByRole("dialog", { name: "Manage Saved Views" });
  await manager.getByRole("button", { name: "Clear personal default" }).click();
  await expect(
    manager.getByRole("button", { name: "Clear personal default" }),
  ).toHaveCount(0);
  await manager.getByRole("button", { name: "Close dialog" }).click();
  // The current view and URL never changed; the active default query refetched.
  expect(new URL(page.url()).searchParams.get("view")).toBeNull();
  await expect(
    page.getByRole("link", { name: /Tidy release notes/ }),
  ).toBeAttached();

  await page.getByRole("link", { name: "Boards", exact: true }).last().click();
  await page.getByRole("link", { name: "All workspace cards" }).click();
  await expect(page).toHaveURL(`${boardPath}?scope=workspace`);
  const results = page.getByRole("list", { name: "Workspace Cards" });
  await expect(results.getByRole("listitem")).toHaveCount(2);
  await expect(results).toContainText("Tidy release notes");
  await expect(results).toContainText("Refresh runbook index");
  await expect(results).not.toContainText("Publish deployment checklist");
  await page.getByRole("button", { name: "Manage views" }).click();
  await manager.getByRole("button", { name: "Clear personal default" }).click();
  await expect(
    manager.getByRole("button", { name: "Clear personal default" }),
  ).toHaveCount(0);
  await manager.getByRole("button", { name: "Close dialog" }).click();
  await expect(results).toContainText("Publish deployment checklist");
  await expect(results).toContainText("Review customer escalations");
  await expect(results).not.toContainText("Refresh runbook index");
  const workspaceSelect = page.getByRole("combobox", {
    name: "Saved view",
    exact: true,
  });
  await expect(workspaceSelect).toBeVisible();
  await expect(
    workspaceSelect.getByRole("option", { name: "Board priorities" }),
  ).toHaveCount(0);
  await page.getByRole("button", { name: "Manage views" }).click();
  const managerSelect = manager.getByRole("combobox", {
    name: "Saved view",
    exact: true,
  });
  await managerSelect.selectOption(personal.id);
  await manager.getByRole("button", { name: "Set personal default" }).click();
  await expect(
    manager.getByRole("button", { name: "Clear personal default" }),
  ).toBeVisible();
  await managerSelect.selectOption("default");
  await manager.getByRole("button", { name: "Close dialog" }).click();
  await expect(results).toContainText("Tidy release notes");
  await expect(results).not.toContainText("Publish deployment checklist");
  await workspaceSelect.selectOption("all");
  await expect(results.getByRole("listitem")).toHaveCount(4);
  if (info.project.name === "root-desktop")
    await capture(page, info, "workspace-cards", clean, ["light"]);
  await results
    .getByRole("link", { name: /Publish deployment checklist/ })
    .click();
  await expect(page).toHaveURL(new RegExp(`/cards/${firstCard.id}$`));
  await page.getByRole("button", { name: "Back to Board" }).click();
  await expect(page).toHaveURL(`${boardPath}?scope=workspace&view=all`);
  await expect(
    results.getByRole("link", { name: /Publish deployment checklist/ }),
  ).toBeFocused();

  await page.getByRole("button", { name: "Manage views" }).click();
  await manager.getByLabel("New view name").fill("Workspace release overview");
  await manager.getByRole("button", { name: "Create saved view" }).click();
  await expect(
    manager.getByRole("heading", {
      name: /Workspace release overview Personal/,
    }),
  ).toBeVisible();
  const views = await json<Schema<"SavedView">[]>(
    await requestContext.get(`${auth.root}/saved-views`),
  );
  const created = views.find(
    ({ name }) => name === "Workspace release overview",
  );
  expect(created).toBeDefined();
  expect(created!.board_id ?? null).toBeNull();
  await clean();
});

test("Inbox bulk actions target mounted rows, excluding denied anchors", async ({
  page,
  browser,
  request,
  server,
}) => {
  const { origin, basePath } = server;
  await provision(request, origin);
  const current = await authenticate(page.request, origin);
  const auth = ownerScope(current, origin);
  const board = await createBoard(page.request, auth, "Inbox triage queue");
  const visible = await addCard(
    page.request,
    auth,
    board.id,
    "Available discussion",
    0,
  );
  const denied = await addCard(
    page.request,
    auth,
    board.id,
    "Forbidden Card",
    1,
  );
  const vanished = await addCard(
    page.request,
    auth,
    board.id,
    "Missing notices",
    2,
  );
  const filtered = await addCard(
    page.request,
    auth,
    board.id,
    "Filtered notices",
    3,
  );
  const peer = await browser.newContext();
  try {
    const writer = await invite(
      page.request,
      auth,
      peer.request,
      colleague,
      "member",
    );
    for (const card of [visible, denied, vanished, filtered]) {
      for (let i = 0; i < (card.id === visible.id ? 7 : 1); i++) {
        const latest = await cardByNumber(peer.request, auth.root, card.id);
        const response = await peer.request.post(
          `${auth.root}/cards/${card.id}/comments`,
          {
            headers: { ...writer.headers, "Idempotency-Key": randomUUID() },
            data: {
              expected_revision: latest.revision,
              body: `Review request ${i + 1}`,
              mentioned_account_ids: [current.account_id],
            },
          },
        );
        expect(response.status(), await response.text()).toBe(201);
      }
    }
    const inbox = `${auth.root}/inbox`;
    const notices = await json<Schema<"InboxNoticesResponse">>(
      await page.request.get(
        `${inbox}/notices?anchor_kind=card&anchor_id=${visible.id}&category=mention`,
      ),
    );
    const expected = notices.notices.map(({ id }) => id).sort();
    expect(expected).toHaveLength(7);
    const forbiddenUrl = `${auth.root}/cards/${denied.id}`;
    const clean = await watchPage(page, [
      { path: new URL(forbiddenUrl).pathname, status: 403 },
      { path: new URL(`${inbox}/notices`).pathname, status: 404 },
    ]);
    // Real inbox previews are deliberately left unchanged. The individual
    // reauthorization/paginated reads see newer permissions than that snapshot.
    await page.route(
      (url) => url.href.startsWith(`${forbiddenUrl}?`),
      (route) => route.fulfill({ status: 403, json: {} }),
    );
    await page.route(
      (url) =>
        url.pathname === new URL(`${inbox}/notices`).pathname &&
        url.searchParams.get("anchor_id") === vanished.id,
      (route) => route.fulfill({ status: 404, json: {} }),
    );
    await page.route(
      (url) =>
        url.pathname === new URL(`${inbox}/notices`).pathname &&
        url.searchParams.get("anchor_id") === filtered.id,
      (route) =>
        route.fulfill({
          status: 200,
          json: { notices: [], next_cursor: null },
        }),
    );
    await page.goto(`${origin}${basePath}inbox`);
    await page.getByRole("button", { name: "Mentions", exact: true }).click();
    const visibleGroup = page
      .locator(".inbox-group")
      .filter({ hasText: visible.title });
    const vanishedGroup = page
      .locator(".inbox-group")
      .filter({ hasText: vanished.title });
    await expect(visibleGroup.locator(".notice-list li")).toHaveCount(5);
    await expect(vanishedGroup).toBeVisible();
    await vanishedGroup.getByRole("button", { name: /Expand/ }).click();
    await expect(vanishedGroup).toHaveCount(0);
    const filteredGroup = page
      .locator(".inbox-group")
      .filter({ hasText: filtered.title });
    await filteredGroup.getByRole("button", { name: /Expand/ }).click();
    await expect(filteredGroup).toHaveCount(0);
    await expect(page.locator(".inbox-group")).toHaveCount(1);
    await visibleGroup.getByRole("button", { name: /Expand/ }).click();
    await expect(visibleGroup.locator(".notice-list li")).toHaveCount(7);
    const read = page.waitForRequest(
      (req) => req.url() === `${inbox}/read` && req.method() === "POST",
    );
    await page
      .getByRole("button", { name: "Mark shown notices read", exact: true })
      .click();
    expect((await read).postDataJSON().notification_ids.sort()).toEqual(
      expected,
    );
    const markDone = page.waitForRequest(
      (req) => req.url() === `${inbox}/done` && req.method() === "POST",
    );
    await page
      .getByRole("button", { name: "Done with shown notices", exact: true })
      .click();
    expect((await markDone).postDataJSON().notification_ids.sort()).toEqual(
      expected,
    );
    await expect(visibleGroup).toHaveCount(0);
    await expect(
      page.getByRole("button", {
        name: "Done with shown notices",
        exact: true,
      }),
    ).toHaveCount(0);
    // Done is not category-filtered: a real Card reopen update and its
    // mentions remain in the same independent expanded group.
    await json<Schema<"CardFollow">>(
      await page.request.put(`${auth.root}/cards/${visible.id}/follow`, {
        headers: auth.headers,
        data: { state: "following" },
      }),
    );
    const boardApi = `${auth.root}/boards/${board.id}`;
    for (const category of ["cancelled", "backlog"]) {
      const card = await cardByNumber(peer.request, auth.root, visible.id);
      const latestBoard = await json<Schema<"Board">>(
        await peer.request.get(boardApi),
      );
      const columns = await json<Schema<"Column">[]>(
        await peer.request.get(`${boardApi}/columns`),
      );
      const location = (column: Schema<"Column">) => ({
        board_id: board.id,
        column_id: column.id,
        expected_board_revision: latestBoard.revision,
        expected_column_revision: column.revision,
      });
      await json<Schema<"CardMutation">>(
        await peer.request.post(`${auth.root}/cards/${visible.id}/moves`, {
          headers: writer.headers,
          data: {
            expected_revision: card.revision,
            from: location(columns.find(({ id }) => id === card.column_id)!),
            to: location(
              columns.find((column) => column.category === category)!,
            ),
            position: 0,
          },
        }),
      );
    }
    const updates = await json<Schema<"InboxNoticesResponse">>(
      await page.request.get(
        `${inbox}/notices?anchor_kind=card&anchor_id=${visible.id}&category=update`,
      ),
    );
    expect(updates.notices).toHaveLength(1);
    const doneUpdate = await page.request.post(`${inbox}/done`, {
      headers: auth.headers,
      data: { notification_ids: updates.notices.map(({ id }) => id) },
    });
    expect(doneUpdate.ok(), await doneUpdate.text()).toBe(true);
    await page.getByRole("button", { name: "Done", exact: true }).click();
    const expandedDone = page.waitForRequest((req) => {
      const url = new URL(req.url());
      return (
        url.pathname === new URL(`${inbox}/notices`).pathname &&
        url.searchParams.get("done") === "true"
      );
    });
    await visibleGroup.getByRole("button", { name: /Expand/ }).click();
    expect(
      new URL((await expandedDone).url()).searchParams.has("category"),
    ).toBe(false);
    await expect(visibleGroup.locator(".notice-list li")).toHaveCount(8);
    const reopen = page.waitForRequest(
      (req) => req.url() === `${inbox}/reopen` && req.method() === "POST",
    );
    await page
      .getByRole("button", { name: "Reopen shown notices", exact: true })
      .click();
    expect((await reopen).postDataJSON().notification_ids.sort()).toEqual(
      [...expected, ...updates.notices.map(({ id }) => id)].sort(),
    );
    await expect(visibleGroup).toHaveCount(0);
    await clean();
  } finally {
    await peer.close();
  }
});
