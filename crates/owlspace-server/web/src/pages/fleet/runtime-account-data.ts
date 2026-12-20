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

export function slotNames(
  slots: Slot[],
  observations: Map<string, Observation>,
) {
  const labels = slots.map(
    (slot) =>
      observations.get(slot.slot_id)?.alias ||
      accountProviderName(slot.provider),
  );
  const counts = new Map<string, number>();
  for (const name of labels) counts.set(name, (counts.get(name) ?? 0) + 1);
  return new Map(
    slots.map((slot, index) => {
      const name = labels[index]!;
      return [
        slot.slot_id,
        counts.get(name) === 1 ? name : `${name} · ${slot.slot_id.slice(-8)}`,
      ];
    }),
  );
}

export type ManagedChoice = Extract<
  Schema<"RuntimeAccountChoice">,
  { mode: "managed" }
>;

export function selectableSlots(
  slots: Slot[],
  restriction: ManagedChoice | undefined,
) {
  if (!restriction) return slots;
  const byId = new Map(
    slots
      .filter((slot) => slot.provider === restriction.provider)
      .map((slot) => [slot.slot_id, slot]),
  );
  return restriction.ordered_slot_ids.flatMap((id) => byId.get(id) ?? []);
}

export function selectSlot(
  slot: Slot,
  restriction: ManagedChoice | undefined,
): ManagedChoice {
  if (
    restriction &&
    (restriction.provider !== slot.provider ||
      !restriction.ordered_slot_ids.includes(slot.slot_id))
  )
    return restriction;
  return {
    mode: "managed",
    provider: slot.provider,
    ordered_slot_ids: restriction?.ordered_slot_ids ?? [slot.slot_id],
    selected_slot_id: slot.slot_id,
  };
}
