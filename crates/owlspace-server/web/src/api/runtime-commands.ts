import type { components } from "../generated/browser-api";

// CLI arguments come from the browser origin and server-issued identifiers and codes.
// Runtime reports supply harness and channel IDs, not shell fragments.
const runtimeId = /^[a-z0-9][a-z0-9-]*$/;
function shellArgument(value: string) {
  return /^[\w./:@%+=-]+$/.test(value) ? value : shellLiteral(value);
}

function shellLiteral(value: string) {
  return `'${value.replaceAll("'", "'\\''")}'`;
}

function powerShellLiteral(value: string) {
  return `'${value.replaceAll("'", "''")}'`;
}

const release =
  "https://github.com/owlfoundry/owlspace/releases/latest/download";

export type InstallPlatform = "unix" | "windows";

export function defaultInstallPlatform(platform: string): InstallPlatform {
  return /^win/i.test(platform) ? "windows" : "unix";
}

const githubInstall = {
  unix: `curl -fsSL ${release}/install.sh | sh`,
  windows: `irm ${release}/install.ps1 | iex`,
} satisfies Record<InstallPlatform, string>;

type CliInstall = components["schemas"]["CliInstall"];

function installCommands(preset?: CliInstall | null) {
  const auto = preset?.auto_upgrade === true;
  switch (preset?.source) {
    case undefined:
      return githubInstall;
    case "github":
      return {
        unix: `curl -fsSL ${release}/install.sh | sh -s -- --source github${auto ? " --auto-upgrade" : ""}`,
        windows: `& ([scriptblock]::Create((irm ${release}/install.ps1))) -Source github${auto ? " -AutoUpgrade" : ""}`,
      };
    case "cdn": {
      const cdn = "https://dl.owlspace.app";
      return {
        unix: `curl -fsSL ${cdn}/install.sh | sh -s -- --source cdn${auto ? " --auto-upgrade" : ""}`,
        windows: `& ([scriptblock]::Create((irm ${cdn}/install.ps1))) -Source cdn${auto ? " -AutoUpgrade" : ""}`,
      };
    }
    case "mirror": {
      const base = mirrorBase(preset.base_url);
      if (!base) return undefined;
      return {
        // Shell quoting alone does not suppress curl's URL globbing.
        unix: `curl --globoff -fsSL ${shellLiteral(`${base}/install.sh`)} | sh -s -- --base-url ${shellLiteral(base)}${auto ? " --auto-upgrade" : ""}`,
        windows: `& ([scriptblock]::Create((irm ${powerShellLiteral(`${base}/install.ps1`)}))) -BaseUrl ${powerShellLiteral(base)}${auto ? " -AutoUpgrade" : ""}`,
      };
    }
  }
}

