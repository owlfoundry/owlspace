import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, createElement as h, useState } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { lifecycleHarness } from "./lifecycle-harness.mjs";
import { createTestDom } from "./test-dom.mjs";

const oid = "0194f320-0001-7000-8000-000000000000";
const wid = "0194f320-0002-7000-8000-000000000000";
const mid = "0194f320-0003-7000-8000-000000000000";
const cloudId = "0194f320-0004-7000-8000-000000000000";

const workspace = {
  workspace_id: wid,
  name: "Studio",
  lifecycle: "active",
  effective_role: "admin",
  default_access: "write",
  is_default: true,
};
const archivedWorkspace = {
  workspace_id: "0194f320-0009-7000-8000-000000000000",
  name: "Legacy Archive",
  lifecycle: "archived",
  effective_role: "admin",
  default_access: "read",
  is_default: false,
};
const org = {
  organization_id: oid,
  name: "OwlFoundry",
  role: "owner",
  workspaces: [workspace, archivedWorkspace],
};

async function createSurfaceHarness(t) {
  const { vite } = await lifecycleHarness(t);
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity, retry: false } },
  });
  t.after(() => client.clear());
  const load = (path) => vite.ssrLoadModule(`/src/${path}`);
  const render = (element, path = "/") =>
    renderToStaticMarkup(
      h(
        QueryClientProvider,
        { client },
        h(MemoryRouter, { initialEntries: [path] }, element),
      ),
    );
  return { client, load, render };
}

test("PageShell enforces 3-tier widths and SettingsNav groups workspace advanced items", async (t) => {
  const { load, render } = await createSurfaceHarness(t);
  const { PageShell, SettingsPage, ListPage, CanvasPage } = await load(
    "components/layout/PageLayout.tsx",
  );
  const { settingsPageWidth, advancedWorkspacePages } =
    await load("shell/settings.ts");
  const { SettingsNav } = await load("shell/SettingsNav.tsx");
  const { resolveSettings } = await load("routes.ts");

  assert.match(
    render(h(PageShell, { width: "narrow" }, "Body")),
    /data-page-width="narrow"/,
  );
  assert.match(
    render(h(SettingsPage, null, "Form")),
    /data-page-width="narrow"/,
  );
  assert.match(
    render(h(ListPage, null, "Directory")),
    /data-page-width="fluid"/,
  );
  assert.match(render(h(CanvasPage, null, "Board")), /data-page-width="fluid"/);

  assert.equal(settingsPageWidth("workspace", "general"), "narrow");
  assert.equal(settingsPageWidth("workspace", "webhooks"), "narrow");
  assert.equal(settingsPageWidth("workspace", "limits"), "narrow");
  assert.equal(settingsPageWidth("workspace", "members"), "standard");
  assert.equal(settingsPageWidth("workspace", "connectors"), "standard");
  assert.equal(settingsPageWidth("organization", "general"), "narrow");
  assert.equal(settingsPageWidth("organization", "machines"), "standard");

  assert.deepEqual(
    [...advancedWorkspacePages],
    ["dispatch-groups", "webhooks", "limits"],
  );

  const generalTarget = resolveSettings(
    `/${wid}/settings/general`,
    "",
    "single_organization",
    [org],
  ).target;
  const navGeneral = render(
    h(SettingsNav, {
      target: generalTarget,
      tenancy: "single_organization",
      state: null,
      close() {},
    }),
    `/${wid}/settings/general`,
  );
  assert.match(navGeneral, /class="settings-nav-advanced"/);
  assert.doesNotMatch(
    navGeneral,
    /<details class="settings-nav-advanced" open/,
  );
  assert.match(navGeneral, /Agent Guidelines/);

  const webhooksTarget = resolveSettings(
    `/${wid}/settings/webhooks`,
    "",
    "single_organization",
    [org],
  ).target;
  const navWebhooks = render(
    h(SettingsNav, {
      target: webhooksTarget,
      tenancy: "single_organization",
      state: null,
      close() {},
    }),
    `/${wid}/settings/webhooks`,
  );
  assert.match(navWebhooks, /<details class="settings-nav-advanced" open/);
});

test("Workspace Webhooks pairs organization inheritance with workspace-specific empty copy", async (t) => {
  const { client, load, render } = await createSurfaceHarness(t);
  const { Webhooks } = await load("pages/Webhooks.tsx");
  const { hookKey } = await load("pages/webhooks/model.ts");
  const { workspaceKey } = await load("api/workspace.ts");

  const scope = { org: oid, workspace: wid };
  client.setQueryData(hookKey(scope), {
    webhooks: [],
    event_types: ["card.created"],
  });
  client.setQueryData(workspaceKey(scope, "webhooks", "inheritance"), {
    inherit_org_webhooks: true,
  });

  const html = render(
    h(Webhooks, {
      org,
      workspace,
      tenancy: "single_organization",
    }),
    `/${wid}/settings/webhooks`,
  );
  assert.match(html, /\bwebhook-inheritance\b/);
  assert.match(html, /Inherit Organization webhooks/);
  assert.match(html, /No workspace-specific webhooks yet/);
});

