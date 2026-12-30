import { orgKey } from "../src/api/query-keys.ts";
import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createElement as h } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";

test("deployment notices preserve mandatory alerts and label each severity", async (t) => {
  const { vite } = await lifecycleHarness(t, {
    localStorage: {
      getItem: (key) => (/critical:2|hidden:1/.test(key) ? "dismissed" : null),
    },
  });
  const { Notices } = await vite.ssrLoadModule("/src/shell/AppShell.tsx");
  const display = renderToStaticMarkup(
    h(Notices, {
      openExternal() {},
      notices: [
        { notice_id: "info:1", severity: "unknown", message: "System update" },
        {
          notice_id: "warning:1",
          severity: "warning",
          message: "Maintenance",
          href: "/status",
        },
        {
          notice_id: "critical:2",
          severity: "critical",
          message: "Service degraded",
          href: "//foreign.test/",
          dismissible: false,
        },
        {
          notice_id: "hidden:1",
          severity: "info",
          message: "Previously dismissed",
          dismissible: true,
        },
        {
          notice_id: "hidden:2",
          severity: "info",
          message: "Revised announcement",
          dismissible: true,
        },
      ],
    }),
  );
  assert.match(
    display,
    /aria-label="Information"[^>]*deployment-notice--info[^]*System update/,
  );
  assert.match(
    display,
    /aria-label="Warning"[^>]*deployment-notice--warning[^]*Maintenance/,
  );
  assert.match(
    display,
    /aria-label="Critical"[^>]*deployment-notice--critical[^]*Service degraded/,
  );
  assert.match(display, /href="https:\/\/owlspace\.test\/status"/);
  assert.match(display, /Revised announcement/);
  assert.doesNotMatch(display, /foreign\.test|Previously dismissed/);
  assert.equal((display.match(/aria-label="Dismiss notice"/g) ?? []).length, 1);
});

test("a fixed owner sees active account actions and a separate suspended account recovery list", async (t) => {
  const { vite } = await lifecycleHarness(t);
  const { OrganizationMemberships } = await vite.ssrLoadModule(
    "/src/pages/Members.tsx",
  );
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity } },
  });
  t.after(() => client.clear());
  const org = { organization_id: "org", role: "owner", suspended: false };
  const session = { account_id: "owner" };
  const active = {
    account_id: "owner",
    display_name: "River",
    role: "owner",
    status: "active",
    revision: 1,
  };
  const disabled = {
    account_id: "member",
    display_name: "Harbor",
    role: "member",
    status: "disabled",
    revision: 2,
  };
  const cache = (status, items) =>
    client.setQueryData(
      orgKey("org", "account-directory", "list", { status }),
      {
        pages: [{ items, next_cursor: null }],
        pageParams: [""],
      },
    );
  const sameName = { ...disabled, status: "active", revision: 1 };
  cache("active", [
    active,
    { ...sameName, account_id: "active-harbor-1" },
    { ...sameName, account_id: "active-harbor-2" },
  ]);
  cache("disabled", [
    disabled,
    { ...disabled, account_id: "disabled-harbor-2" },
  ]);
  client.setQueryData(orgKey("org", "org-members", "list"), [active]);
  const render = (props) =>
    renderToStaticMarkup(
      h(
        QueryClientProvider,
        { client },
        h(
          MemoryRouter,
          null,
          h(OrganizationMemberships, {
            org,
            session,
            tenancy: "single_organization",
            passwordReset: false,
            ...props,
          }),
        ),
      ),
    );
  const display = render({});
  assert.match(
    display,
    /aria-label="Active accounts"[^]*River[^]*Sign out sessions[^]*>Suspend</,
  );
  assert.match(
    display,
    /aria-label="Suspended accounts"[^]*Harbor[^]*Restore access/,
  );
  const harborRows = [...display.matchAll(/<li\b[^>]*>[^]*?<\/li>/g)]
    .map(([row]) => row)
    .filter((row) => row.includes("Harbor"));
  assert.equal(harborRows.length, 4);
  for (const [row, account] of harborRows.entries()) {
    assert.match(account, /Harbor[^]*Member[^]*Account ID/);
    assert.equal(
      /<code dir="ltr">([^<]+)<\/code>/.exec(account)?.[1],
      ["active-harbor-1", "active-harbor-2", "member", "disabled-harbor-2"][
        row
      ],
    );
  }
  assert.doesNotMatch(display, /Create local account|Issue password reset/);
  for (const props of [
    { tenancy: "multi_organization" },
    { org: { ...org, role: "admin" } },
  ]) {
    assert.doesNotMatch(
      render(props),
      /Suspended accounts|Sign out sessions|Restore access|Harbor/,
    );
  }
  cache("disabled", []);
  assert.match(render({}), /No suspended accounts\./);
});
