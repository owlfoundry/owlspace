import { useQuery } from "@tanstack/react-query";
import { useCallback, useEffect } from "react";
import { useForegroundInbox } from "./push";
import { api, queryClient, required } from "./session";
import {
  accessLost,
  inboxApi,
  readable,
  workspaceKey,
  type Scope,
} from "./workspace";

const unreadKey = (scope: Scope) => workspaceKey(scope, "inbox", "unread");

export function useInboxBadge(
  org: string,
  workspace: string,
  account: string,
  pushEnabled: boolean,
) {
  const scope = { org, workspace };
  const inbox = useQuery({
    queryKey: unreadKey(scope),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(inboxApi, {
          params: { path: scope, query: { limit: 1 } },
          signal,
        }),
      ),
  });
  const count = readable(inbox)?.unread_group_count;
  useEffect(() => {
    if (count) void navigator.setAppBadge?.(count).catch(() => {});
    else if (count !== undefined || accessLost(inbox.error))
      void navigator.clearAppBadge?.().catch(() => {});
  }, [count, inbox.error]);
  const { refetch } = inbox;
  const refresh = useCallback(async () => {
    await refetch({ throwOnError: true });
    await queryClient.invalidateQueries(
      {
        queryKey: workspaceKey({ org, workspace }, "inbox"),
        predicate: ({ queryKey: [key] }) => key.resource !== "unread",
      },
      { throwOnError: true },
    );
  }, [org, workspace, refetch]);
  useForegroundInbox(pushEnabled ? account : "", scope, refresh);
  return count;
}
