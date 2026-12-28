import assert from "node:assert/strict";
import { test } from "node:test";
import { cloudWorkspaceSelection } from "../src/api/machine-scope.ts";
import {
  agentConnectCommand,
  agentConnectionPrompt,
  availableHarnesses,
  daemonStartCommand,
  daemonStatusCommand,
  defaultInstallPlatform,
  discoverRuntimesCommand,
  enrollMachineCommand,
  initialHarness,
  machineEnrollmentInstructions,
  machineInstallCommand,
  personalExchangeCommand,
  qualifyRuntimeCommand,
  recoverMachineCommand,
  uniqueVerifiedChannel,
  verifiedChannelsForHarness,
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
    recoverMachineCommand("https://example.test:8443", "owls_enroll_recover"),
    "owlspace enroll https://example.test:8443 --recover-enrollment --token owls_enroll_recover",
  );
  assert.equal(
    personalExchangeCommand("owls_exchange_code"),
    "owlspace auth exchange --code owls_exchange_code",
  );
  assert.equal(
    agentConnectCommand("machine", "space", "agent", "owls_connect_code"),
    "owlspace integrate connect --machine machine --workspace space --agent agent --token owls_connect_code",
  );
  assert.equal(
    agentConnectCommand(
      "machine",
      "space",
      "agent",
      "owls_connect_code",
      "codex",
    ),
    "owlspace integrate connect --machine machine --workspace space --agent agent --harness codex --token owls_connect_code",
  );
  assert.equal(
    agentConnectCommand(
      "machine",
      "space",
      "agent",
      "owls_connect_code",
      "claude",
      "interactive-pty",
    ),
    "owlspace integrate connect --machine machine --workspace space --agent agent --harness claude --channel interactive-pty --token owls_connect_code",
  );
  assert.equal(
    agentConnectCommand(
      "machine",
      "space",
      "agent",
      "code",
      "",
      "interactive-pty",
    ),
    "owlspace integrate connect --machine machine --workspace space --agent agent --token code",
  );
  assert.equal(
    agentConnectCommand(
      "machine",
      "space",
      "agent",
      "code",
      "claude",
      "bad;channel",
    ),
    "owlspace integrate connect --machine machine --workspace space --agent agent --harness claude --token code",
  );
  assert.equal(
    agentConnectCommand("machine", "space", "agent", "code", "runtime's name"),
    "owlspace integrate connect --machine machine --workspace space --agent agent --token code",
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
    availableHarnesses([
      { harness: "" },
      { harness: "a\nb" },
      { harness: "a'b;$HOME" },
    ]),
    [],
  );
});

test("Add Machine defaults to the browser OS; switching changes only the install command", () => {
  assert.equal(defaultInstallPlatform("Win32"), "windows");
  assert.equal(defaultInstallPlatform("Windows"), "windows");
  for (const platform of ["MacIntel", "Linux x86_64", "iPhone", ""]) {
    assert.equal(defaultInstallPlatform(platform), "unix");
  }
  const origin = "http://127.0.0.1:8080";
  const code = "owls_enroll_platform";
  const windows = machineEnrollmentInstructions(origin, code, "windows");
  const unix = machineEnrollmentInstructions(origin, code, "unix");
  assert.equal(
    windows.install,
    "irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex",
  );
  assert.equal(
    unix.install,
    "curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh",
  );
  const cmd = machineEnrollmentInstructions(origin, code, "cmd");
  assert.equal(
    cmd.install,
    'powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex"',
  );
  for (const [platform, instructions] of [
    ["unix", unix],
    ["windows", windows],
    ["cmd", cmd],
  ]) {
    assert.equal(machineInstallCommand(platform), instructions.install);
  }
  assert.equal(cmd.enroll, unix.enroll);
  assert.equal(cmd.agentPrompt, unix.agentPrompt);
  assert.ok(unix.agentPrompt.includes(`Windows (CMD): ${cmd.install}`));
  assert.equal(windows.enroll, `owlspace enroll ${origin} --token ${code}`);
  assert.equal(windows.enroll, unix.enroll);
  assert.equal(windows.agentPrompt, unix.agentPrompt);
  assert.ok(unix.agentPrompt.includes(windows.install));
  assert.ok(unix.agentPrompt.includes(unix.install));
});