test("Workspace Connectors surfaces Organization Composio readiness even when workspace list is empty", async (t) => {
  const { client, load, render } = await createSurfaceHarness(t);
  const { Connectors } = await load("pages/Connectors.tsx");
  const { connectorListOptions, composioConfigOptions } =
    await load("api/connectors.ts");

  client.setQueryData(
    connectorListOptions({ org: oid, workspace: wid, scope: "workspace" })
      .queryKey,
    { connectors: [] },
  );
  client.setQueryData(composioConfigOptions(oid).queryKey, {
    configured: false,
    configuration_revision: null,
  });

  const unconfiguredHtml = render(
    h(Connectors, {
      account: "alex",
      org,
      workspace,
      scope: "workspace",
      tenancy: "single_organization",
    }),
    `/${wid}/settings/connectors`,
  );
  assert.match(unconfiguredHtml, /Composio Cloud/);
  assert.match(unconfiguredHtml, /Not configured/);
  assert.match(
    unconfiguredHtml,
    /href="\/organization\/settings\/connectors"[^>]*>Configure key/,
  );

  client.setQueryData(composioConfigOptions(oid).queryKey, {
    configured: true,
    configuration_revision: 3,
  });
  const configuredHtml = render(
    h(Connectors, {
      account: "alex",
      org,
      workspace,
      scope: "workspace",
      tenancy: "single_organization",
    }),
    `/${wid}/settings/connectors`,
  );
  assert.match(configuredHtml, /Composio Cloud/);
  assert.match(configuredHtml, /Configured/);
  assert.match(
    configuredHtml,
    /href="\/organization\/settings\/connectors"[^>]*>Organization settings/,
  );
});

test("Files renders standard underline scope tabs instead of capsule buttons", async (t) => {
  const { client, load, render } = await createSurfaceHarness(t);
  const { Files } = await load("pages/Files.tsx");

  client.setQueryData(["capabilities"], {
    tenancy_mode: "single_organization",
    space_files_enabled: true,
    surfaces: [],
  });

  const html = render(
    h(Files, {
      org,
      workspace,
      tenancy: "single_organization",
      account: "alex",
    }),
    `/${wid}/files`,
  );
  assert.match(html, /role="tablist"/);
  assert.match(html, /class="[^"]*\bsurface-tabs\b[^"]*"/);
  const tabs = Array.from(
    html.matchAll(/role="tab"[^>]*>([^<]+)<\/button>/g),
    ([, label]) => label,
  );
  assert.deepEqual(tabs, [
    "Workspace",
    "Organization",
    "Personal",
    "Chat Files",
  ]);
});

test("AgentsPage renders single truthful status badge and offline queue CTA without 3-pill jargon", async (t) => {
  const { client, load, render } = await createSurfaceHarness(t);
  const { AgentsPage } = await load("pages/Fleet.tsx");
  const { WorkspaceProjection } = await load("shell/WorkspaceProjection.ts");
  const { cloudConnectionsOptions } = await load("pages/cloud/Connections.tsx");

  client.setQueryData(cloudConnectionsOptions(oid).queryKey, []);
  client.setQueryData(["workspace", oid, wid, "dms"], []);

  const localMachine = {
    machine_id: mid,
    name: "Studio MacBook",
    kind: "local_daemon",
    owned_by_me: true,
    credential_active: true,
  };
  const agents = [
    {
      agent_id: "0194f320-0011-7000-8000-000000000000",
      name: "Builder",
      presence: "online",
      credential_active: true,
      dm_eligible: true,
      response_eligible: true,
      dispatch_eligible: true,
      delivery_purposes: ["attention"],
      owner_can_write: true,
    },
    {
      agent_id: "0194f320-0012-7000-8000-000000000000",
      name: "Reviewer",
      presence: "offline",
      credential_active: true,
      dm_eligible: true,
      response_eligible: true,
      dispatch_eligible: false,
      delivery_purposes: ["attention"],
      owner_can_write: true,
    },
    {
      agent_id: "0194f320-0013-7000-8000-000000000000",
      name: "Broken Runner",
      presence: "offline",
      credential_active: false,
      dm_eligible: false,
      response_eligible: false,
      dispatch_eligible: false,
      delivery_purposes: [],
      owner_can_write: true,
    },
    {
      agent_id: "0194f320-0014-7000-8000-000000000000",
      name: "No Read Bot",
      presence: "online",
      credential_active: true,
      dm_eligible: false,
      response_eligible: false,
      dispatch_eligible: false,
      delivery_purposes: ["attention"],
      owner_can_write: true,
    },
  ];
  const people = {
    members: [],
    agents,
    fleet: [{ machine: localMachine, agents, pending: false, error: null }],
    fleetPending: false,
    fleetError: null,
  };

  const html = render(
    h(
      WorkspaceProjection,
      {
        value: {
          people,
          interruptedAt: 0,
          channels: { data: [], isPending: false, error: null },
        },
      },
      h(AgentsPage, {
        org,
        workspace,
        tenancy: "single_organization",
        account: "alex",
      }),
    ),
    `/${wid}/agents`,
  );

  assert.match(html, /class="agent-directory-toolbar"/);
  assert.match(html, /Online/);
  assert.match(html, /Offline/);
  assert.match(html, /Needs setup/);
  assert.match(html, /Direct messages unavailable/);
  assert.match(html, /Message · Queues until online/);
  assert.doesNotMatch(html, /<div class="agent-message"><\/div>/);
  assert.doesNotMatch(html, /Credential active/);
  assert.doesNotMatch(html, /Attention ready/);
});

