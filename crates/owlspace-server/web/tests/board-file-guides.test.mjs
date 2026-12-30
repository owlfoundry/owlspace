import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

const scope = { org: "team", workspace: "studio" };
const workspace = {
  workspace_id: scope.workspace,
  lifecycle: "active",
  effective_role: "admin",
};
const org = {
  organization_id: scope.org,
  role: "owner",
  workspaces: [workspace],
};
const props = { org, workspace, tenancy: "single_organization" };

async function harness(t) {
  const { vite } = await lifecycleHarness(t);
  const client = new QueryClient();
  t.after(() => client.clear());
  const render = (page, input, url = "/") =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client },
        createElement(
          MemoryRouter,
          { initialEntries: [url] },
          createElement(page, input),
        ),
      ),
    );
  return { vite, client, render };
}

test("Board and Card guidance follows write access, confirmed emptiness and the current view", async (t) => {
  const { vite, client, render } = await harness(t);
  const { BoardList } = await vite.ssrLoadModule(
    "/src/pages/boards/BoardList.tsx",
  );
  const { WorkspaceCards } = await vite.ssrLoadModule(
    "/src/pages/boards/WorkspaceCardsList.tsx",
  );
  const { boardsOptions, cardListOptions, cardsOptions } =
    await vite.ssrLoadModule("/src/api/boards.ts");
  const { workspaceKey } = await vite.ssrLoadModule("/src/api/workspace.ts");
  const input = { props, scope, writable: true };
  assert.doesNotMatch(render(BoardList, input), /Create Board/);
  client.setQueryData(boardsOptions(scope).queryKey, []);
  const writer = render(BoardList, input);
  assert.match(
    writer,
    /No Boards yet.*Create Board.*Name your Board.*Add a Card/,
  );
  assert.doesNotMatch(writer, /colleague/);
  const reader = render(BoardList, { ...input, writable: false });
  assert.match(reader, /colleague/);
  assert.doesNotMatch(reader, /Create Board|Add a Card/);

  const defaults = workspaceKey(scope, "saved-view-default", "default", {
    boardId: null,
  });
  client.setQueryData(workspaceKey(scope, "saved-views", "list"), []);
  client.setQueryData(
    cardListOptions(scope, null, { view_id: "default" }).queryKey,
    [],
  );
  client.setQueryData(cardsOptions(scope).queryKey, []);
  assert.doesNotMatch(render(WorkspaceCards, input), /Browse Boards/);
  client.setQueryData(defaults, { source: "builtin", view_id: null });
  const cards = render(WorkspaceCards, { ...input, writable: false });
  assert.match(cards, /Active Cards from every Board.*Browse Boards/);
  assert.doesNotMatch(cards, /Create a Card/);
  assert.match(
    render(WorkspaceCards, input, "/?q=task"),
    /No cards match current filter.*Clear filters/,
  );
  client.setQueryData(defaults, { source: "personal", view_id: "mine" });
  assert.match(render(WorkspaceCards, input), /Clear filters/);
});

test("Space Files only explains uploads when enabled for the selected drive", async (t) => {
  const { vite, client, render } = await harness(t);
  const { SpaceFilesTab } = await vite.ssrLoadModule(
    "/src/pages/files/SpaceFilesTab.tsx",
  );
  const { spaceDriveQueryKey } = await vite.ssrLoadModule(
    "/src/api/space-files-model.ts",
  );
  const drive = { scope: "personal", org: scope.org };
  const input = { org, workspace, drive, writable: true };
  const empty = { pages: [{ paths: [] }], pageParams: [""] };
  client.setQueryData(spaceDriveQueryKey(drive), empty);
  assert.doesNotMatch(render(SpaceFilesTab, input), /No Personal files/);
  const personalUsage = { limit: 100, used: 0, reserved: 0 };
  assert.match(
    render(SpaceFilesTab, { ...input, personalUsage }),
    /private drive.*new version/,
  );
  assert.doesNotMatch(
    render(SpaceFilesTab, {
      ...input,
      personalUsage: { ...personalUsage, reserved: 100 },
    }),
    /Upload a file/,
  );
  const shared = { ...scope, scope: "workspace" };
  client.setQueryData(spaceDriveQueryKey(shared), empty);
  assert.doesNotMatch(
    render(SpaceFilesTab, { ...input, drive: shared, writable: false }),
    /Upload a file/,
  );
});
