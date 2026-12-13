import { randomUUID } from "node:crypto";
import { expect, test } from "./fixture";
import {
  assertSecretNotStored,
  owner,
  provision,
  screenshots,
  signIn,
  watchPage,
} from "./operations";
import type { Locator, Page } from "@playwright/test";
import type { components } from "../src/generated/browser-api";

async function createProject(page: Page, name: string) {
  await page.getByRole("button", { name: "New project", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Create Workspace project" });
  await dialog.getByLabel("Project name").fill(name);
  await dialog
    .getByRole("button", { name: "Create project", exact: true })
    .click();
  await expect(dialog).toHaveCount(0);
  await page
    .getByLabel("Workspace default project")
    .selectOption({ label: name });
}

async function confirm(page: Page, target: Locator, action: string) {
  await target.getByRole("button", { name: action, exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: action, exact: true }).click();
  await expect(dialog).toHaveCount(0);
}

test("real Machine and Agent provisioning, runtime, Groups and project paths", async ({
  page,
  server,
  request,
}, info) => {
  const { origin, basePath } = server;
  const check = await watchPage(page, [
    { path: "/api/browser/auth/session", status: 401 },
    { path: "/api/browser/setup", status: 404 },
  ]);
  await provision(request, origin);
  await page.goto(`${origin}${basePath}`);
  await signIn(page, "Sign in to OwlSpace");
  await expect(
    page.getByRole("heading", { name: "Workspace overview" }),
  ).toBeVisible();
  const sessionResponse = await page.request.get(
    `${origin}/api/browser/auth/session`,
  );
  expect(sessionResponse.status()).toBe(200);
  const session: components["schemas"]["SessionContext"] =
    await sessionResponse.json();
  const org = session.organizations[0];
  const workspace = org?.workspaces[0];
  if (!org || !workspace)
    throw new Error("Owner setup did not create Workspace access");
  const workspaceUrl = `${origin}${basePath}${workspace.workspace_id}`;
  await page.getByRole("link", { name: /Open Fleet setup/ }).click();
  await expect(page).toHaveURL(`${workspaceUrl}/fleet?setup=1`);
  const enrollment = page.getByRole("dialog", { name: "Enroll a Machine" });
  await enrollment.getByLabel("Confirm your password").fill(owner.password);
  await enrollment
    .getByRole("button", { name: "Generate enrollment token" })
    .click();
  const enrollmentReveal = page.getByRole("dialog", {
    name: "Machine enrollment token",
  });
  await expect(enrollmentReveal).toBeVisible();
  const enrollmentToken = await enrollmentReveal
    .getByLabel("One-time secret")
    .locator("code")
    .innerText();
  await assertSecretNotStored(page, enrollmentToken);
  await expect(enrollmentReveal.getByLabel("Terminal command")).toContainText(
    `owlspace enroll ${origin} --profile default`,
  );
  await expect(
    enrollmentReveal.getByLabel("Terminal command"),
  ).not.toContainText(enrollmentToken);
  await expect(enrollmentReveal).toContainText("--token-stdin");
  await expect(enrollmentReveal).toContainText("OS user");
  await enrollmentReveal.getByRole("button", { name: "Done" }).click();
  await expect(page.getByText(enrollmentToken, { exact: true })).toHaveCount(0);
  const machineId = randomUUID();
  const machineName = "Studio workstation";
  const redemption = await request.post(
    `${origin}/api/machine/enrollments/redeem`,
    {
      data: {
        code: enrollmentToken,
        organization_id: org.organization_id,
        machine_id: machineId,
        installation_id: randomUUID(),
        name: machineName,
      },
    },
  );
  expect(redemption.status()).toBe(201);
  const machineToken: string = (await redemption.json()).credential;
  const machineHeaders = { Authorization: `Bearer ${machineToken}` };
  await page.reload();
  const machine = page
    .locator(".fleet-machine")
    .filter({ has: page.getByRole("heading", { name: machineName }) });
  await expect(machine).toBeVisible();
  await expect(machine).toContainText("None attached");
  await machine.getByRole("button", { name: "Attach to Workspace" }).click();
  await expect(
    machine.getByRole("button", { name: "Detach Workspace" }),
  ).toBeVisible();

  await machine.getByRole("button", { name: "Register Agent" }).click();
  const agentName = "Release assistant";
  const registration = page.getByRole("dialog", { name: "Register Agent" });
  await registration.getByLabel("Agent name").fill(agentName);
  await registration.getByLabel("Write Workspace data").check();
  await registration.getByLabel("Confirm your password").fill(owner.password);
  const issued = page.waitForResponse(
    (response) =>
      response.request().method() === "POST" &&
      response.url().endsWith(`/machines/${machineId}/agents`),
  );
  await registration.getByRole("button", { name: "Register Agent" }).click();
  const issuedResponse = await issued;
  expect(issuedResponse.status()).toBe(201);
  const {
    agent_id: agentId,
    credential,
  }: components["schemas"]["AgentCredentialIssued"] =
    await issuedResponse.json();
  const agentReveal = page.getByRole("dialog", { name: "Agent credential" });
  await expect(
    agentReveal.getByLabel("One-time secret").locator("code"),
  ).toHaveText(credential);
  await expect(agentReveal.getByLabel("Terminal command")).toContainText(
    `owlspace integrate connect --profile default --workspace ${workspace.workspace_id} --agent ${agentId}`,
  );
  await expect(agentReveal.getByLabel("Terminal command")).not.toContainText(
    credential,
  );
  await assertSecretNotStored(page, credential);
  await agentReveal.getByRole("button", { name: "Done" }).click();
  await expect(page.getByText(credential, { exact: true })).toHaveCount(0);
  const observed = await request.put(`${origin}/api/machine/runtime-state`, {
    headers: machineHeaders,
    data: {
      harnesses: [
        {
          harness: "codex",
          version: "1.2.3",
          available_channels: ["app-server"],
        },
        {
          harness: "claude",
          version: "2.4",
          available_channels: ["headless-stream"],
        },
      ],
      agents: [
        {
          workspace_id: workspace.workspace_id,
          agent_id: agentId,
          effective: {
            harness: "codex",
            channel: "app-server",
            model: "observed-model",
            reasoning_effort: "low",
          },
          config_source: "local_override",
        },
      ],
    },
  });
  expect(observed.status()).toBe(204);
  const directories = await request.put(
    `${origin}/api/machine/project-directories`,
    {
      headers: machineHeaders,
      data: {
        directories: [
          { name: "Fieldnotes", path: "/home/operator/fieldnotes" },
          { name: "Sandbox", path: "/home/operator/sandbox" },
        ],
      },
    },
  );
  expect(directories.status()).toBe(204);
  await page.reload();
  await expect(machine.getByText("Codex", { exact: true })).toBeVisible();
  await expect(
    machine.getByText("headless-stream", { exact: true }),
  ).toBeVisible();
  await machine
    .getByRole("button", { name: `Show settings for ${agentName}` })
    .click();
  await expect(
    machine.getByText("Local override", { exact: true }),
  ).toBeVisible();
  await expect(
    machine.getByText("observed-model", { exact: true }),
  ).toBeVisible();
  await machine.getByLabel("Harness", { exact: true }).fill("claude");
  await machine.getByLabel("Channel", { exact: true }).fill("headless-stream");
  await machine.getByLabel("Model", { exact: true }).fill("desired-model");
  await machine.getByLabel("Reasoning effort", { exact: true }).fill("high");
  const changed = page.waitForResponse(
    (response) =>
      response.request().method() === "PUT" &&
      response.url().endsWith("/runtime-config"),
  );
  await machine.getByRole("button", { name: "Save desired runtime" }).click();
  expect((await changed).status()).toBe(204);
  await machine
    .getByLabel("Agent instructions")
    .fill("Run the release checks and report failures.");
  await machine.getByRole("button", { name: "Save instructions" }).click();
  await expect(
    machine.getByRole("button", { name: "Save instructions" }),
  ).toBeEnabled();
  await page.reload();
  await machine
    .getByRole("button", { name: `Show settings for ${agentName}` })
    .click();
  await expect(machine.getByLabel("Model", { exact: true })).toHaveValue(
    "desired-model",
  );
  await expect(
    machine.getByText("observed-model", { exact: true }),
  ).toBeVisible();
  await expect(machine.getByLabel("Agent instructions")).toHaveValue(
    "Run the release checks and report failures.",
  );
  await machine
    .getByRole("button", { name: "Machine instructions", exact: true })
    .click();
  await machine
    .getByLabel("Machine instructions")
    .fill("Use local credentials and the project directory.");
  await machine
    .getByRole("button", { name: "Save instructions", exact: true })
    .last()
    .click();
  await expect(
    machine
      .getByRole("button", { name: "Save instructions", exact: true })
      .last(),
  ).toBeEnabled();
  await machine
    .getByRole("button", { name: "Hide Machine instructions", exact: true })
    .click();

  const projects = page.getByRole("region", { name: "Local projects" });
  await createProject(page, "Fieldnotes");
  await expect(
    projects.getByText("Automatic match", { exact: true }),
  ).toBeVisible();
  await expect(projects.locator(".path-value")).toHaveText(
    "/home/operator/fieldnotes",
  );
  await projects
    .getByLabel(`Directory override for ${machineName}`)
    .selectOption("/home/operator/sandbox");
  await expect(
    projects.getByText("Explicit mapping", { exact: true }),
  ).toBeVisible();
  await expect(projects.locator(".path-value")).toHaveText(
    "/home/operator/sandbox",
  );
  await createProject(page, "New idea");
  await expect(
    projects.getByText("Greenfield fallback", { exact: true }),
  ).toBeVisible();
  await projects
    .getByLabel("Workspace default project")
    .selectOption({ label: "Fieldnotes" });
  await expect(
    projects.getByText("Explicit mapping", { exact: true }),
  ).toBeVisible();

  await page.getByRole("button", { name: "Create Group", exact: true }).click();
  const groupDialog = page.getByRole("dialog", { name: "Create Group" });
  await groupDialog.getByLabel("Group name").fill("Release operators");
  await groupDialog.getByRole("button", { name: "Create Group" }).click();
  const group = page
    .getByRole("listitem")
    .filter({ has: page.getByText("Release operators", { exact: true }) });
  await group.getByRole("button", { name: "View Group" }).click();
  await group
    .getByLabel("Machine to grant")
    .selectOption({ label: machineName });
  await group.getByRole("button", { name: "Grant dispatch" }).click();
  await expect(
    group.getByText("1 Machine grant · 0 explicit members"),
  ).toBeVisible();
  await group.getByRole("button", { name: "Hide Group" }).click();
  await page.evaluate(() => window.scrollTo(0, 0));
  await screenshots(page, info, "fleet", check);

  await machine.getByRole("button", { name: "Clear desired runtime" }).click();
  await expect(machine.getByLabel("Model", { exact: true })).toHaveValue("");
  await expect(
    machine.getByText("observed-model", { exact: true }),
  ).toBeVisible();
  await machine
    .getByRole("button", { name: "Revoke Agent credential" })
    .click();
  const revocation = page.getByRole("dialog", {
    name: "Revoke Agent credential?",
  });
  await revocation
    .getByRole("button", { name: "Revoke credential", exact: true })
    .click();
  await expect(revocation).toHaveCount(0);
  await expect(machine.locator(".agent-status")).toContainText(
    "Credential revoked",
  );
  await confirm(page, machine, "Detach Workspace");
  await expect(
    machine.getByText("None attached", { exact: true }),
  ).toBeVisible();
  await machine
    .getByRole("button", { name: "Revoke Machine credential" })
    .click();
  const machineRevoke = page.getByRole("dialog", {
    name: "Revoke Machine credential?",
  });
  await machineRevoke
    .getByRole("button", { name: "Revoke credential", exact: true })
    .click();
  await expect(machineRevoke).toHaveCount(0);
  await expect(
    machine.getByText("Credential revoked", { exact: true }),
  ).toBeVisible();
  await check();
});