test("MachinesPage renders flat unified directory filter and All workspaces cloud scope checkbox", async (t) => {
  const { client, load, render } = await createSurfaceHarness(t);
  const { MachinesPage } = await load("pages/Machines.tsx");
  const { cloudConnectionsOptions } = await load("pages/cloud/Connections.tsx");
  const { workspaceMachineOptions } = await load("api/projects.ts");

  client.setQueryData(
    ["organization-machines", oid, true, "alex"],
    [
      {
        machine_id: mid,
        name: "Workstation",
        kind: "local_daemon",
        owned_by_me: true,
        credential_active: true,
        workspace_ids: [wid],
      },
    ],
  );
  client.setQueryData(cloudConnectionsOptions(oid).queryKey, [
    {
      machine_id: cloudId,
      name: "Hosted Runtime",
      provider_kind: "a13n_service",
      base_url: "https://runtime.example.test",
      owner_account_id: "alex",
      api_key_configured: true,
      workspace_scope: "all_workspaces",
      workspace_ids: [wid],
    },
  ]);
  for (const ws of org.workspaces) {
    client.setQueryData(
      workspaceMachineOptions({ org: oid, workspace: ws.workspace_id })
        .queryKey,
      [{ machine_id: mid }, { machine_id: cloudId }],
    );
  }

  const listHtml = render(
    h(MachinesPage, {
      org,
      tenancy: "single_organization",
      account: "alex",
    }),
    `/organization/settings/machines`,
  );
  assert.match(listHtml, /Local devices/);
  assert.match(listHtml, /Cloud runtimes/);
  assert.match(listHtml, /Workstation/);
  assert.match(listHtml, /Hosted Runtime/);

  const detailHtml = render(
    h(MachinesPage, {
      org,
      tenancy: "single_organization",
      account: "alex",
    }),
    `/organization/settings/machines?machine=${cloudId}`,
  );
  assert.match(detailHtml, /aria-label="All workspaces"/);
  assert.match(detailHtml, /Active workspaces/);
  assert.match(detailHtml, /Archived workspaces/);
});

test("OrganizationStorageQuotas matches structural row and slot geometry across loading and populated states", async (t) => {
  const { client, load, render } = await createSurfaceHarness(t);
  const { OrganizationStorageQuotas } = await load(
    "pages/files/OrganizationStorageQuotas.tsx",
  );
  const { organizationUsageKey } = await load("api/files.ts");

  const cardSections = (html) =>
    Array.from(
      html.matchAll(
        /<section class="settings-card\b[\s\S]*?<\/section>(?=<section class="settings-card|<div class="toast")/g,
      ),
      ([block]) => block,
    );

  const loadingHtml = render(
    h(OrganizationStorageQuotas, { org, editable: true }),
  );
  assert.match(loadingHtml, /\bstorage-quotas-stack\b/);
  const loadingCards = cardSections(loadingHtml);
  assert.equal(loadingCards.length, 4);
  assert.match(loadingHtml, /Refresh usage/);
  // Card 1 renders the exact 4 SettingRow metrics + mono metric wrapper + meter placeholder during loading.
  assert.equal((loadingCards[0].match(/class="setting-row"/g) ?? []).length, 4);
  assert.equal(
    (loadingCards[0].match(/class="mono storage-metric-value"/g) ?? []).length,
    4,
  );
  assert.match(loadingCards[0], /class="storage-metric-cell"/);
  assert.match(loadingCards[0], /storage-meter--skeleton/);
  // Card 2 renders the exact SettingRow + quota-input-group + 3-button FormActions structure (matching 390px wrapping).
  assert.equal((loadingCards[1].match(/class="setting-row"/g) ?? []).length, 1);
  assert.match(loadingCards[1], /class="quota-input-group"/);
  assert.match(loadingCards[1], /class="form-actions"/);
  assert.match(loadingCards[1], /Disable uploads \(0 B\)/);
  assert.match(loadingCards[1], /Set unlimited/);
  assert.equal((loadingCards[1].match(/<button\b/g) ?? []).length, 4); // Select trigger + 3 FormActions buttons
  // Cards 3 and 4 wrap variable lists in .storage-collection-slot with 2-row placeholders and matching action controls.
  assert.match(loadingCards[2], /class="storage-collection-slot"/);
  assert.equal(
    (loadingCards[2].match(/class="row spread storage-usage-row"/g) ?? [])
      .length,
    2,
  );
  assert.match(loadingCards[3], /class="storage-collection-slot"/);
  assert.equal(
    (loadingCards[3].match(/class="row spread storage-usage-row"/g) ?? [])
      .length,
    2,
  );
  assert.equal((loadingCards[3].match(/Set quota/g) ?? []).length, 2);

  client.setQueryData(organizationUsageKey(oid), {
    space_files: { used: 1024 * 1024, reserved: 0, limit: 1073741824 },
    space_file_drives: {
      organization: { used: 512 * 1024, reserved: 0 },
      workspace: { used: 512 * 1024, reserved: 0 },
      personal: { used: 0, reserved: 0 },
      external_bytes: 0,
      default_personal_file_quota_bytes: 536870912,
      workspaces: [{ workspace_id: wid, used: 512 * 1024, reserved: 0 }],
      next_workspace_after: null,
      members: [],
      next_member_after: null,
    },
  });
  client.setQueryData(["org-members", oid], []);

  const readyHtml = render(
    h(OrganizationStorageQuotas, { org, editable: true }),
  );
  const readyCards = cardSections(readyHtml);
  assert.equal(readyCards.length, 4);
  assert.equal((readyCards[0].match(/class="setting-row"/g) ?? []).length, 4);
  assert.equal((readyCards[1].match(/class="setting-row"/g) ?? []).length, 1);
  assert.match(readyCards[1], /class="quota-input-group"/);
  assert.match(readyCards[1], /class="form-actions"/);
  assert.equal((readyCards[1].match(/<button\b/g) ?? []).length, 4);
  assert.match(readyCards[2], /class="storage-collection-slot"/);
  assert.match(readyCards[3], /class="storage-collection-slot"/);
  assert.match(readyHtml, /Refresh usage/);
  assert.match(readyHtml, /Disable uploads \(0 B\)/);
  assert.match(readyHtml, /Set unlimited/);
});