test("Explicit installation presets are identical in the terminal and Agent prompt", () => {
  for (const auto of [false, true]) {
    const unixAuto = auto ? " --auto-upgrade" : "";
    const windowsAuto = auto ? " -AutoUpgrade" : "";
    for (const [preset, unixCommand, windowsCommand] of [
      [
        { source: "github", auto_upgrade: auto },
        `curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh -s -- --source github${unixAuto}`,
        `& ([scriptblock]::Create((irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1))) -Source github${windowsAuto}`,
      ],
      [
        { source: "cdn", auto_upgrade: auto },
        `curl -fsSL https://dl.owlspace.app/install.sh | sh -s -- --source cdn${unixAuto}`,
        `& ([scriptblock]::Create((irm https://dl.owlspace.app/install.ps1))) -Source cdn${windowsAuto}`,
      ],
      [
        {
          source: "mirror",
          base_url: "https://intranet.example:8443/cli/",
          auto_upgrade: auto,
        },
        `curl --globoff -fsSL 'https://intranet.example:8443/cli/install.sh' | sh -s -- --base-url 'https://intranet.example:8443/cli'${unixAuto}`,
        `& ([scriptblock]::Create((irm 'https://intranet.example:8443/cli/install.ps1'))) -BaseUrl 'https://intranet.example:8443/cli'${windowsAuto}`,
      ],
    ]) {
      const unix = machineEnrollmentInstructions(
        "https://owlspace.example",
        "token",
        "unix",
        preset,
      );
      const windows = machineEnrollmentInstructions(
        "https://owlspace.example",
        "token",
        "windows",
        preset,
      );
      const cmd = machineEnrollmentInstructions(
        "https://owlspace.example",
        "token",
        "cmd",
        preset,
      );
      const cmdCommand = `powershell -NoProfile -ExecutionPolicy Bypass -Command "${windowsCommand}"`;
      for (const [platform, expected] of [
        ["unix", unixCommand],
        ["windows", windowsCommand],
        ["cmd", cmdCommand],
      ]) {
        assert.equal(machineInstallCommand(platform, preset), expected);
      }
      assert.equal(cmd.install, cmdCommand);
      assert.equal(cmd.enroll, unix.enroll);
      assert.equal(cmd.agentPrompt, unix.agentPrompt);
      assert.ok(unix.agentPrompt.includes(`Windows (CMD): ${cmdCommand}`));
      assert.equal(unix.install, unixCommand);
      assert.equal(windows.install, windowsCommand);
      assert.equal(unix.agentPrompt, windows.agentPrompt);
      assert.ok(unix.agentPrompt.includes(unixCommand));
      assert.ok(unix.agentPrompt.includes(windowsCommand));
      assert.equal(
        unix.enroll,
        "owlspace enroll https://owlspace.example --token token",
      );
    }
  }
});

test("Unix mirror commands pass bracketed paths literally to curl", () => {
  const base = "https://mirror.example/build[1-2]";
  const { install, agentPrompt } = machineEnrollmentInstructions(
    "https://owlspace.example",
    "token",
    "unix",
    { source: "mirror", base_url: base, auto_upgrade: false },
  );
  const expected = `curl --globoff -fsSL '${base}/install.sh' | sh -s -- --base-url '${base}'`;
  assert.equal(install, expected);
  assert.ok(agentPrompt.includes(expected));
});

test("mirrors quote the same URL for each shell and reject non-HTTPS, credentials or query URLs", () => {
  const preset = {
    source: "mirror",
    base_url: "https://updates.example/owner's-builds&tools",
    auto_upgrade: false,
  };
  const unix = machineEnrollmentInstructions(
    "https://owlspace.example",
    "token",
    "unix",
    preset,
  );
  const windows = machineEnrollmentInstructions(
    "https://owlspace.example",
    "token",
    "windows",
    preset,
  );
  assert.ok(
    unix.install.includes(
      String.raw`'https://updates.example/owner'\''s-builds&tools/install.sh'`,
    ),
  );
  assert.ok(
    windows.install.includes(
      "'https://updates.example/owner''s-builds&tools/install.ps1'",
    ),
  );
  for (const base_url of [
    undefined,
    "http://updates.example",
    "https://user@updates.example",
    "https://updates.example/?key",
    "https://updates.example/#x",
  ]) {
    const instructions = machineEnrollmentInstructions(
      "https://owlspace.example",
      "token",
      "unix",
      { ...preset, base_url },
    );
    assert.equal(instructions.install, undefined);
    assert.equal(
      machineInstallCommand("cmd", { ...preset, base_url }),
      undefined,
    );
    assert.ok(!instructions.agentPrompt.includes("github.com"));
  }
});

