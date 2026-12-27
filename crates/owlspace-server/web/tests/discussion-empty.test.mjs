import assert from "node:assert/strict";
import { test } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

test("empty discussions offer only actions available for this kind and Workspace", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { Discussions } = await vite.ssrLoadModule(
    "/src/pages/Discussions.tsx",
  );
  const { api, queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { channelsOptions, channelPolicyOptions } = await vite.ssrLoadModule(
    "/src/api/discussions.ts",
  );
  t.after(() => queryClient.clear());
  const scope = { org: "design", workspace: "studio" };
  const list = channelsOptions(scope);
  const render = ({
    direct = false,
    reference,
    role = "viewer",
    suspended = false,
  } = {}) =>
    renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        createElement(
          MemoryRouter,
          {},
          createElement(Discussions, {
            org: { organization_id: scope.org, suspended },
            workspace: {
              workspace_id: scope.workspace,
              lifecycle: "active",
              effective_role: role,
            },
            tenancy: "single_organization",
            account: "alex",
            direct,
            reference,
          }),
        ),
      ),
    );

  assert.doesNotMatch(render(), /No channels to show/);
  queryClient.setQueryData(list.queryKey, [
    { id: "team", kind: "public", name: "team" },
  ]);
  assert.match(render(), /Workspace channels/);
  const dm = render({ direct: true });
  assert.match(dm, /No direct messages yet/);
  assert.match(dm, /Select a teammate or available Agent from the directory/);
  assert.doesNotMatch(
    render({ direct: true, suspended: true }),
    /Select a teammate or available Agent/,
  );
  assert.doesNotMatch(
    render({ direct: true, reference: "peer" }),
    /No direct messages yet/,
  );

  queryClient.setQueryData(list.queryKey, []);
  assert.match(render(), /No channels to show/);
  assert.doesNotMatch(
    render({ role: "member" }),
    /Create Channel|Create a channel/,
  );
  queryClient.setQueryData(channelPolicyOptions(scope).queryKey, {
    private: "members_and_admins",
  });
  assert.match(render({ role: "member" }), /Create Channel/);
  assert.doesNotMatch(render(), /Create Channel|Create a channel/);

  t.mock.method(api, "GET", () => ({
    response: new globalThis.Response(null, { status: 503 }),
  }));
  await assert.rejects(queryClient.fetchQuery({ ...list, staleTime: 0 }));
  const failed = render();
  assert.match(failed, /role="alert"/);
  assert.doesNotMatch(failed, /No channels to show/);
});
