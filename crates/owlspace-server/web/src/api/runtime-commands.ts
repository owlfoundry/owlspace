// CLI arguments come from the browser origin, server-issued codes, and runtime reports.
// Keep ordinary IDs readable while quoting free-form harness names safely for a shell.
function shellArgument(value: string) {
  return /^[\w./:@%+=-]+$/.test(value)
    ? value
    : `'${value.replaceAll("'", "'\\''")}'`;
}

export function enrollMachineCommand(origin: string, code: string) {
  return `owlspace enroll ${shellArgument(origin)} --token ${shellArgument(code)}`;
}

export function agentConnectCommand(
  workspace: string,
  agent: string,
  code: string,
  harness = "",
) {
  const args = `--workspace ${shellArgument(workspace)} --agent ${shellArgument(agent)}`;
  return `owlspace integrate connect ${args}${harness ? ` --harness ${shellArgument(harness)}` : ""} --token ${shellArgument(code)}`;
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
        .filter((harness) => harness.length && !/[\r\n]/.test(harness)),
    ),
  ];
}

export function initialHarness(harnesses: readonly string[]) {
  return harnesses.length === 1 ? (harnesses[0] ?? "") : "";
}
