// CLI arguments come from the browser origin and server-issued identifiers and codes.
// Runtime reports supply harness IDs, not shell fragments.
const harnessId = /^[a-z0-9][a-z0-9-]*$/;
function shellArgument(value: string) {
  return /^[\w./:@%+=-]+$/.test(value)
    ? value
    : `'${value.replaceAll("'", "'\\''")}'`;
}

const release =
  "https://github.com/owlfoundry/owlspace/releases/latest/download";

export type InstallPlatform = "unix" | "windows";

export function defaultInstallPlatform(platform: string): InstallPlatform {
  return /^win/i.test(platform) ? "windows" : "unix";
}

const installCommands = {
  unix: `curl -fsSL ${release}/install.sh | sh`,
  windows: `irm ${release}/install.ps1 | iex`,
} satisfies Record<InstallPlatform, string>;

export function enrollMachineCommand(origin: string, code: string) {
  return `owlspace enroll ${shellArgument(origin)} --token ${shellArgument(code)}`;
}

export function machineEnrollmentInstructions(
  origin: string,
  code: string,
  platform: InstallPlatform,
) {
  const enroll = enrollMachineCommand(origin, code);
  return {
    install: installCommands[platform],
    enroll,
    agentPrompt: machineEnrollmentPrompt(enroll),
  };
}

function machineEnrollmentPrompt(command: string) {
  const enroll = `${command} --non-interactive --yes --json`;
  return [
    "Enroll this Machine in OwlSpace. Run the commands on the Machine that will run the Agent, as its normal user (no sudo). For a loopback origin, that must be the host running OwlSpace.",
    "If owlspace is missing, run the official installer for this OS; it verifies SHA256SUMS:",
    `macOS / Linux: ${installCommands.unix}`,
    `Windows (PowerShell): ${installCommands.windows}`,
    "If owlspace is still not on PATH, use the executable path printed by the installer.",
    "Use the default profile unless it is already enrolled (check owlspace profile list --json on an existing installation). If it is, append --profile with an unused alias. Save the alias and data.machine_id from the enrollment result.",
    "Enroll once using the command for this OS. Linux uses a private credential file; macOS and Windows use the OS credential store:",
    `macOS / Windows: ${enroll}`,
    `Linux: ${enroll} --credential-store file`,
    "Check owlspace daemon status --json. If data.state is not running, run owlspace daemon install. If the user service is installed but stopped, run owlspace daemon start. Without a user service manager, keep owlspace daemon running in a separate session.",
    "Finish with owlspace status --profile <alias> --json, substituting the exact alias you just enrolled (including default). Verify data.profile.machine_id matches the enrollment result, data.credential.available is true, and data.daemon.state is running. Report any problem without printing the token; never repeat enrollment with the same one-time token.",
  ].join("\n");
}

export function agentConnectCommand(
  workspace: string,
  agent: string,
  code: string,
  harness = "",
) {
  const args = `--workspace ${shellArgument(workspace)} --agent ${shellArgument(agent)}`;
  return `owlspace integrate connect ${args}${harnessId.test(harness) ? ` --harness ${harness}` : ""} --token ${shellArgument(code)}`;
}

export function agentConnectionPrompt(
  machine: string,
  workspace: string,
  agent: string,
  code: string,
  harness = "",
) {
  const connect = agentConnectCommand(workspace, agent, code, harness);
  return [
    `Connect this runtime to its registered OwlSpace Agent. Run on the enrolled Machine (${machine}) as the user who enrolled it.`,
    "Run owlspace profile list --json and find the alias whose profile.machine_id matches this Machine. If none matches or the match is ambiguous, ask the user instead of guessing.",
    "Check owlspace daemon status --json. If data.state is not running, start the installed user service with owlspace daemon start or keep owlspace daemon running in a separate session.",
    ...(harnessId.test(harness)
      ? []
      : [
          "Run owlspace integrate discover --json and append --harness with the discovered ID for this runtime. If you cannot identify it, ask the user before connecting.",
        ]),
    `Run this command once, replacing PROFILE with that alias: ${connect} --profile PROFILE --non-interactive --json`,
    "Report connection success separately from unattended-dispatch readiness. If connection succeeds but data.qualification.qualified_for_unattended is false, ask the user before running a qualification turn: it calls their model provider and may incur usage.",
    "Only after explicit approval, run owlspace integrate qualify --harness <harness> --channel <channel> --exercise-turn, substituting data.harness and data.channel from connect. Qualification notifies the running daemon to reload. Never print the token or repeat connect with the same one-time token, including after an uncertain result.",
  ].join("\n");
}

export function personalExchangeCommand(code: string) {
  return `owlspace auth exchange --code ${shellArgument(code)}`;
}

export function availableHarnesses(
  harnesses: readonly { harness: string }[] = [],
) {
  return [
    ...new Set(
      harnesses
        .map(({ harness }) => harness.trim())
        .filter((harness) => harnessId.test(harness)),
    ),
  ];
}

export function initialHarness(harnesses: readonly string[]) {
  return harnesses.length === 1 ? (harnesses[0] ?? "") : "";
}