test("nested MachineInstructionsDialog inside an outer Dialog stops Esc cancel and backdrop click from bubbling to outer Agent drafts", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement },
    { dom },
  );
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity, retry: false } },
  });
  const { Dialog } = await vite.ssrLoadModule("/src/components/ui/Surface.tsx");
  const {
    InheritedMachineInstructionsSummary,
    SchedulingInstructions,
    schedulingInstructionsOptions,
  } = await vite.ssrLoadModule("/src/pages/fleet/Agents.tsx");

  const machinePath = { org: oid, workspace: wid, machine: mid };
  const agentPath = {
    ...machinePath,
    agent: "0194f320-0011-7000-8000-000000000000",
  };
  client.setQueryData(schedulingInstructionsOptions(machinePath).queryKey, {
    instructions: "Baseline machine rule",
  });
  client.setQueryData(schedulingInstructionsOptions(agentPath).queryKey, {
    instructions: "Initial agent rule",
  });

  const dialogs = () =>
    dom.findAll(dom.container, (el) => el.tagName === "DIALOG");
  const textareas = () =>
    dom.findAll(dom.container, (el) => el.tagName === "TEXTAREA");
  const findButton = (scope, predicate) =>
    dom.findAll(scope, (el) => el.tagName === "BUTTON" && predicate(el))[0];

  let outerCloseCount = 0;

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(
            MemoryRouter,
            null,
            h(
              Dialog,
              {
                kind: "agent-inspector",
                open: true,
                title: "Builder",
                dismissOnBackdrop: true,
                close: () => {
                  outerCloseCount += 1;
                },
              },
              h(InheritedMachineInstructionsSummary, {
                path: machinePath,
                machineName: "Studio MacBook",
                workspaceName: "Studio",
                editable: true,
              }),
              h(SchedulingInstructions, {
                path: agentPath,
                edit: true,
                floatingSaveBar: true,
              }),
            ),
          ),
        ),
      ),
    );

    assert.equal(dialogs().length, 1);

    // Dirty the outer Agent instructions editor inside the outer drawer dialog.
    const [agentTextarea] = textareas();
    await act(() =>
      dom.reactProps(agentTextarea).onChange({
        currentTarget: { value: "Unsaved outer agent draft" },
      }),
    );
    assert.equal(
      dom.reactProps(textareas()[0]).value,
      "Unsaved outer agent draft",
    );

    // Open MachineInstructionsDialog (nested inside the outer Dialog) and dirty its draft.
    const openBtn = findButton(
      dialogs()[0],
      (el) => el.textContent === "Edit machine instructions",
    );
    await act(() => dom.reactProps(openBtn).onClick());
    assert.equal(dialogs().length, 2);

    const innerDialog = dialogs()[1];
    const machineTextarea = dom.findAll(
      innerDialog,
      (el) => el.tagName === "TEXTAREA",
    )[0];
    await act(() =>
      dom.reactProps(machineTextarea).onChange({
        currentTarget: { value: "Edited machine baseline draft" },
      }),
    );

    // 1. Clicking × opens only the inner discard confirmation; Cancel keeps both drafts.
    const closeBtn = findButton(
      innerDialog,
      (el) => el.getAttribute("aria-label") === "Close dialog",
    );
    await act(() => dom.reactProps(closeBtn).onClick());
    assert.equal(dialogs().length, 3);
    assert.equal(outerCloseCount, 0);
    assert.match(dialogs()[2].textContent, /Discard changes/);

    const cancelBtn = findButton(
      dialogs()[2],
      (el) => el.textContent === "Cancel",
    );
    await act(() => dom.reactProps(cancelBtn).onClick());
    assert.equal(dialogs().length, 2);
    assert.equal(
      dom.reactProps(
        dom.findAll(dialogs()[1], (el) => el.tagName === "TEXTAREA")[0],
      ).value,
      "Edited machine baseline draft",
    );

    // 2. Backdrop click on the non-backdrop-dismissible inner dialog must not bubble to outer dismissOnBackdrop dialog.
    await act(() => {
      dialogs()[1].dispatchEvent({
        type: "click",
        bubbles: true,
        clientX: -24,
        clientY: -24,
      });
    });
    assert.equal(dialogs().length, 2);
    assert.equal(outerCloseCount, 0);

    // 3. Real DOM `cancel` event (Escape) on the inner dialog must NOT bubble via React synthetic onCancel to the outer drawer.
    await act(() => {
      dialogs()[1].dispatchEvent({
        type: "cancel",
        bubbles: false,
        cancelable: true,
      });
    });
    assert.equal(outerCloseCount, 0);
    assert.equal(dialogs().length, 3);

    const discardBtn = findButton(
      dialogs()[2],
      (el) => el.textContent === "Discard changes",
    );
    await act(() => dom.reactProps(discardBtn).onClick());
    assert.equal(dialogs().length, 1);
    assert.equal(outerCloseCount, 0);

    // Outer drawer remains open and outer Agent draft remains completely intact.
    assert.equal(
      dom.reactProps(textareas()[0]).value,
      "Unsaved outer agent draft",
    );
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("MachineInstructionsDialog blocks ×/Esc while PUT is pending and fences late stale-session callbacks", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement },
    { dom },
  );
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity, retry: false } },
  });
  const { MachineInstructionsDialog, schedulingInstructionsOptions } =
    await vite.ssrLoadModule("/src/pages/fleet/Agents.tsx");

  const machinePath = { org: oid, workspace: wid, machine: mid };
  client.setQueryData(schedulingInstructionsOptions(machinePath).queryKey, {
    instructions: "Initial baseline",
  });

  const puts = [];
  const saveInstructions = (_path, text) => {
    const deferred = Promise.withResolvers();
    puts.push({ text, ...deferred });
    return deferred.promise;
  };

  let setSessionExternally;
  const closedSessions = [];
  function Host() {
    const [sessionId, setSessionId] = useState(1);
    setSessionExternally = setSessionId;
    return sessionId !== null
      ? h(MachineInstructionsDialog, {
          editSessionId: sessionId,
          path: machinePath,
          saveInstructions,
          closeSession: (id) => {
            closedSessions.push(id);
            setSessionId((current) => (current === id ? null : current));
          },
        })
      : null;
  }

  const dialogs = () =>
    dom.findAll(dom.container, (el) => el.tagName === "DIALOG");
  const getTextarea = () =>
    dom.findAll(dialogs()[0], (el) => el.tagName === "TEXTAREA")[0];
  const getCloseBtn = () =>
    dom.findAll(
      dialogs()[0],
      (el) =>
        el.tagName === "BUTTON" &&
        el.getAttribute("aria-label") === "Close dialog",
    )[0];

  try {
    await act(() =>
      root.render(
        h(QueryClientProvider, { client }, h(MemoryRouter, null, h(Host))),
      ),
    );

    await act(() =>
      dom.reactProps(getTextarea()).onChange({
        currentTarget: { value: "Session 1 save payload" },
      }),
    );
    const form = dom.findAll(dialogs()[0], (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({ preventDefault() {} });
      await setImmediate();
    });
    assert.equal(puts.length, 1);
    assert.equal(puts[0].text, "Session 1 save payload");

    // While pending, × is disabled and Esc/onCancel cannot close or open discard dialog.
    assert.equal(getCloseBtn().disabled, true);
    await act(() => {
      dialogs()[0].dispatchEvent({
        type: "cancel",
        bubbles: false,
        cancelable: true,
      });
    });
    assert.equal(dialogs().length, 1);
    assert.deepEqual(closedSessions, []);

    // Switch Host to a fresh editSessionId (2) and enter a new draft while PUT #1 is still suspended.
    await act(() => setSessionExternally(2));
    assert.equal(getCloseBtn().disabled, false);
    await act(() =>
      dom.reactProps(getTextarea()).onChange({
        currentTarget: { value: "Session 2 fresh draft" },
      }),
    );

    // Late resolution of session 1's PUT must never close session 2 or overwrite its draft.
    await act(async () => {
      puts[0].resolve();
      await setImmediate();
    });
    assert.equal(dialogs().length, 1);
    assert.deepEqual(closedSessions, []);
    assert.equal(dom.reactProps(getTextarea()).value, "Session 2 fresh draft");
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("AddCloudMachine prefills provider names, preserves manual edits, collapses advanced settings, and uses fixed footer", async (t) => {
  const dom = createTestDom();
  const { vite, root } = await lifecycleHarness(
    t,
    { HTMLElement: dom.HTMLElement },
    { dom },
  );
  const client = new QueryClient({
    defaultOptions: { queries: { gcTime: Infinity, retry: false } },
  });
  const { AddMachine } = await vite.ssrLoadModule(
    "/src/pages/fleet/AddMachine.tsx",
  );
  const { useLocalEnrollment } = await vite.ssrLoadModule(
    "/src/pages/fleet/local-enrollment.ts",
  );

  function Host() {
    const enrollment = useLocalEnrollment("alex", oid);
    return h(AddMachine, {
      org,
      workspace,
      initial: "cloud",
      enrollment,
      machines: [],
      machinesReady: true,
      refresh: async () => {},
      close: () => {},
    });
  }

  const nameInput = () =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "name" || el.getAttribute("name") === "name"),
    )[0];
  const providerRadio = (index) =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "connection-provider" ||
          el.getAttribute("name") === "connection-provider"),
    )[index];
  const findButton = (predicate) =>
    dom.findAll(
      dom.container,
      (el) => el.tagName === "BUTTON" && predicate(el),
    )[0];

  try {
    await act(() =>
      root.render(
        h(QueryClientProvider, { client }, h(MemoryRouter, null, h(Host))),
      ),
    );

    // Fixed dialog footer with Connect submit button and Cancel button.
    const footers = dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "FOOTER" &&
        el.getAttribute("class")?.includes("dialog-footer"),
    );
    assert.equal(footers.length, 1);
    assert.match(footers[0].textContent, /Cancel.*Connect service/);

    // Default device name field uses Device name label and updates across provider switches.
    const nameLabelId = nameInput().getAttribute("aria-labelledby");
    const nameLabel = dom.findAll(
      dom.container,
      (el) => el.getAttribute("id") === nameLabelId,
    );
    assert.equal(nameLabel.length, 1);
    assert.equal(nameLabel[0].textContent, "Device name");
    assert.equal(dom.reactProps(nameInput()).value, "A13N Service");

    const advancedBtn = findButton((el) =>
      el.textContent.includes("Advanced (optional)"),
    );
    assert.equal(advancedBtn.getAttribute("aria-expanded"), "false");

    await act(() => dom.reactProps(providerRadio(1)).onChange());
    assert.equal(dom.reactProps(nameInput()).value, "Claude Managed Agents");

    await act(() => dom.reactProps(providerRadio(2)).onChange());
    assert.equal(dom.reactProps(nameInput()).value, "OpenAI Agents");

    // Manual edit is preserved when switching back.
    await act(() =>
      dom.reactProps(nameInput()).onChange({
        currentTarget: { value: "Team Prod Runner" },
      }),
    );
    assert.equal(dom.reactProps(nameInput()).value, "Team Prod Runner");
    await act(() => dom.reactProps(providerRadio(0)).onChange());
    assert.equal(dom.reactProps(nameInput()).value, "Team Prod Runner");

    // Segmented workspace scope toggles cleanly between Selected and All workspaces.
    const allWorkspacesTab = findButton(
      (el) =>
        el.getAttribute("role") === "radio" &&
        el.textContent === "All workspaces",
    );
    const selectedWorkspacesTab = findButton(
      (el) =>
        el.getAttribute("role") === "radio" &&
        el.textContent === "Selected workspaces",
    );
    assert.equal(selectedWorkspacesTab.getAttribute("aria-checked"), "true");
    assert.equal(
      dom.findAll(
        dom.container,
        (el) => el.getAttribute("class") === "workspace-scope-list",
      ).length,
      1,
    );

    await act(() => dom.reactProps(allWorkspacesTab).onClick());
    assert.equal(allWorkspacesTab.getAttribute("aria-checked"), "true");
    assert.equal(
      dom.findAll(
        dom.container,
        (el) => el.getAttribute("class") === "workspace-scope-list",
      ).length,
      0,
    );
  } finally {
    await act(() => root.unmount());
    client.clear();
  }
});

