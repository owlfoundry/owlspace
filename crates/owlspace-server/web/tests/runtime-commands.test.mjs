import assert from "node:assert/strict";
import { test } from "node:test";
import { cloudWorkspaceSelection } from "../src/api/machine-scope.ts";
import {
  agentConnectCommand,
  availableHarnesses,
  enrollMachineCommand,
  initialHarness,
  personalExchangeCommand,
} from "../src/api/runtime-commands.ts";

test("all-workspace creation cannot send selected IDs", () => {
  const ids = ["studio", "lab"];
  assert.deepEqual(cloudWorkspaceSelection("all_workspaces", ids), {
    workspace_scope: "all_workspaces",
    workspace_ids: [],
  });
  assert.deepEqual(cloudWorkspaceSelection("selected_workspaces", ids), {
    workspace_scope: "selected_workspaces",
    workspace_ids: ids,
  });
});

test("enrollment, agent connection and personal token exchange use one command", () => {
  assert.equal(
    enrollMachineCommand("https://example.test:8443", "owls_enroll_token"),
    "owlspace enroll https://example.test:8443 --token owls_enroll_token",
  );
  assert.equal(
    personalExchangeCommand("owls_exchange_code"),
    "owlspace auth exchange --code owls_exchange_code",
  );
  assert.equal(
    agentConnectCommand("space", "agent", "owls_connect_code"),
    "owlspace integrate connect --workspace space --agent agent --token owls_connect_code",
  );
  assert.equal(
    agentConnectCommand("space", "agent", "owls_connect_code", "codex"),
    "owlspace integrate connect --workspace space --agent agent --harness codex --token owls_connect_code",
  );
  assert.equal(
    agentConnectCommand("space", "agent", "code", "runtime's name"),
    "owlspace integrate connect --workspace space --agent agent --harness 'runtime'\\''s name' --token code",
  );
});

test("only one known harness is preselected; none or many allow auto-detection", () => {
  assert.equal(initialHarness(availableHarnesses()), "");
  assert.equal(
    initialHarness(
      availableHarnesses([{ harness: "codex" }, { harness: "codex" }]),
    ),
    "codex",
  );
  assert.equal(
    initialHarness(
      availableHarnesses([{ harness: "codex" }, { harness: "claude" }]),
    ),
    "",
  );
  assert.deepEqual(
    availableHarnesses([{ harness: "" }, { harness: "a\nb" }]),
    [],
  );
});