function mirrorBase(value?: string | null) {
  if (!value || /[\s\\@]/u.test(value) || !/^https:\/\/[^/]/u.test(value))
    return undefined;
  try {
    const url = new URL(value);
    if (!url.host || url.username || url.password || /[?#]/u.test(url.href))
      return undefined;
    return url.href.replace(/\/+$/u, "");
  } catch {
    return undefined;
  }
}

export function enrollMachineCommand(origin: string, code: string) {
  return `owlspace enroll ${shellArgument(origin)} --token ${shellArgument(code)}`;
}

export function recoverMachineCommand(origin: string, code: string) {
  return `owlspace enroll ${shellArgument(origin)} --recover-enrollment --token ${shellArgument(code)}`;
}

export function machineInstallCommand(
  platform: InstallPlatform,
  preset?: CliInstall | null,
) {
  return installCommands(preset)?.[platform];
}

export function machineEnrollmentInstructions(
  origin: string,
  code: string,
  platform: InstallPlatform,
  preset?: CliInstall | null,
) {
  const commands = installCommands(preset);
  const enroll = enrollMachineCommand(origin, code);
  return {
    install: commands?.[platform],
    enroll,
    agentPrompt: machineEnrollmentPrompt(enroll, commands),
  };
}

function machineEnrollmentPrompt(
  command: string,
  commands?: Record<InstallPlatform, string>,
) {
  const enroll = `${command} --non-interactive --yes --json`;
  return [
    "Enroll this Machine in OwlSpace. Run the commands on the Machine that will run the Agent, as its normal user (no sudo). For a loopback origin, that must be the host running OwlSpace.",
    ...(commands
      ? [
          "If owlspace is missing, run the installer for this deployment and OS; it verifies SHA256SUMS:",
          `macOS / Linux: ${commands.unix}`,
          `Windows (PowerShell): ${commands.windows}`,
        ]
      : [
          "If owlspace is missing, ask the deployment administrator for the configured installation source.",
        ]),
    "If owlspace is still not on PATH, use the executable path printed by the installer.",
    "OwlSpace chooses an available profile alias. Save scope.profile and data.machine_id from the enrollment result.",
    "Enroll once using the command for this OS. Linux uses a private credential file; macOS and Windows use the OS credential store:",
    `macOS / Windows: ${enroll}`,
    `Linux: ${enroll} --credential-store file`,
    "Check owlspace daemon status --json. If data.state is not running, run owlspace daemon install. If the user service is installed but stopped, run owlspace daemon start. Without a user service manager, keep owlspace daemon running in a separate session.",
    "Finish with owlspace status --profile <alias> --json, using scope.profile from enrollment. Verify data.profile.machine_id matches the enrollment result, data.credential.available is true, and data.daemon.state is running. Report any problem without printing the token; never repeat enrollment with the same one-time token.",
  ].join("\n");
}

export function agentConnectCommand(
  machine: string,
  workspace: string,
  agent: string,
  code: string,
  harness = "",
  channel = "",
) {
  const args = `--machine ${shellArgument(machine)} --workspace ${shellArgument(workspace)} --agent ${shellArgument(agent)}`;
  const validHarness = runtimeId.test(harness) ? harness : "";
  const validChannel = validHarness && runtimeId.test(channel) ? channel : "";
  return `owlspace integrate connect ${args}${validHarness ? ` --harness ${validHarness}` : ""}${validChannel ? ` --channel ${validChannel}` : ""} --token ${shellArgument(code)}`;
}

export function agentConnectionPrompt(
  machine: string,
  workspace: string,
  agent: string,
  code: string,
  harness = "",
  channel = "",
) {
  const validHarness = runtimeId.test(harness) ? harness : "";
  const validChannel = validHarness && runtimeId.test(channel) ? channel : "";
  const connect = agentConnectCommand(
    machine,
    workspace,
    agent,
    code,
    validHarness,
    validChannel,
  );
  return [
    `Connect this runtime to its registered OwlSpace Agent. Run on the enrolled Machine (${machine}) as the user who enrolled it.`,
    "Check owlspace daemon status --json. If data.state is not running, start the installed user service with owlspace daemon start or keep owlspace daemon running in a separate session.",
    ...(!validHarness
      ? [
          'Run owlspace integrate discover --json and inspect data.harnesses[] (installed, candidate_channels, and qualifications[].channel with evidence.status). Append --harness with the installed harness ID for this runtime, and append --channel with a channel whose evidence.status is "qualified" (or the only entry in candidate_channels when none is qualified and it has not failed). If you cannot determine the harness or channel (for example, none installed, multiple installed harnesses, multiple qualified channels, or multiple candidate_channels with none qualified), ask the user before connecting and do not run --exercise-turn without explicit approval.',
        ]
      : !validChannel
        ? [
            `Run owlspace integrate discover --json and inspect data.harnesses[] for ${validHarness} (installed, candidate_channels, and qualifications[].channel with evidence.status). Append --channel with the channel whose evidence.status is "qualified" (or the only entry in candidate_channels when none is qualified and it has not failed). If ${validHarness} is not installed, multiple channels are qualified, multiple candidate_channels exist with none qualified, or you cannot determine the channel, ask the user before connecting and do not run --exercise-turn without explicit approval.`,
          ]
        : []),
    `Run this command once: ${connect} --non-interactive --json`,
    `Verify scope.machine_id matches ${machine} and retain scope.profile for follow-up commands. Report a missing or ambiguous local match to the user.`,
    "Report connection success separately from unattended-dispatch readiness. If connection succeeds but data.qualification.qualified_for_unattended is false, ask the user before running a qualification turn: it calls their model provider and may incur usage.",
    "Only after explicit approval, run owlspace integrate qualify --profile <alias> --harness <harness> --channel <channel> --exercise-turn, using scope.profile, data.harness, and data.channel from connect. Qualification notifies the running daemon to reload. Never print the token or repeat connect with the same one-time token, including after an uncertain result.",
  ].join("\n");
}

export function personalExchangeCommand(code: string) {
  return `owlspace auth exchange --code ${shellArgument(code)}`;
}

export function discoverRuntimesCommand() {
  return "owlspace integrate discover";
}

export function qualifyRuntimeCommand(
  harness?: string,
  {
    channel,
    exerciseTurn = false,
  }: { channel?: string | undefined; exerciseTurn?: boolean } = {},
) {
  const target = harness?.trim();
  if (!target || !runtimeId.test(target)) return undefined;
  const trimmedChannel = channel?.trim();
  const channelFlag =
    trimmedChannel && runtimeId.test(trimmedChannel)
      ? ` --channel ${trimmedChannel}`
      : "";
  return `owlspace integrate qualify --harness ${target}${channelFlag}${exerciseTurn ? " --exercise-turn" : ""}`;
}

export function daemonStatusCommand() {
  return "owlspace daemon status";
}

export function daemonStartCommand() {
  return "owlspace daemon start";
}

export function availableHarnesses(
  harnesses: readonly { harness: string }[] = [],
) {
  return [
    ...new Set(
      harnesses
        .map(({ harness }) => harness.trim())
        .filter((harness) => runtimeId.test(harness)),
    ),
  ];
}

export function verifiedChannelsForHarness(
  harnesses: readonly {
    harness: string;
    available_channels?: readonly string[];
  }[] = [],
  harness = "",
) {
  const target = harness.trim();
  if (!target || !runtimeId.test(target)) return [];
  return [
    ...new Set(
      harnesses
        .filter((entry) => entry.harness.trim() === target)
        .flatMap((entry) => entry.available_channels ?? [])
        .map((channel) => channel.trim())
        .filter((channel) => runtimeId.test(channel)),
    ),
  ];
}

export function uniqueVerifiedChannel(
  harnesses: readonly {
    harness: string;
    available_channels?: readonly string[];
  }[] = [],
  harness = "",
) {
  const channels = verifiedChannelsForHarness(harnesses, harness);
  return channels.length === 1 ? (channels[0] ?? "") : "";
}

export function initialHarness(harnesses: readonly string[]) {
  return harnesses.length === 1 ? (harnesses[0] ?? "") : "";
}