test("AddCloudMachine clears credentials, external scope, provider fields, and stale errors across provider switches while keeping manual name and workspace selection", async (t) => {
  const dom = createTestDom();
  const submitted = [];
  const secondWorkspace = {
    workspace_id: "0194f320-0002-7000-8000-000000000002",
    name: "Platform Core",
    lifecycle: "active",
    effective_role: "admin",
    default_access: "write",
    is_default: false,
  };
  const multiOrg = {
    ...org,
    workspaces: [workspace, secondWorkspace],
  };
  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const props = dom.reactProps(el);
          if (props?.value !== undefined)
            this.append(fieldName, String(props.value));
        }
      }
    }
  }
  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      fetch: async (request) => {
        const path = new globalThis.URL(request.url).pathname;
        if (path.endsWith("/auth/session")) {
          return globalThis.Response.json({
            account_id: "alex",
            csrf_token: "fixture-csrf",
            organizations: [multiOrg],
          });
        }
        assert.match(path, /\/cloud\/connections$/);
        const body = await request.json();
        submitted.push(body);
        return globalThis.Response.json({
          machine_id: cloudId,
          name: body.name,
          provider_kind: body.provider_kind,
          base_url: body.base_url ?? "",
          external_scope_id: body.external_scope_id ?? null,
          owner_account_id: "alex",
          api_key_configured: true,
          workspace_scope: body.workspace_scope,
          workspace_ids: body.workspace_ids ?? [],
        });
      },
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AddMachine } = await vite.ssrLoadModule(
    "/src/pages/fleet/AddMachine.tsx",
  );
  const { useLocalEnrollment } = await vite.ssrLoadModule(
    "/src/pages/fleet/local-enrollment.ts",
  );

  function Host() {
    const enrollment = useLocalEnrollment("alex", oid);
    return h(AddMachine, {
      org: multiOrg,
      workspace,
      initial: "cloud",
      enrollment,
      machines: [],
      machinesReady: true,
      refresh: async () => {},
      close: () => {},
    });
  }

  const inputByName = (name) =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === name || el.getAttribute("name") === name),
    )[0];
  const providerRadio = (index) =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === "connection-provider" ||
          el.getAttribute("name") === "connection-provider"),
    )[index];
  const workspaceCheckboxes = () =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.type === "checkbox" || el.getAttribute("type") === "checkbox"),
    );
  const findButton = (predicate) =>
    dom.findAll(
      dom.container,
      (el) => el.tagName === "BUTTON" && predicate(el),
    )[0];
  const errorBox = () =>
    dom.findAll(dom.container, (el) => el.getAttribute("role") === "alert")[0];
  const submitForm = () =>
    act(async () => {
      const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await setImmediate();
    });

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(MemoryRouter, null, h(Host)),
        ),
      ),
    );

    // 1. In A13N: customize name, pick second workspace, enter fake base_url (invalid query to trigger error), fake api_key, and fake external_scope_id.
    await act(() =>
      dom.reactProps(inputByName("name")).onChange({
        currentTarget: { value: "Custom Cross-Provider Name" },
      }),
    );
    await act(() =>
      dom.reactProps(workspaceCheckboxes()[1]).onChange({
        currentTarget: { checked: true },
      }),
    );
    await act(() =>
      dom.reactProps(inputByName("base_url")).onChange({
        currentTarget: { value: "https://fake-a13n.test/service?bad=1" },
      }),
    );
    await act(() =>
      dom.reactProps(inputByName("api_key")).onChange({
        currentTarget: { value: "fake-a13n-key-001" },
      }),
    );
    await act(() =>
      dom
        .reactProps(
          findButton((el) => el.textContent.includes("Advanced (optional)")),
        )
        .onClick(),
    );
    await act(() =>
      dom.reactProps(inputByName("external_scope_id")).onChange({
        currentTarget: { value: "fake-a13n-scope-001" },
      }),
    );

    await submitForm();
    assert.ok(errorBox(), "invalid A13N URL should surface a validation error");
    assert.equal(submitted.length, 0);

    // 2. Switch to Anthropic: manual name and workspace selection stay; credentials, external scope, advanced disclosure, and stale error reset.
    await act(() => dom.reactProps(providerRadio(1)).onChange());
    assert.equal(
      dom.reactProps(inputByName("name")).value,
      "Custom Cross-Provider Name",
    );
    assert.equal(dom.reactProps(inputByName("api_key")).value, "");
    assert.equal(dom.reactProps(inputByName("external_scope_id")).value, "");
    assert.equal(
      findButton((el) =>
        el.textContent.includes("Advanced (optional)"),
      ).getAttribute("aria-expanded"),
      "false",
    );
    assert.equal(errorBox(), undefined);
    assert.deepEqual(
      workspaceCheckboxes().map((el) => dom.reactProps(el).checked),
      [true, true],
    );

    // 3. Enter fake Anthropic key, switch to OpenAI and back to A13N: provider-specific fields and keys stay clean.
    await act(() =>
      dom.reactProps(inputByName("api_key")).onChange({
        currentTarget: { value: "fake-anthropic-key-002" },
      }),
    );
    await act(() => dom.reactProps(providerRadio(2)).onChange());
    assert.equal(dom.reactProps(inputByName("api_key")).value, "");
    assert.equal(inputByName("external_scope_id"), undefined);

    await act(() => dom.reactProps(providerRadio(0)).onChange());
    assert.equal(dom.reactProps(inputByName("base_url")).value, "");
    assert.equal(dom.reactProps(inputByName("api_key")).value, "");
    assert.equal(dom.reactProps(inputByName("external_scope_id")).value, "");

    // 4. Populate A13N again, switch to Anthropic, fill ONLY fresh Anthropic fake key, and submit: payload must contain zero A13N fields.
    await act(() =>
      dom.reactProps(inputByName("base_url")).onChange({
        currentTarget: { value: "https://fake-a13n.test/service" },
      }),
    );
    await act(() =>
      dom.reactProps(inputByName("api_key")).onChange({
        currentTarget: { value: "fake-a13n-key-stale" },
      }),
    );
    await act(() =>
      dom.reactProps(inputByName("external_scope_id")).onChange({
        currentTarget: { value: "fake-a13n-scope-stale" },
      }),
    );

    await act(() => dom.reactProps(providerRadio(1)).onChange());
    await act(() =>
      dom.reactProps(inputByName("api_key")).onChange({
        currentTarget: { value: "fake-anthropic-key-final" },
      }),
    );
    await submitForm();

    assert.equal(submitted.length, 1);
    assert.deepEqual(submitted[0], {
      name: "Custom Cross-Provider Name",
      provider_kind: "anthropic_managed",
      api_key: "fake-anthropic-key-final",
      workspace_scope: "selected_workspaces",
      workspace_ids: [wid, secondWorkspace.workspace_id],
    });
    assert.equal("base_url" in submitted[0], false);
    assert.equal("external_scope_id" in submitted[0], false);
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("AddCloudMachine surfaces 503 submission errors in fixed dialog-alert on both submit click and Enter submit, and AddLocalMachine uses Close while waiting and Done once enrolled", async (t) => {
  const dom = createTestDom();
  let failPost = true;
  let failReceipt = true;
  let redeemedId = null;
  class TestFormData extends globalThis.FormData {
    constructor(form) {
      super();
      if (form) {
        for (const el of dom.findAll(
          form,
          (node) => node.tagName === "INPUT",
        )) {
          const fieldName = el.name || el.getAttribute("name");
          if (!fieldName) continue;
          const props = dom.reactProps(el);
          if (props?.value !== undefined)
            this.append(fieldName, String(props.value));
        }
      }
    }
  }
  const { vite, root } = await lifecycleHarness(
    t,
    {
      FormData: TestFormData,
      HTMLElement: dom.HTMLElement,
      fetch: async (request) => {
        const path = new globalThis.URL(request.url).pathname;
        if (path.endsWith("/auth/session")) {
          return globalThis.Response.json({
            account_id: "alex",
            csrf_token: "fixture-csrf",
            organizations: [org],
          });
        }
        if (path.endsWith("/capabilities")) {
          return globalThis.Response.json({
            auth_owlauth: false,
            cli_install: { source: "github", auto_upgrade: true },
          });
        }
        if (path.endsWith("/machine-enrollments")) {
          return globalThis.Response.json({
            setup_id: "0194f320-0099-7000-8000-000000000001",
            code: "owl_enr_test_close_done",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
          });
        }
        if (path.includes("/machine-enrollments/")) {
          if (failReceipt) {
            return new globalThis.Response("Service Unavailable", {
              status: 503,
            });
          }
          return globalThis.Response.json({
            setup_id: "0194f320-0099-7000-8000-000000000001",
            expires_at: new Date(Date.now() + 60_000).toISOString(),
            redeemed_machine_id: redeemedId,
          });
        }
        if (path.endsWith("/cloud/connections") && failPost) {
          return new globalThis.Response("Service Unavailable", {
            status: 503,
          });
        }
        return globalThis.Response.json({});
      },
    },
    { dom },
  );
  const { queryClient } = await vite.ssrLoadModule("/src/api/session.ts");
  const { AddMachine } = await vite.ssrLoadModule(
    "/src/pages/fleet/AddMachine.tsx",
  );
  const { useLocalEnrollment } = await vite.ssrLoadModule(
    "/src/pages/fleet/local-enrollment.ts",
  );

  function CloudHost() {
    const enrollment = useLocalEnrollment("alex", oid);
    return h(AddMachine, {
      org,
      workspace,
      initial: "cloud",
      enrollment,
      machines: [],
      machinesReady: true,
      refresh: async () => {},
      close: () => {},
    });
  }

  const inputByName = (name) =>
    dom.findAll(
      dom.container,
      (el) =>
        el.tagName === "INPUT" &&
        (el.name === name || el.getAttribute("name") === name),
    )[0];

  try {
    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(MemoryRouter, null, h(CloudHost)),
        ),
      ),
    );

    await act(() =>
      dom.reactProps(inputByName("base_url")).onChange({
        currentTarget: { value: "https://fake-a13n.test/service" },
      }),
    );
    await act(() =>
      dom.reactProps(inputByName("api_key")).onChange({
        currentTarget: { value: "fake-key-503" },
      }),
    );

    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await setImmediate();
    });

    // Error must appear inside fixed .dialog-alert (outside scrolling .dialog-content) with role="alert".
    const alertSlots = dom.findAll(
      dom.container,
      (el) => el.getAttribute("class") === "dialog-alert",
    );
    assert.equal(alertSlots.length, 1);
    const alertInSlot = dom.findAll(
      alertSlots[0],
      (el) => el.getAttribute("role") === "alert",
    );
    assert.equal(alertInSlot.length, 1);
    const contentDiv = dom.findAll(
      dom.container,
      (el) => el.getAttribute("class") === "dialog-content",
    )[0];
    assert.equal(
      dom.findAll(contentDiv, (el) => el.getAttribute("role") === "alert")
        .length,
      0,
    );

    // Local device dialog: shows Close while waiting and Done after a device is enrolled.
    let setMachinesExternal;
    function LocalHost() {
      const enrollment = useLocalEnrollment("alex", oid);
      const [machines, setMachines] = useState([]);
      setMachinesExternal = setMachines;
      return h(AddMachine, {
        org,
        workspace,
        initial: "local",
        enrollment,
        machines,
        machinesReady: true,
        refresh: async () => {},
        close: () => {},
      });
    }

    await act(() =>
      root.render(
        h(
          QueryClientProvider,
          { client: queryClient },
          h(MemoryRouter, null, h(LocalHost)),
        ),
      ),
    );
    const footerButtons = () => {
      const footer = dom.findAll(
        dom.container,
        (el) =>
          el.tagName === "FOOTER" &&
          el.getAttribute("class") === "dialog-footer",
      )[0];
      return dom.findAll(footer, (el) => el.tagName === "BUTTON");
    };
    assert.ok(
      footerButtons().some((el) => el.textContent === "Close"),
      "waiting/pre-enroll footer button must say Close, not Done",
    );
    assert.equal(
      footerButtons().some((el) => el.textContent === "Done"),
      false,
    );

    // Register -> waiting state still says Close, manual Refresh failure surfaces role="alert" in fixed dialog-alert.
    const regBtn = dom.findAll(
      dom.container,
      (el) => el.tagName === "BUTTON" && el.textContent === "Register device",
    )[0];
    await act(async () => {
      dom.reactProps(regBtn).onClick();
      await setImmediate();
    });
    assert.ok(footerButtons().some((el) => el.textContent === "Close"));
    const refreshBtn = footerButtons().find(
      (el) => el.textContent === "Refresh status",
    );
    assert.ok(refreshBtn);
    await act(async () => {
      dom.reactProps(refreshBtn).onClick();
      await setImmediate();
    });
    const localAlertSlot = dom.findAll(
      dom.container,
      (el) => el.getAttribute("class") === "dialog-alert",
    )[0];
    assert.ok(localAlertSlot);
    assert.equal(
      dom.findAll(localAlertSlot, (el) => el.getAttribute("role") === "alert")
        .length,
      1,
    );

    // Once a device is redeemed via the setup_id receipt, footer button switches to Done.
    failReceipt = false;
    redeemedId = mid;
    await act(async () => {
      setMachinesExternal([
        {
          id: mid,
          name: "Studio MacBook",
          attached: true,
          credentialActive: true,
          reported: true,
          runtimes: [
            { harness: "claude", availableChannels: ["headless-stream"] },
          ],
        },
      ]);
      dom.reactProps(refreshBtn).onClick();
      await setImmediate();
    });
    assert.ok(footerButtons().some((el) => el.textContent === "Done"));
    assert.equal(
      footerButtons().some((el) => el.textContent === "Close"),
      false,
    );
  } finally {
    await act(() => root.unmount());
    queryClient.clear();
  }
});

