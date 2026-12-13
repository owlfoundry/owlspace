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
import {
  assertSecretNotStored,
  owner,
  provision,
  watchPage,
} from "./operations";

test.use({ actionTimeout: 8_000 });

type Schema<T extends keyof components["schemas"]> = components["schemas"][T];
const peer = {
  display_name: "Avery Chen",
  email: "avery@example.test",
  password: "test-avery-strong-password",
};
const identity = { origin: "", basePath: "/" };
const artifact = {
  name: "research.txt",
  mimeType: "text/plain",
  buffer: Buffer.from("Workbench notes, revision one\n"),
};
const png = {
  name: "timeline.png",
  mimeType: "image/png",
  buffer: Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jPioAAAAASUVORK5CYII=",
    "base64",
  ),
};

async function json<T>(res: APIResponse, code = 200): Promise<T> {
  expect(
    res.status(),
    res.status() === code ? res.url() : await res.text(),
  ).toBe(code);
  return res.json() as Promise<T>;
}
async function signInOwner(request: APIRequestContext, origin: string) {
  const result = await request.post(`${origin}/api/browser/auth/login`, {
    headers: { Origin: origin },
    data: { email: owner.email, password: owner.password },
  });
  expect(result.ok()).toBe(true);
  return json<Schema<"SessionContext">>(
    await request.get(`${origin}/api/browser/auth/session`),
  );
}
async function login(page: Page, server: typeof identity) {
  await provision(page.request, server.origin);
  const session = await signInOwner(page.request, server.origin);
  const org = session.organizations[0]!;
  const workspace = org.workspaces.find((entry) => entry.is_default)!;
  const orgRoot = `${server.origin}/api/browser/organizations/${org.organization_id}`;
  return {
    session,
    org,
    workspace,
    orgRoot,
    root: `${orgRoot}/workspaces/${workspace.workspace_id}`,
    base: `${server.origin}${server.basePath}${workspace.workspace_id}`,
    headers: { Origin: server.origin, "x-owlspace-csrf": session.csrf_token },
  };
}
type Auth = Awaited<ReturnType<typeof login>>;

async function registerPeer(
  auth: Auth,
  request: APIRequestContext,
  other: APIRequestContext,
) {
  const invite = await json<{ token: string }>(
    await request.post(`${auth.root}/invites`, {
      headers: auth.headers,
      data: {
        role: "member",
        max_uses: 1,
        expires_at: new Date(Date.now() + 3600_000).toISOString(),
      },
    }),
    201,
  );
  await json(
    await other.post(
      `${auth.headers.Origin}/api/browser/auth/invite-registration`,
      {
        headers: { Origin: auth.headers.Origin },
        data: { token: invite.token, registration: peer },
      },
    ),
  );
  const session = await json<Schema<"SessionContext">>(
    await other.get(`${auth.headers.Origin}/api/browser/auth/session`),
  );
  return session.account_id;
}
async function registerAgents(auth: Auth, request: APIRequestContext) {
  const { Origin } = auth.headers;
  const confirm = await request.post(
    `${Origin}/api/browser/auth/confirm-password`,
    { headers: auth.headers, data: { password: owner.password } },
  );
  expect(confirm.ok()).toBe(true);
  const { code } = await json<{ code: string }>(
    await request.post(`${auth.orgRoot}/machine-enrollments`, {
      headers: auth.headers,
      data: {
        kind: "local_daemon",
        workspace_ids: [auth.workspace.workspace_id],
      },
    }),
    201,
  );
  const machine = randomUUID();
  const { credential } = await json<{ credential: string }>(
    await request.post(`${Origin}/api/machine/enrollments/redeem`, {
      data: {
        code,
        organization_id: auth.org.organization_id,
        machine_id: machine,
        installation_id: randomUUID(),
        name: "Workshop",
      },
    }),
    201,
  );
  const agents = [];
  for (const name of ["Atlas", "Scout"]) {
    const id = randomUUID();
    const stepUp = await request.post(
      `${Origin}/api/browser/auth/confirm-password`,
      { headers: auth.headers, data: { password: owner.password } },
    );
    expect(stepUp.ok()).toBe(true);
    await json<Schema<"AgentCredentialIssued">>(
      await request.post(`${auth.root}/machines/${machine}/agents`, {
        headers: auth.headers,
        data: {
          agent_id: id,
          name,
          permissions: ["read", "write", "automation_write", "dispatch"],
        },
      }),
      201,
    );
    agents.push({ id, name });
  }
  return { agents, machine, credential };
}
async function seedBoard(auth: Auth, request: APIRequestContext) {
  const board = await json<Schema<"Board">>(
    await request.post(`${auth.root}/boards`, {
      headers: auth.headers,
      data: { name: "Fieldwork" },
    }),
    201,
  );
  const columns = await json<Schema<"Column">[]>(
    await request.get(`${auth.root}/boards/${board.id}/columns`),
  );
  return {
    board,
    backlog: columns.find((entry) => entry.category === "backlog")!,
  };
}
async function seedCard(
  auth: Auth,
  request: APIRequestContext,
  board: Schema<"Board">,
  backlog: Schema<"Column">,
  source?: { channel: string; id: string },
) {
  return json<Schema<"Card">>(
    await request.post(`${auth.root}/boards/${board.id}/cards`, {
      headers: auth.headers,
      data: {
        title: "Write field notes",
        column_id: backlog.id,
        expected_board_revision: board.revision,
        expected_column_revision: backlog.revision,
        position: 0,
        ...(source && {
          source_channel_id: source.channel,
          source_message_id: source.id,
        }),
      },
    }),
    201,
  );
}
async function saveView(
  page: Page,
  info: TestInfo,
  view: string,
  check?: () => Promise<void>,
) {
  const directory = fileURLToPath(
    new URL(
      "../../../../target/pwa-validation/screenshots-44-4/",
      import.meta.url,
    ),
  );
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await expect(page.locator("html")).toHaveAttribute(
      "data-theme",
      colorScheme,
    );
    if (check) await check();
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({
      path: `${directory}${view}-${info.project.name}-${colorScheme}.png`,
      fullPage: true,
      caret: "initial",
    });
  }
}
async function newChannel(
  page: Page,
  name: string,
  kind: "public" | "private",
) {
  await page
    .getByRole("button", { name: "Create Channel", exact: true })
    .click();
  const dialog = page.getByRole("dialog", { name: "Create Channel" });
  await dialog.getByLabel("Channel name").fill(name);
  await dialog.getByLabel("Visibility").selectOption(kind);
  await dialog.getByLabel("Topic").fill("Field notes, evidence, and handoffs");
  await dialog.getByRole("button", { name: "Create Channel" }).click();
  await expect(
    page.getByRole("heading", { name: `#${name}`, exact: true }),
  ).toBeVisible();
  return new URL(page.url()).pathname.split("/").at(-1)!;
}
async function send(page: Page, text: string) {
  await page.getByRole("textbox", { name: "Message", exact: true }).fill(text);
  await page.getByRole("button", { name: "Send message" }).click();
  await expect(
    page.getByRole("textbox", { name: "Message", exact: true }),
  ).toHaveValue("");
}
async function openHuman(page: Page, auth: Auth) {
  await page.goto(`${auth.base}/members`);
  await page
    .getByRole("button", { name: `Message ${peer.display_name}`, exact: true })
    .click();
  await expect(
    page.getByRole("heading", { name: peer.display_name, exact: true }),
  ).toBeVisible();
  return new URL(page.url()).pathname.split("/").at(-1)!;
}

