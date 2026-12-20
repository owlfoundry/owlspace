import { queryOptions } from "@tanstack/react-query";
import { api, required, type Schema } from "../../api/session";
import { runtimeName, type BindingPath } from "./Runtime";

const machineRoute =
  "/api/browser/organizations/{org}/machines/{machine}/runtime-accounts";
export const accountQuery = (
  path: Pick<BindingPath, "org" | "machine">,
  account: string,
) =>
  queryOptions({
    queryKey: ["runtime-accounts", path.org, path.machine, account],
    queryFn: async ({ signal }) =>
      required(await api.GET(machineRoute, { params: { path }, signal })),
    meta: { clearOnAccessLoss: true },
    refetchInterval: 45_000,
    gcTime: 0,
  });

export function providerHarness(provider: Schema<"RuntimeAccountProvider">) {
  return provider === "mini_max_code"
    ? "minimax-code"
    : provider.replaceAll("_", "-");
}

export function accountProviderName(
  provider: Schema<"RuntimeAccountProvider">,
) {
  return runtimeName(providerHarness(provider));
}

export const managedProviders: Partial<
  Record<string, Schema<"RuntimeAccountProvider">>
> = {
  codex: "codex",
  "kimi-code": "kimi_code",
  claude: "claude",
  "grok-build": "grok_build",
  "minimax-code": "mini_max_code",
  "qwen-code": "qwen_code",
  opencode: "opencode",
};

export type Slot = Schema<"RuntimeAccountRegistration">;
export type Observation = Schema<"RuntimeAccountObservation">;

export const slotName = (slot: Slot, alias?: string | null) =>
  `${alias || accountProviderName(slot.provider)} · ${slot.slot_id.slice(-8)}`;
