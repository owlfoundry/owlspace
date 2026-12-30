import { accountKey } from "./query-keys.ts";
import type { QueryClient } from "@tanstack/react-query";

export const setupQueryKey = accountKey("setup", "status");

export async function completeSetup(client: QueryClient, status: number) {
  if (status !== 201 && status !== 404) return;
  await client.cancelQueries({ queryKey: setupQueryKey, exact: true });
  client.setQueryData(setupQueryKey, false);
}
