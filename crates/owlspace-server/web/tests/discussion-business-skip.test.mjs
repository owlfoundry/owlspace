import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

test("business skip codes in the Browser JSON render as skipped in mentions and channel activity", async (t) => {
  const { vite } = await lifecycleHarness(t);
  {
    const { MentionDeliveries } = await vite.ssrLoadModule(
      "/src/components/MentionDelivery.tsx",
    );
    const { Timeline } = await vite.ssrLoadModule(
      "/src/pages/discussions/Timeline.tsx",
    );
    const { WorkspaceProjection } = await vite.ssrLoadModule(
      "/src/shell/WorkspaceProjection.ts",
    );
    const client = new QueryClient();
    const path = { org: "org", workspace: "studio", channel: "public" };
    const people = {
      accounts: [],
      agents: [{ agent_id: "test-agent", name: "Release Agent" }],
    };
    for (const [reason, label] of [
      ["business_skip_disabled", "Agent disabled"],
      ["business_skip_insufficient_capacity", "Insufficient capacity"],
      ["business_skip_capacity_contended", "Capacity in use"],
    ]) {
      const deliveries = JSON.parse(
        `[{"agent_id":"test-agent","status":"failed","reason":"${reason}"}]`,
      );
      const channel = JSON.parse(`{
        "id":"public","name":"Public","kind":"public","topic":"",
        "thread_epoch":1,"posting_policy":"all_members","members":[],
        "agent_activities":[{"agent_id":"test-agent","status":"failed",
          "delivery_id":"delivery","reason":"${reason}","retryable":false,
          "updated_at":"2026-01-01T00:00:00Z"}]
      }`);
      const mention = renderToStaticMarkup(
        createElement(MentionDeliveries, { deliveries, agents: people.agents }),
      );
      const timeline = renderToStaticMarkup(
        createElement(
          MemoryRouter,
          null,
          createElement(
            QueryClientProvider,
            { client },
            createElement(
              WorkspaceProjection,
              { value: { people, interruptedAt: 0 } },
              createElement(Timeline, {
                path,
                org: { organization_id: "org", name: "Test", workspaces: [] },
                channel,
                people,
                title: channel.name,
                account: "owner",
                workspace: "studio",
                workspaceWrite: true,
                workspaceAdmin: false,
                readOnly: true,
                unread: false,
                cardLink: () => "#",
                onError: assert.fail,
              }),
            ),
          ),
        ),
      );
      for (const markup of [mention, timeline]) {
        assert.match(markup, /Skipped/);
        assert.ok(markup.includes(label), reason);
        assert.doesNotMatch(markup, /Execution failed|>Failed</);
      }
    }
  }
});
