export type GuardMode = "inherit" | "custom" | "off";

export function guardMode(value: number | null | undefined): GuardMode {
  return value == null ? "inherit" : value === 0 ? "off" : "custom";
}

export function guardOverride(mode: GuardMode, custom: number): number | null {
  return mode === "inherit" ? null : mode === "off" ? 0 : custom;
}
