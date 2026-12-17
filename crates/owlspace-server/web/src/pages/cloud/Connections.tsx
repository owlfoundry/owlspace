import { queryOptions } from "@tanstack/react-query";
import { cloudOrg } from "../../api/cloud";
import { api, queryClient, required, type Schema } from "../../api/session";

export const cloudConnectionsOptions = (org: string) =>
  queryOptions({
    queryKey: ["cloud-connections", org],
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudOrg}/connections`, {
          params: { path: { org } },
          signal,
        }),
      ),
  });

export function updateCloudConnection(
  org: string,
  connection: Schema<"CloudConnection">,
  rotated = false,
) {
  queryClient.setQueryData<Schema<"CloudConnection">[]>(
    cloudConnectionsOptions(org).queryKey,
    (rows) => [
      ...(rows ?? []).filter((row) => row.machine_id !== connection.machine_id),
      connection,
    ],
  );
  if (rotated) {
    for (const family of ["cloud-catalog", "cloud-webhook", "cloud-binding"]) {
      void queryClient.resetQueries({
        queryKey: [family, org, connection.machine_id],
      });
    }
  }
}
