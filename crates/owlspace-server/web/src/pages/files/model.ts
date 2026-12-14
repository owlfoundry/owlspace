import { queryClient, type Schema } from "../../api/session";
import { workspaceKey, type Scope } from "../../api/workspace";

export type Attachment = Schema<"Attachment">;

const byteUnits = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"] as const;

const byteNumber = new Intl.NumberFormat(undefined, {
  maximumFractionDigits: 1,
});

export function bytes(value: number) {
  let unit = 0;
  while (value >= 1024 && unit < byteUnits.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${byteNumber.format(value)} ${byteUnits[unit]}`;
}

export const refreshFiles = (scope: Scope) =>
  queryClient.invalidateQueries({ queryKey: workspaceKey(scope, "files") });