test("CMD keeps mirror path characters out of CMD expansion and inside PowerShell literals", () => {
  const preset = {
    source: "mirror",
    base_url: `https://updates.example/%TEMP%/!path!/owner's"&tools`,
    auto_upgrade: true,
  };
  const windows = machineInstallCommand("windows", preset);
  const cmd = machineInstallCommand("cmd", preset);
  assert.match(windows, /%TEMP%\/!path!\/owner''s%22&tools/);
  const prefix =
    "('https://updates.example/' + [char]37 + 'TEMP' + [char]37 + '/' + [char]33 + 'path' + [char]33 + '/owner''s' + [char]37 + '22&tools";
  assert.equal(
    cmd,
    `powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((irm ${prefix}/install.ps1')))) -BaseUrl ${prefix}') -AutoUpgrade"`,
  );
  assert.equal(cmd.match(/"/g).length, 2);
  assert.doesNotMatch(cmd, /[%!]/);
});

test("Agent enrollment uses a token without prompting and requires file storage only on Linux", () => {
  for (const origin of [
    "http://localhost:8080",
    "https://owlspace.example.test",
  ]) {
    const code = "owls_enroll_private";
    const { enroll, agentPrompt } = machineEnrollmentInstructions(
      origin,
      code,
      "unix",
    );
    assert.deepEqual(
      agentPrompt
        .split("\n")
        .filter((line) => line.includes(`owlspace enroll ${origin}`)),
      [
        `macOS / Windows: ${enroll} --non-interactive --yes --json`,
        `Linux: ${enroll} --non-interactive --yes --json --credential-store file`,
      ],
    );
    assert.match(
      agentPrompt,
      /owlspace daemon status --json.*data\.state.*owlspace daemon install.*owlspace daemon start/,
    );
    assert.match(
      agentPrompt,
      /chooses an available profile alias.*scope\.profile.*data\.machine_id/i,
    );
    assert.match(
      agentPrompt,
      /owlspace status --profile <alias> --json.*scope\.profile from enrollment/,
    );
    assert.match(
      agentPrompt,
      /data\.profile\.machine_id.*data\.credential\.available.*data\.daemon\.state/,
    );
    assert.doesNotMatch(agentPrompt, /owlspace status --json/);
  }
});

test("Agent binding resolves the exact Machine profile and selects a harness before redeeming", () => {
  const machine = "machine-id";
  const workspace = "workspace-id";
  const agent = "agent-id";
  const code = "owls_aconn_private";
  const auto = agentConnectionPrompt(machine, workspace, agent, code);
  const explicit = agentConnectionPrompt(
    machine,
    workspace,
    agent,
    code,
    "claude",
    "interactive-pty",
  );
  const harnessOnly = agentConnectionPrompt(
    machine,
    workspace,
    agent,
    code,
    "claude",
  );
  assert.ok(auto.includes(`enrolled Machine (${machine})`));
  assert.match(
    auto,
    /Verify scope\.machine_id matches machine-id and retain scope\.profile/,
  );
  assert.doesNotMatch(auto, /profile list|--profile PROFILE/);
  assert.doesNotMatch(auto, /available_channels/);
  assert.match(
    auto,
    /owlspace integrate discover --json.*data\.harnesses\[\].*installed.*candidate_channels.*qualifications\[\]\.channel.*evidence\.status.*--harness.*--channel.*"qualified"/,
  );
  assert.match(
    auto,
    /ask the user before connecting.*do not run --exercise-turn without explicit approval/,
  );
  assert.ok(
    auto.includes(
      `${agentConnectCommand(machine, workspace, agent, code)} --non-interactive --json`,
    ),
  );
  assert.ok(
    explicit.includes(
      `${agentConnectCommand(machine, workspace, agent, code, "claude", "interactive-pty")} --non-interactive --json`,
    ),
  );
  assert.doesNotMatch(explicit, /owlspace integrate discover/);
  assert.doesNotMatch(harnessOnly, /available_channels/);
  assert.match(
    harnessOnly,
    /owlspace integrate discover --json.*data\.harnesses\[\] for claude.*installed.*candidate_channels.*qualifications\[\]\.channel.*evidence\.status.*--channel.*"qualified"/,
  );
  assert.match(
    harnessOnly,
    /ask the user before connecting.*do not run --exercise-turn without explicit approval/,
  );
  const untrusted = agentConnectionPrompt(
    machine,
    workspace,
    agent,
    code,
    "a'b;$HOME",
  );
  assert.equal(untrusted, auto);
});

test("Agent qualification requires approval and never redeems the connection token again", () => {
  const code = "owls_aconn_one_time";
  const lines = agentConnectionPrompt(
    "machine",
    "space",
    "agent",
    code,
    "codex",
  ).split("\n");
  const connection = lines.filter((line) =>
    line.includes("owlspace integrate connect"),
  );
  assert.equal(connection.length, 1);
  assert.match(
    connection[0],
    /--machine machine .*--token owls_aconn_one_time --non-interactive --json$/,
  );
  const decision = lines.findIndex((line) =>
    line.includes("data.qualification.qualified_for_unattended"),
  );
  assert.ok(decision > lines.indexOf(connection[0]));
  assert.match(lines[decision], /ask the user.*model provider.*usage/);
  const qualification = lines.find((line) =>
    line.includes("owlspace integrate qualify"),
  );
  assert.ok(lines.indexOf(qualification) > decision);
  assert.match(
    qualification,
    /^Only after explicit approval, run owlspace integrate qualify --profile <alias> --harness <harness> --channel <channel> --exercise-turn.*scope\.profile, data\.harness, and data\.channel/,
  );
  assert.doesNotMatch(connection[0], /--exercise-turn/);
  assert.doesNotMatch(qualification, new RegExp(`--token|${code}`));
  assert.match(
    qualification,
    /Never print the token or repeat connect with the same one-time token/,
  );
});

test("local discovery, qualification, and daemon guidance commands default to read-only checks and require explicit opt-in for exercise-turn", () => {
  assert.equal(discoverRuntimesCommand(), "owlspace integrate discover");
  assert.equal(daemonStatusCommand(), "owlspace daemon status");
  assert.equal(daemonStartCommand(), "owlspace daemon start");
  assert.equal(
    qualifyRuntimeCommand("codex"),
    "owlspace integrate qualify --harness codex",
  );
  assert.equal(
    qualifyRuntimeCommand("codex", { exerciseTurn: true }),
    "owlspace integrate qualify --harness codex --exercise-turn",
  );
  assert.equal(
    qualifyRuntimeCommand("claude", { channel: "interactive-pty" }),
    "owlspace integrate qualify --harness claude --channel interactive-pty",
  );
  assert.equal(
    qualifyRuntimeCommand("claude", {
      channel: "interactive-pty",
      exerciseTurn: true,
    }),
    "owlspace integrate qualify --harness claude --channel interactive-pty --exercise-turn",
  );
  assert.equal(
    qualifyRuntimeCommand("claude", { channel: "bad;rm -rf" }),
    "owlspace integrate qualify --harness claude",
  );
  assert.equal(qualifyRuntimeCommand(undefined), undefined);
  assert.equal(qualifyRuntimeCommand(""), undefined);
  assert.equal(qualifyRuntimeCommand("bad;rm -rf"), undefined);

  // Only a unique verified channel is auto-selected; multiple channels never pick an unverified default.
  assert.deepEqual(
    verifiedChannelsForHarness(
      [
        {
          harness: "claude",
          available_channels: ["interactive-pty", "bad;cmd", "interactive-pty"],
        },
      ],
      "claude",
    ),
    ["interactive-pty"],
  );
  assert.equal(
    uniqueVerifiedChannel(
      [{ harness: "claude", available_channels: ["interactive-pty"] }],
      "claude",
    ),
    "interactive-pty",
  );
  assert.equal(
    uniqueVerifiedChannel(
      [
        {
          harness: "claude",
          available_channels: ["headless-stream", "interactive-pty"],
        },
      ],
      "claude",
    ),
    "",
  );
  assert.equal(
    uniqueVerifiedChannel(
      [{ harness: "claude", available_channels: [] }],
      "claude",
    ),
    "",
  );
});