test("OperationForm renders inline ErrorState directly without an empty spacer node when idle", async (t) => {
  const dom = createTestDom();
  class TestFormData extends globalThis.FormData {
    constructor() {
      super();
    }
  }
  const { vite, root } = await lifecycleHarness(
    t,
    { FormData: TestFormData, HTMLElement: dom.HTMLElement },
    { dom },
  );
  const { OperationForm } = await vite.ssrLoadModule(
    "/src/components/ui/Operations.tsx",
  );

  try {
    await act(() =>
      root.render(
        h(
          OperationForm,
          {
            label: "Save changes",
            onSubmit: async () => {
              throw new Error("Inline form error");
            },
          },
          h("input", { name: "title", defaultValue: "Alpha" }),
        ),
      ),
    );

    const form = dom.findAll(dom.container, (el) => el.tagName === "FORM")[0];
    const elementChildren = () =>
      form.childNodes.filter((node) => node.nodeType === 1);
    // Only the field and .form-actions should be direct element children when there is no error.
    assert.equal(elementChildren().length, 2);
    assert.equal(elementChildren()[0].tagName, "INPUT");
    assert.match(
      elementChildren()[1].getAttribute("class") ?? "",
      /form-actions/,
    );

    await act(async () => {
      dom.reactProps(form).onSubmit({
        preventDefault() {},
        currentTarget: form,
      });
      await setImmediate();
    });

    assert.equal(elementChildren().length, 3);
    assert.equal(elementChildren()[1].getAttribute("role"), "alert");
    assert.match(elementChildren()[1].textContent, /Inline form error/);
  } finally {
    await act(() => root.unmount());
  }
});