test("Channels and DMs use Core projections, Card links, and explicit settings", async ({
  page,
  server,
  browser,
}, info) => {
  const auth = await login(page, server);
  const other = await browser.newContext();
  const member = await registerPeer(auth, page.request, other.request);
  const { agents } = await registerAgents(auth, page.request);
  const { board, backlog } = await seedBoard(auth, page.request);
  const card = await seedCard(auth, page.request, board, backlog);
  const clean = await watchPage(page, []);
  try {
    await page.goto(`${auth.base}/channels`);
    await expect(
      page.getByRole("heading", { name: "#general", exact: true }),
    ).toBeVisible();
    if (info.project.name.endsWith("desktop")) {
      const sidebar = page.locator(".sidebar");
      await expect(
        sidebar.getByRole("link", { name: "Account & theme", exact: true }),
      ).toBeInViewport({ ratio: 1 });
      await expect(
        sidebar.getByLabel("Sidebar theme preference", { exact: true }),
      ).toBeInViewport({ ratio: 1 });
      await expect(
        sidebar.getByText(owner.display_name, { exact: true }),
      ).toBeInViewport({ ratio: 1 });
      await expect(
        sidebar.getByRole("button", { name: "Sign out" }),
      ).toBeInViewport({ ratio: 1 });
    }
    const channel = await newChannel(page, "field-notes", "public");
    // Use a second authorized account for a server-owned unread and mention.
    const remote = await json<Schema<"SessionContext">>(
      await other.request.get(`${server.origin}/api/browser/auth/session`),
    );
    await json(
      await other.request.post(`${auth.root}/channels/${channel}/messages`, {
        headers: {
          Origin: server.origin,
          "x-owlspace-csrf": remote.csrf_token,
        },
        data: {
          expected_thread_epoch: 1,
          body: "Morgan, field notes are ready.",
          mentioned_account_ids: [auth.session.account_id],
        },
      }),
      201,
    );
    const nav = page.getByRole("navigation", { name: "Channel list" });
    const channelLink = nav.getByRole("link", { name: /#field-notes/ });
    await expect(
      channelLink.getByLabel("Unread", { exact: true }),
    ).toBeVisible();
    await expect(
      channelLink.getByLabel("Unread mention", { exact: true }),
    ).toBeVisible();
    await page
      .getByRole("button", { name: "Mark visible messages read" })
      .click();
    await expect(channelLink.getByLabel("Unread", { exact: true })).toHaveCount(
      0,
    );
    await expect(
      channelLink.getByLabel("Unread mention", { exact: true }),
    ).toHaveCount(0);
    await page.getByRole("button", { name: "@ Mention", exact: true }).click();
    const mention = page.getByRole("dialog", { name: "Mention someone" });
    await mention
      .getByRole("combobox", { name: "Member or Agent" })
      .selectOption(member);
    await mention.getByRole("button", { name: "Insert mention" }).click();
    await expect(
      page.getByRole("textbox", { name: "Message", exact: true }),
    ).toHaveValue(`@${peer.display_name} `);
    await send(
      page,
      `Review #${card.card_number} and ${auth.base}/cards/${card.id}.\n\n\`#${card.card_number}\`\n\n\`\`\`\n#${card.card_number}\n\`\`\``,
    );
    const message = page.locator(".discussion-message").last();
    await expect(
      message.locator(".safe-markdown a.inline-card-link"),
    ).toHaveCount(2);
    await expect(message.locator(".safe-markdown code a")).toHaveCount(0);
    await message
      .getByRole("button", { name: "Link Card", exact: true })
      .click();
    const pick = page.getByRole("dialog", { name: "Link a Card" });
    await pick.getByLabel("Card").selectOption(card.id);
    await pick.getByRole("button", { name: "Link Card", exact: true }).click();
    await expect(
      message.getByRole("list", { name: "Linked Cards" }),
    ).toContainText("Write field notes");
    await message
      .getByRole("button", { name: "Create Card from message" })
      .click();
    const createCard = page.getByRole("dialog", {
      name: "Create Card from message",
    });
    await createCard.getByLabel("Card title").fill("Notebook follow-up");
    await createCard
      .getByRole("combobox", { name: "Board", exact: true })
      .selectOption(board.id);
    await createCard
      .getByRole("button", { name: "Create Card", exact: true })
      .click();
    await expect(
      message.getByRole("list", { name: "Linked Cards" }),
    ).toContainText("Notebook follow-up");
    await page
      .getByRole("button", { name: "Channel settings", exact: true })
      .click();
    const settings = page.getByRole("dialog", { name: "Channel settings" });
    await settings.getByLabel("Posting policy").selectOption("managers_only");
    await settings
      .getByRole("button", { name: "Save Channel settings" })
      .click();
    await expect
      .poll(
        async () =>
          (
            await json<Schema<"ChannelSnapshot">>(
              await page.request.get(`${auth.root}/channels/${channel}`),
            )
          ).posting_policy,
      )
      .toBe("managers_only");
    await settings.getByRole("button", { name: "Change visibility" }).click();
    await expect(settings).toContainText("one-way");
    await settings
      .getByRole("button", { name: "Make private", exact: true })
      .click();
    await settings.getByLabel("Invite type").selectOption("agent");
    await settings
      .getByRole("combobox", { name: "Agent", exact: true })
      .selectOption(agents[0]!.id);
    await settings.getByRole("button", { name: "Invite Agent" }).click();
    await expect(settings.getByLabel("Atlas role")).toHaveValue("member");
    await settings.getByRole("button", { name: "Close dialog" }).click();
    await page
      .getByRole("button", { name: "New context", exact: true })
      .click();
    await page
      .getByRole("dialog", { name: "Start new context" })
      .getByRole("button", { name: "Start new context" })
      .click();
    await expect(page.locator(".discussion-context")).toContainText(
      "New context",
    );
    await expect(
      page.getByText("Morgan, field notes are ready."),
    ).toBeVisible();
    await saveView(page, info, "channels", clean);
    await message.getByRole("link", { name: /Notebook follow-up/ }).click();
    await expect(
      page.getByRole("heading", { name: "Linked discussions" }),
    ).toBeVisible();
    await expect(
      page.getByRole("link", { name: "#field-notes", exact: true }),
    ).toBeVisible();
    await page.goto(`${auth.base}/channels`);
    await newChannel(page, "quiet-drafts", "private");
    await page.keyboard.press("Control+k");
    await page
      .getByRole("dialog")
      .getByRole("option", { name: /Direct messages/ })
      .click();
    await expect(
      page.getByRole("heading", { name: "Direct messages", exact: true }),
    ).toBeVisible();
    await openHuman(page, auth);
    await send(page, "Please annotate the handoff before Friday.");
    await saveView(page, info, "direct-messages", clean);
    await page.getByRole("button", { name: "Open DM", exact: true }).click();
    const open = page.getByRole("dialog", { name: "Open direct message" });
    await open.getByLabel("Conversation type").selectOption("agent");
    await open
      .getByRole("combobox", { name: "Agent", exact: true })
      .selectOption(agents[0]!.id);
    await open.getByRole("button", { name: "Open conversation" }).click();
    await expect(
      page.getByRole("heading", { name: "Atlas", exact: true }),
    ).toBeVisible();
    await send(page, "Outline the handoff checklist.");
    await expect(
      page.getByRole("list", { name: "Agent activity" }),
    ).toContainText("Thinking");
    const dmId = new URL(page.url()).pathname.split("/").at(-1)!;
    server.sql(
      `UPDATE deliveries SET state='failed', reason='executor_failed', outcome='failed', updated_at=clock_timestamp(), failure_channel_seq=latest_input_seq, retry_at=NULL WHERE channel_id='${dmId}'`,
    );
    await page.reload();
    await expect(
      page.getByRole("list", { name: "Agent activity" }),
    ).toContainText("executor failed");
    await page.getByRole("button", { name: "Retry", exact: true }).click();
    await expect(
      page.getByRole("list", { name: "Agent activity" }),
    ).toContainText("Thinking");
    await page.goto(`${auth.base}/account`);
    await page.getByRole("checkbox", { name: "Appear offline" }).click();
    await expect
      .poll(
        async () =>
          (
            await json<Schema<"NotificationPreferences">>(
              await page.request.get(
                `${server.origin}/api/browser/notification-preferences`,
              ),
            )
          ).appear_offline,
      )
      .toBe(true);
    const roster = await json<Schema<"WorkspaceHumanRoster">>(
      await other.request.get(`${auth.root}/members`),
    );
    expect(
      roster.members.find(
        (entry) => entry.account_id === auth.session.account_id,
      )?.presence,
    ).toBe("offline");
    expect(member).not.toBe(auth.session.account_id);
    await clean();
  } finally {
    await other.close();
  }
});

test("live revocation drops authorized history, unsaved draft and Card backlink", async ({
  page,
  browser,
  server,
}) => {
  const auth = await login(page, server);
  const other = await browser.newContext();
  try {
    const id = await registerPeer(auth, page.request, other.request);
    await page.goto(`${auth.base}/channels`);
    const channel = await newChannel(page, "private-editors", "private");
    const route = `${auth.root}/channels/${channel}`;
    const grant = `${route}/members/human/${id}`;
    expect(
      (
        await page.request.put(grant, {
          headers: auth.headers,
          data: { role: "member" },
        })
      ).ok(),
    ).toBe(true);
    const { id: message } = await json<Schema<"MessageMutation">>(
      await page.request.post(`${route}/messages`, {
        headers: auth.headers,
        data: { body: "Restricted expedition note", expected_thread_epoch: 1 },
      }),
      201,
    );
    const { board, backlog } = await seedBoard(auth, page.request);
    const card = await seedCard(auth, page.request, board, backlog, {
      channel,
      id: message,
    });
    const reader = await other.newPage();
    const hints: string[] = [];
    reader.on("websocket", (socket) => {
      socket.on("framereceived", ({ payload }) => {
        if (typeof payload === "string") hints.push(payload);
      });
    });
    const inspector = await other.newPage();
    await inspector.goto(`${auth.base}/cards/${card.id}`);
    await expect(
      inspector.getByRole("link", { name: "#private-editors", exact: true }),
    ).toBeVisible();
    await reader.goto(`${auth.base}/channels/${channel}`);
    await expect(
      reader.getByText("Restricted expedition note", { exact: true }),
    ).toBeVisible();
    await reader
      .getByRole("textbox", { name: "Message", exact: true })
      .fill("Unsaved private draft");
    hints.length = 0;
    const access = reader.waitForResponse(
      (response) =>
        response.url() === route && [403, 404].includes(response.status()),
    );
    expect(
      (await page.request.delete(grant, { headers: auth.headers })).status(),
    ).toBe(204);
    await access;
    expect(hints).toContain(JSON.stringify({ scope: "channels" }));
    await expect(
      reader.getByRole("heading", {
        name: "Discussion unavailable",
        exact: true,
      }),
    ).toBeVisible();
    await expect(
      reader.getByText("Restricted expedition note", { exact: true }),
    ).toHaveCount(0);
    await expect(
      reader.getByRole("textbox", { name: "Message", exact: true }),
    ).toHaveCount(0);
    await expect(
      inspector.getByRole("link", { name: "#private-editors", exact: true }),
    ).toHaveCount(0);
    expect(
      (
        await page.request.put(grant, {
          headers: auth.headers,
          data: { role: "member" },
        })
      ).ok(),
    ).toBe(true);
    await expect(
      reader.getByRole("textbox", { name: "Message", exact: true }),
    ).toHaveValue("");
  } finally {
    await other.close();
  }
});

test("versioned Space Files and visibility-expanding private DM promotion", async ({
  page,
  server,
  browser,
}, info) => {
  const auth = await login(page, server);
  const other = await browser.newContext();
  const clean = await watchPage(page, [
    { path: new URL(`${auth.root}/space-files/by-path`).pathname, status: 404 },
  ]);
  try {
    await registerPeer(auth, page.request, other.request);
    await page.goto(`${auth.base}/files`);
    await page
      .getByRole("button", { name: "Upload file", exact: true })
      .click();
    const upload = page.getByRole("dialog", { name: "Upload Space File" });
    await upload
      .getByLabel("Workspace-relative path")
      .fill("research/notebook.txt");
    await upload.getByLabel("File", { exact: true }).setInputFiles(artifact);
    await upload.getByRole("button", { name: "Publish file" }).click();
    const row = page
      .getByRole("listitem")
      .filter({ hasText: "research/notebook.txt" });
    await expect(row).toContainText("Revision 1");
    await row.getByRole("button", { name: "File details" }).click();
    await expect(row).toContainText("SHA-256");
    await expect(
      row.getByText(`${artifact.buffer.byteLength} B`, { exact: true }),
    ).toBeVisible();
    const downloaded = page.waitForEvent("download");
    await row.getByRole("button", { name: "Download current version" }).click();
    expect((await downloaded).suggestedFilename()).toBe("notebook.txt");
    const { current_version: first } = await json<Schema<"SpaceFileDetails">>(
      await page.request.get(
        `${auth.root}/space-files/by-path?path=research%2Fnotebook.txt`,
      ),
    );
    expect(first).toBeTruthy();
    const { board, backlog } = await seedBoard(auth, page.request);
    const card = await seedCard(auth, page.request, board, backlog);
    await json(
      await page.request.post(`${auth.root}/cards/${card.id}/artifacts`, {
        headers: auth.headers,
        data: {
          expected_revision: card.revision,
          title: "Original notebook",
          target: {
            kind: "space_file",
            path_id: first!.path_id,
            version_id: first!.version_id,
          },
        } satisfies Schema<"CreateArtifact">,
      }),
      201,
    );
    await row.getByRole("button", { name: "Upload new version" }).click();
    const replacement = page.getByRole("dialog", {
      name: "Upload new version",
    });
    await replacement.getByLabel("File", { exact: true }).setInputFiles({
      ...artifact,
      buffer: Buffer.from("Workbench notes, revision two\n"),
    });
    await replacement.getByRole("button", { name: "Publish file" }).click();
    await expect(row).toContainText("Revision 2");
    await saveView(page, info, "files", clean);
    await page.goto(`${auth.base}/cards/${card.id}`);
    await page
      .getByRole("button", { name: "Original notebook", exact: true })
      .click();
    const pinned = page.getByRole("dialog", { name: "Original notebook" });
    await expect(pinned).toContainText(first!.sha256);
    const pinnedDownload = page.waitForEvent("download");
    await pinned
      .getByRole("button", { name: "Download pinned version" })
      .click();
    expect((await pinnedDownload).suggestedFilename()).toBe("notebook.txt");
    const context = await openHuman(page, auth);
    await page.locator('input[type="file"]').setInputFiles(artifact);
    await send(page, "Private notebook for the handoff.");
    const uploaded = page
      .getByRole("list", { name: "Message files" })
      .getByRole("listitem");
    await expect(uploaded).toContainText("research.txt");
    await uploaded
      .getByRole("button", { name: "Promote to Space Files" })
      .click();
    const promotion = page.getByRole("dialog", {
      name: "Promote to Space Files",
    });
    await expect(promotion).toContainText(auth.workspace.name);
    await expect(promotion).toContainText(
      "cannot read the private discussion or DM",
    );
    await promotion.getByLabel("Destination path").fill("shared/from-dm.txt");
    await promotion.getByRole("button", { name: "Review destination" }).click();
    await expect(promotion).toContainText("shared/from-dm.txt");
    await promotion.getByRole("button", { name: "Confirm promotion" }).click();
    await expect(promotion).toHaveCount(0);
    await page.goto(`${auth.base}/files`);
    await expect(
      page.getByText("shared/from-dm.txt", { exact: true }),
    ).toBeVisible();
    await page.getByRole("button", { name: "Chat Files", exact: true }).click();
    const chat = page.getByRole("listitem").filter({ hasText: "research.txt" });
    await expect(
      chat.getByRole("button", { name: "Download", exact: true }),
    ).toBeVisible();
    await expect(page.getByText(/Organization pool/)).toBeVisible();
    await expect(page.getByText(/1 GiB/).first()).toBeVisible();
    // Age the source row in the isolated database; the real GET calculates availability.
    server.sql(
      `UPDATE attachments SET created_at=clock_timestamp()-interval '2 years' WHERE message_id IN (SELECT id FROM channel_messages WHERE channel_id='${context}')`,
    );
    await page.reload();
    await expect(chat).toContainText("Unavailable");
    await expect(
      chat.getByRole("button", { name: "Download", exact: true }),
    ).toHaveCount(0);
    await saveView(page, info, "chat-files", clean);
    await page
      .getByRole("button", { name: "Space Files", exact: true })
      .click();
    await row.getByRole("button", { name: "File details" }).click();
    await row.getByRole("button", { name: "Delete path" }).click();
    await page
      .getByRole("dialog", { name: "Delete Space File" })
      .getByRole("button", { name: "Delete path" })
      .click();
    await expect(row).toHaveCount(0);
  } finally {
    await other.close();
  }
});

test.describe("isolated S3", () => {
  test.use({ s3: true });
  test("browser checksum upload and CSP-gated presigned preview", async ({
    page,
    server,
  }) => {
    const auth = await login(page, server);
    await page.addInitScript(() => {
      const violations: string[] = [];
      document.addEventListener("securitypolicyviolation", (event) =>
        violations.push(event.violatedDirective),
      );
      Object.assign(window, { captureViolations: () => violations });
    });
    await page.goto(`${auth.base}/channels`);
    await expect(
      page.getByRole("heading", { name: "#general", exact: true }),
    ).toBeVisible();
    const upload = page.waitForResponse(
      (response) =>
        new URL(response.url()).origin === server.s3Origin &&
        response.request().method() === "PUT",
    );
    await page.locator('input[type="file"]').setInputFiles(png);
    await send(page, "Raster chart for the field study.");
    const put = await upload;
    expect(put.ok()).toBe(true);
    expect(await put.request().headerValue("x-amz-checksum-sha256")).toMatch(
      /^[A-Za-z0-9+/]{43}=$/,
    );
    expect(await put.headerValue("access-control-allow-origin")).toBe(
      server.origin,
    );
    const preview = page.waitForResponse(
      (response) =>
        new URL(response.url()).origin === server.s3Origin &&
        response.request().resourceType() === "image",
    );
    await page
      .getByRole("list", { name: "Message files" })
      .getByRole("button", { name: "Preview", exact: true })
      .click();
    const get = await preview;
    expect(get.ok()).toBe(true);
    expect(new URL(get.url()).searchParams.get("response-cache-control")).toBe(
      "no-store",
    );
    expect(await get.headerValue("cache-control")).toBe("no-store");
    expect(await get.headerValue("x-content-type-options")).toBe("nosniff");
    await expect
      .poll(() =>
        page
          .getByRole("img", { name: png.name })
          .evaluate((node) => (node as HTMLImageElement).naturalWidth),
      )
      .toBe(1);
    const violations = () =>
      page.evaluate(() =>
        (
          window as Window & { captureViolations: () => string[] }
        ).captureViolations(),
      );
    expect(await violations()).toEqual([]);
    await expect(
      page.locator(
        "[style], style, script:not([src]), [src^='data:'], [src^='blob:']",
      ),
    ).toHaveCount(0);
    await page.evaluate(() => {
      const img = document.createElement("img");
      img.src = "https://outside.invalid/not-allowlisted.png";
      document.body.appendChild(img);
    });
    await expect.poll(violations).toContain("img-src");
  });
});

async function editGuard(
  page: Page,
  heading: string,
  value: string,
  button: string,
) {
  const section = page
    .locator("section")
    .filter({ has: page.getByRole("heading", { name: heading, exact: true }) })
    .filter({ has: page.getByRole("button", { name: button, exact: true }) })
    .last();
  await section.getByLabel("Hard stop threshold").fill(value);
  await section.getByRole("button", { name: button, exact: true }).click();
  return section;
}

test("automation order and histories, Loop Guard overrides, and write-only webhooks", async ({
  page,
  server,
}, info) => {
  const auth = await login(page, server);
  const { agents } = await registerAgents(auth, page.request);
  const { board, backlog } = await seedBoard(auth, page.request);
  const clean = await watchPage(page, []);
  await page.goto(`${auth.base}/automation`);
  await page
    .getByRole("button", { name: "Create schedule", exact: true })
    .click();
  const create = page.getByRole("dialog", { name: "Create schedule" });
  await create.getByLabel("Name", { exact: true }).fill("Morning triage");
  await create
    .getByLabel("Prompt", { exact: true })
    .fill("Review the open fieldwork Cards.");
  await create.getByLabel("Add target Agent").selectOption(agents[0]!.id);
  await create.getByLabel("Add target Agent").selectOption(agents[1]!.id);
  await create.getByRole("button", { name: "Move Scout up" }).click();
  await create.getByRole("button", { name: "Create schedule" }).click();
  const schedule = page
    .getByRole("listitem")
    .filter({ has: page.getByText("Morning triage", { exact: true }) });
  await expect(
    schedule
      .getByRole("list", { name: "Target order" })
      .getByRole("listitem")
      .first(),
  ).toHaveText("Scout");
  await schedule.getByRole("button", { name: "Pause", exact: true }).click();
  await expect(
    schedule.getByRole("button", { name: "Resume", exact: true }),
  ).toBeVisible();
  await schedule.getByRole("button", { name: "Resume", exact: true }).click();
  await expect(
    schedule.getByRole("button", { name: "Pause", exact: true }),
  ).toBeVisible();
  const schedules = await json<Schema<"Schedule">[]>(
    await page.request.get(`${auth.root}/schedules`),
  );
  expect(schedules[0]?.target_agent_ids).toEqual([
    agents[1]!.id,
    agents[0]!.id,
  ]);
  // Use a settled fixture with a different winning Agent to distinguish actual history from configured order.
  server.sql(
    `INSERT INTO schedule_runs (organization_id,workspace_id,id,schedule_id,schedule_revision,scheduled_for,state,selected_agent_id,prompt,authorizer_account_id,authorizer_principal_id,correlation_id,created_at,updated_at,terminal_at) SELECT organization_id,workspace_id,gen_random_uuid(),id,revision,clock_timestamp(),'succeeded','${agents[0]!.id}',prompt,authorizer_account_id,authorizer_principal_id,gen_random_uuid(),clock_timestamp(),clock_timestamp(),clock_timestamp() FROM schedules WHERE id='${schedules[0]!.id}'`,
  );
  await schedule.getByRole("button", { name: "History", exact: true }).click();
  const history = page.getByRole("dialog", {
    name: "Morning triage · History",
  });
  await expect(history).toContainText("Atlas");
  await expect(history).toContainText("Succeeded");
  await history.getByRole("button", { name: "Change history" }).click();
  await expect(history).toContainText("Pause");
  await history.getByRole("button", { name: "Close dialog" }).click();
  await page
    .getByRole("button", { name: "Event triggers", exact: true })
    .click();
  await page
    .getByRole("button", { name: "Create event trigger", exact: true })
    .click();
  const trigger = page.getByRole("dialog", { name: "Create event trigger" });
  await trigger.getByLabel("Name", { exact: true }).fill("Fieldwork review");
  await trigger
    .getByLabel("Instructions")
    .fill("Check new Cards for missing evidence.");
  await trigger.getByLabel("Add target Agent").selectOption(agents[1]!.id);
  await trigger.getByLabel("Add target Agent").selectOption(agents[0]!.id);
  await trigger.getByRole("button", { name: "Move Atlas up" }).click();
  await trigger.getByRole("button", { name: "Create event trigger" }).click();
  await expect(
    page.getByText("Fieldwork review", { exact: true }),
  ).toBeVisible();
  await saveView(page, info, "automation", clean);

  await page.goto(`${auth.base}/settings`);
  const workspaceGuard = await editGuard(
    page,
    "Loop Guard",
    "0",
    "Save Loop Guard",
  );
  await expect(workspaceGuard).toContainText(
    "Off · Effective: Off (Workspace)",
  );
  const orgGuard = await editGuard(
    page,
    "Organization Loop Guard",
    "4",
    "Save Loop Guard",
  );
  await expect(orgGuard).toContainText(
    "Explicit · Effective: 4 (Organization)",
  );
  await editGuard(page, "Loop Guard", "", "Save Loop Guard");
  await expect(workspaceGuard).toContainText(
    "Inherited · Effective: 4 (Organization)",
  );
  await saveView(page, info, "loop-guard", clean);
  await page.goto(`${auth.base}/boards/${board.id}`);
  await page
    .getByRole("button", { name: "Board settings", exact: true })
    .click();
  const boardGuard = await editGuard(
    page,
    "Loop Guard",
    "0",
    "Save Board Loop Guard",
  );
  await expect(boardGuard).toContainText("Off · Effective: Off (Board)");
  await editGuard(page, "Loop Guard", "", "Save Board Loop Guard");
  await expect(boardGuard).toContainText(
    "Inherited · Effective: 4 (Organization)",
  );
  await page.goto(`${auth.base}/channels`);
  const channel = await newChannel(page, "run-review", "public");
  await page
    .getByRole("button", { name: "Channel settings", exact: true })
    .click();
  const channelSettings = page.getByRole("dialog", {
    name: "Channel settings",
  });
  await expect(channelSettings).toContainText(
    "Inherited · Effective: 4 (Organization)",
  );
  await channelSettings.getByLabel("Hard stop threshold").fill("6");
  await channelSettings
    .getByRole("button", { name: "Save Channel settings" })
    .click();
  await expect(channelSettings).toContainText(
    "Explicit · Effective: 6 (Channel)",
  );
  await channelSettings.getByRole("button", { name: "Close dialog" }).click();
  const currentBoard = await json<Schema<"Board">>(
    await page.request.get(`${auth.root}/boards/${board.id}`),
  );
  const card = await seedCard(auth, page.request, currentBoard, backlog);
  server.sql(
    `INSERT INTO guard_counters (organization_id,workspace_id,id,card_id,consecutive,paused,warning_emitted) VALUES ('${auth.org.organization_id}','${auth.workspace.workspace_id}',gen_random_uuid(),'${card.id}',4,true,true); INSERT INTO guard_counters (organization_id,workspace_id,id,channel_id,consecutive,paused,warning_emitted) VALUES ('${auth.org.organization_id}','${auth.workspace.workspace_id}',gen_random_uuid(),'${channel}',4,true,true);`,
  );
  await page.reload();
  await expect(
    page.getByText("Loop Guard paused", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Resume", exact: true }).click();
  await expect(
    page.getByText("Loop Guard paused", { exact: true }),
  ).toHaveCount(0);
  await page.goto(`${auth.base}/cards/${card.id}`);
  await expect(
    page.getByText("Loop Guard paused", { exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Resume", exact: true }).click();
  await expect(
    page.getByText("Loop Guard paused", { exact: true }),
  ).toHaveCount(0);
  expect(
    server.sql(
      `SELECT count(*) FROM deliveries WHERE card_id='${card.id}' OR channel_id='${channel}'`,
    ),
  ).toBe("0");

  await page.goto(`${auth.base}/webhooks`);
  await page
    .getByRole("checkbox", { name: "Inherit Organization webhooks" })
    .click();
  await expect(
    page.getByRole("checkbox", { name: "Inherit Organization webhooks" }),
  ).not.toBeChecked();
  const key = Buffer.alloc(32, 58).toString("base64url");
  async function webhook(url: string, event: string) {
    await page
      .getByRole("button", { name: "Create webhook", exact: true })
      .click();
    const dialog = page.getByRole("dialog", { name: "Create webhook" });
    await dialog.getByLabel("HTTPS destination").fill(url);
    await dialog.getByLabel("Signing secret", { exact: false }).fill(key);
    await dialog.getByRole("checkbox", { name: event, exact: true }).check();
    // A disabled fixture creates no external outbound request.
    await dialog
      .getByRole("checkbox", { name: "Enabled", exact: true })
      .uncheck();
    await dialog.getByRole("button", { name: "Create webhook" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByText(url, { exact: true })).toBeVisible();
    await assertSecretNotStored(page, key);
    await expect(page.getByText(key, { exact: true })).toHaveCount(0);
  }
  await webhook("https://workspace.example.test/events", "card.created");
  await page
    .getByRole("button", { name: "Organization defaults", exact: true })
    .click();
  await webhook("https://organization.example.test/events", "card.moved");
  const hooks = await json<Schema<"OutboundWebhooksResponse">>(
    await page.request.get(`${auth.orgRoot}/webhooks`),
  );
  expect(hooks.webhooks[0]?.event_types).toEqual(["card.moved"]);
  expect(JSON.stringify(hooks)).not.toContain(key);
  server.sql(
    `INSERT INTO notification_deliveries (id,organization_id,workspace_id,kind,state,attempt_count,finished_at,last_http_status,outcome_code,webhook_id,webhook_scope_key,event_id,event_type,raw_body) VALUES (gen_random_uuid(),'${auth.org.organization_id}','${auth.workspace.workspace_id}','webhook','succeeded',1,clock_timestamp(),200,'delivered','${hooks.webhooks[0]!.id}',ARRAY['${auth.org.organization_id}'::uuid],gen_random_uuid(),'card.moved','{}');`,
  );
  await saveView(page, info, "webhooks", clean);
  await page
    .getByRole("button", { name: "Delivery history", exact: true })
    .click();
  await expect(
    page.getByRole("dialog", { name: "Delivery history" }),
  ).toContainText("HTTP 200");
  await clean();
});

async function seedMoveTrigger(auth: Auth, request: APIRequestContext) {
  const { agents } = await registerAgents(auth, request);
  const { board, backlog } = await seedBoard(auth, request);
  const list = `${auth.root}/event-triggers`;
  const fields = {
    name: "Review moved Cards",
    board_id: board.id,
    event_type: "card.moved",
    to_column_id: backlog.id,
    instructions: "Check the evidence.",
    target_agent_ids: [agents[0]!.id],
  } satisfies Schema<"EventTriggerFields">;
  const trigger = await json<Schema<"AutomationRevision">>(
    await request.post(list, {
      headers: { ...auth.headers, "Idempotency-Key": randomUUID() },
      data: fields,
    }),
    201,
  );
  return {
    fields,
    trigger,
    list,
    resource: `${list}/${trigger.id}`,
    columns: `${auth.root}/boards/${board.id}/columns`,
  };
}

test("editing a trigger retains its destination while columns load", async ({
  page,
  server,
}) => {
  const auth = await login(page, server);
  const seeded = await seedMoveTrigger(auth, page.request);
  const clean = await watchPage(page, []);
  const delay = Promise.withResolvers<void>();
  await page.route(seeded.columns, async (route) => {
    await delay.promise;
    await route.continue();
  });
  try {
    await page.goto(`${auth.base}/automation?show=triggers`);
    const loading = page.waitForRequest(seeded.columns);
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    await loading;
    const dialog = page.getByRole("dialog", { name: "Edit event trigger" });
    await expect(dialog.getByLabel("Destination column")).toHaveValue(
      seeded.fields.to_column_id,
    );
    await dialog
      .getByLabel("Name", { exact: true })
      .fill("Renamed move trigger");
    const patch = page.waitForResponse(
      (r) => r.url() === seeded.resource && r.request().method() === "PATCH",
    );
    await dialog.getByRole("button", { name: "Save changes" }).click();
    const saved = await patch;
    expect(saved.status()).toBe(200);
    expect(saved.request().postDataJSON()).toMatchObject({
      to_column_id: seeded.fields.to_column_id,
      name: "Renamed move trigger",
    });
    await expect(dialog).toHaveCount(0);
    const [settled] = await json<Schema<"EventTrigger">[]>(
      await page.request.get(seeded.list),
    );
    expect(settled).toMatchObject({
      to_column_id: seeded.fields.to_column_id,
      name: "Renamed move trigger",
    });
    await clean();
  } finally {
    delay.resolve();
  }
});

test("automation and webhook edit drafts survive remote revision conflicts", async ({
  page,
  browser,
  server,
}) => {
  const auth = await login(page, server);
  const seeded = await seedMoveTrigger(auth, page.request);
  const other = await browser.newContext();
  try {
    const session = await signInOwner(other.request, server.origin);
    const headers = {
      Origin: server.origin,
      "x-owlspace-csrf": session.csrf_token,
    };
    const hookList = `${auth.root}/webhooks`;
    const url = "https://workspace.example.test/concurrent";
    const hook = await json<Schema<"OutboundWebhook">>(
      await page.request.post(hookList, {
        headers: auth.headers,
        data: {
          url,
          signing_secret: Buffer.alloc(32, 58).toString("base64url"),
          event_types: ["card.created"],
          enabled: false,
        } satisfies Schema<"CreateOutboundWebhook">,
      }),
      201,
    );
    const hookResource = `${hookList}/${hook.id}`;
    const clean = await watchPage(
      page,
      [seeded.resource, hookResource].map((resource) => ({
        path: new URL(resource).pathname,
        status: 409,
      })),
    );
    const backgroundRead = async (list: string) => {
      const fetched = page.waitForResponse(
        (r) => r.url() === list && r.request().method() === "GET" && r.ok(),
      );
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      return fetched;
    };
    const save = async (
      dialog: ReturnType<Page["getByRole"]>,
      label: string,
      resource: string,
      revision: number,
      status: number,
    ) => {
      const write = page.waitForResponse(
        (r) => r.url() === resource && r.request().method() === "PATCH",
      );
      await dialog.getByRole("button", { name: label, exact: true }).click();
      const response = await write;
      expect(response.status()).toBe(status);
      expect(response.request().postDataJSON()).toMatchObject({
        expected_revision: revision,
      });
    };

    await page.goto(`${auth.base}/automation?show=triggers`);
    await page.getByRole("button", { name: "Edit", exact: true }).click();
    const editor = page.getByRole("dialog", { name: "Edit event trigger" });
    await editor
      .getByLabel("Name", { exact: true })
      .fill("My unsaved trigger name");
    const remoteTrigger = await json<Schema<"AutomationRevision">>(
      await other.request.patch(seeded.resource, {
        headers: { ...headers, "Idempotency-Key": randomUUID() },
        data: {
          ...seeded.fields,
          name: "Remotely edited trigger",
          expected_revision: seeded.trigger.revision,
        },
      }),
    );
    await backgroundRead(seeded.list);
    await expect(
      page.getByText("Remotely edited trigger", { exact: true }),
    ).toBeVisible();
    await save(
      editor,
      "Save changes",
      seeded.resource,
      seeded.trigger.revision,
      409,
    );
    await expect(editor.getByRole("alert")).toContainText(
      "Your draft is still here",
    );
    await expect(
      editor.getByText("Remotely edited trigger", { exact: true }),
    ).toBeVisible();
    await expect(editor.getByLabel("Name", { exact: true })).toHaveValue(
      "My unsaved trigger name",
    );
    await expect(
      editor.getByRole("button", { name: "Save changes", exact: true }),
    ).toBeDisabled();
    await editor.getByRole("button", { name: "Use latest revision" }).click();
    await save(
      editor,
      "Save changes",
      seeded.resource,
      remoteTrigger.revision,
      200,
    );
    await expect(editor).toHaveCount(0);
    await expect(
      page.getByText("My unsaved trigger name", { exact: true }),
    ).toBeVisible();

    await page.goto(`${auth.base}/webhooks`);
    await page
      .getByRole("button", { name: "Edit webhook", exact: true })
      .click();
    const webhook = page.getByRole("dialog", { name: "Edit webhook" });
    const moved = webhook.getByRole("checkbox", {
      name: "card.moved",
      exact: true,
    });
    await moved.check();
    const newKey = Buffer.alloc(32, 105).toString("base64url");
    await webhook.getByLabel("Replace signing secret").fill(newKey);
    const remoteHook = await json<Schema<"OutboundWebhook">>(
      await other.request.patch(hookResource, {
        headers,
        data: {
          event_types: ["card.commented"],
          expected_revision: hook.revision,
        } satisfies Schema<"UpdateOutboundWebhook">,
      }),
    );
    await backgroundRead(hookList);
    await expect(
      page.locator(".collab-item").filter({ hasText: url }),
    ).toContainText("card.commented");
    await save(webhook, "Save webhook", hookResource, hook.revision, 409);
    await expect(webhook.getByRole("alert")).toContainText(
      "Your draft is still here",
    );
    await expect(
      webhook.locator("dd", { hasText: "card.commented" }),
    ).toBeVisible();
    await expect(moved).toBeChecked();
    await expect(webhook.getByLabel("Replace signing secret")).toHaveValue("");
    await assertSecretNotStored(page, newKey);
    await expect(
      webhook.getByRole("button", { name: "Save webhook", exact: true }),
    ).toBeDisabled();
    await webhook.getByRole("button", { name: "Use latest revision" }).click();
    await save(webhook, "Save webhook", hookResource, remoteHook.revision, 200);
    await expect(webhook).toHaveCount(0);
    const settled = await json<Schema<"OutboundWebhooksResponse">>(
      await page.request.get(hookList),
    );
    expect(settled.webhooks[0]?.event_types).toEqual([
      "card.created",
      "card.moved",
    ]);
    await clean();
  } finally {
    await other.close();
  }
});

test("a Space File delete confirmation cannot delete a later publication", async ({
  page,
  browser,
  server,
}) => {
  const auth = await login(page, server);
  const other = await browser.newContext();
  try {
    await registerPeer(auth, page.request, other.request);
    const canonical = "research/revision-race.txt";
    const byPath = `${auth.root}/space-files/by-path?path=${encodeURIComponent(canonical)}`;
    const clean = await watchPage(page, [
      { path: new URL(byPath).pathname, status: 404 },
    ]);
    await page.goto(`${auth.base}/files`);
    await page
      .getByRole("button", { name: "Upload file", exact: true })
      .click();
    const upload = page.getByRole("dialog", { name: "Upload Space File" });
    await upload.getByLabel("Workspace-relative path").fill(canonical);
    await upload.getByLabel("File", { exact: true }).setInputFiles(artifact);
    await upload.getByRole("button", { name: "Publish file" }).click();
    const row = page.getByRole("listitem").filter({ hasText: canonical });
    await expect(row).toContainText("Revision 1");
    await row.getByRole("button", { name: "File details" }).click();
    const initial = await json<Schema<"SpaceFileDetails">>(
      await page.request.get(byPath),
    );
    await row.getByRole("button", { name: "Delete path", exact: true }).click();
    const confirm = page.getByRole("dialog", { name: "Delete Space File" });
    await expect(confirm).toContainText("revision 1");
    const publisher = await other.newPage();
    await publisher.goto(`${auth.base}/files`);
    const remoteRow = publisher
      .getByRole("listitem")
      .filter({ hasText: canonical });
    await remoteRow.getByRole("button", { name: "File details" }).click();
    await remoteRow.getByRole("button", { name: "Upload new version" }).click();
    const version = publisher.getByRole("dialog", {
      name: "Upload new version",
    });
    await version.getByLabel("File", { exact: true }).setInputFiles({
      ...artifact,
      buffer: Buffer.from("Published by another member.\n"),
    });
    await version.getByRole("button", { name: "Publish file" }).click();
    await expect(remoteRow).toContainText("Revision 2");
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(confirm.getByRole("alert")).toContainText(
      "Close this dialog and reopen",
    );
    await expect(
      confirm.getByRole("button", { name: "Delete path", exact: true }),
    ).toBeDisabled();
    await expect(confirm).toContainText("revision 1");
    const retained = await json<Schema<"SpaceFileDetails">>(
      await page.request.get(byPath),
    );
    expect(retained.revision).toBe(2);
    expect(retained.current_version?.version_id).not.toBe(
      initial.current_version?.version_id,
    );
    await confirm.getByRole("button", { name: "Close dialog" }).click();
    await row.getByRole("button", { name: "Delete path", exact: true }).click();
    await expect(confirm).toContainText("revision 2");
    await expect(
      confirm.getByRole("button", { name: "Delete path", exact: true }),
    ).toBeEnabled();
    await clean();
  } finally {
    await other.close();
  }
});

test("reopening a revoked private Channel never renders cached history", async ({
  page,
  browser,
  server,
}) => {
  const auth = await login(page, server);
  const other = await browser.newContext({ viewport: page.viewportSize() });
  try {
    const member = await registerPeer(auth, page.request, other.request);
    await page.goto(`${auth.base}/channels`);
    const channel = await newChannel(page, "private-archive", "private");
    const list = `${auth.root}/channels`;
    const resource = `${list}/${channel}`;
    const grant = `${resource}/members/human/${member}`;
    expect(
      (
        await page.request.put(grant, {
          headers: auth.headers,
          data: { role: "member" },
        })
      ).ok(),
    ).toBe(true);
    const text = "Restricted archive note";
    await json(
      await page.request.post(`${resource}/messages`, {
        headers: auth.headers,
        data: { expected_thread_epoch: 1, body: text },
      }),
      201,
    );
    const reader = await other.newPage();
    const hints: string[] = [];
    reader.on("websocket", (socket) => {
      socket.on("framereceived", ({ payload }) => {
        if (typeof payload === "string") hints.push(payload);
      });
    });
    const clean = await watchPage(reader, [
      { path: new URL(resource).pathname, status: 404 },
    ]);
    await reader.goto(`${auth.base}/channels/${channel}`);
    await expect(reader.getByText(text, { exact: true })).toBeVisible();
    const drawer = reader.getByRole("button", { name: "Open navigation menu" });
    if (await drawer.isVisible()) await drawer.click();
    await reader
      .getByRole("navigation", { name: "Workspace navigation" })
      .getByRole("link", { name: "Files", exact: true })
      .click();
    await expect(
      reader.getByRole("heading", { name: "Files", exact: true }),
    ).toBeVisible();
    await expect(reader.getByText(text, { exact: true })).toHaveCount(0);
    // The existing Workspace socket remains open across SPA navigation.
    hints.length = 0;
    const denied = Promise.withResolvers<void>();
    await reader.route(resource, async (route) => {
      await denied.promise;
      await route.continue();
    });
    try {
      expect(
        (await page.request.delete(grant, { headers: auth.headers })).status(),
      ).toBe(204);
      await expect
        .poll(() => hints)
        .toContain(JSON.stringify({ scope: "channels" }));
      await reader.evaluate((secret) => {
        new MutationObserver((records) => {
          if (
            records.some(
              (record) =>
                (record.type === "characterData" &&
                  record.target.textContent?.includes(secret)) ||
                Array.from(record.addedNodes).some((node) =>
                  node.textContent?.includes(secret),
                ),
            )
          )
            document.documentElement.dataset.staleHistory = "true";
        }).observe(document.body, {
          subtree: true,
          childList: true,
          characterData: true,
        });
      }, text);
      const attempted = reader.waitForRequest(resource);
      await reader.goBack();
      await attempted;
      await expect(
        reader.getByText("Loading discussion", { exact: true }),
      ).toBeAttached();
      await expect(reader.getByText(text, { exact: true })).toHaveCount(0);
      const response = reader.waitForResponse(resource);
      denied.resolve();
      expect((await response).status()).toBe(404);
      await expect(
        reader.getByRole("heading", { name: "Discussion unavailable" }),
      ).toBeVisible();
      await expect(reader.getByText(text, { exact: true })).toHaveCount(0);
      await expect(reader.locator("html[data-stale-history]")).toHaveCount(0);
      await clean();
    } finally {
      denied.resolve();
    }
  } finally {
    await other.close();
  }
});
