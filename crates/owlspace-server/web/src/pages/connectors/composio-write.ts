import {
  composioConfigOptions,
  deleteComposioKey,
  setComposioKey,
} from "../../api/connectors";
import {
  isReadDenied,
  queryClient,
  sessionProof,
  type Schema,
} from "../../api/session";

type KeyChange =
  | { kind: "edit"; input: Schema<"PutComposioConfig"> }
  | { kind: "remove"; revision: number };

export async function writeComposioKey(
  account: string,
  org: string,
  change: KeyChange,
  saved: () => void,
) {
  const prove = sessionProof(account, { org });
  const filter = { queryKey: composioConfigOptions(org).queryKey, exact: true };
  const cache = queryClient.getQueryCache();
  const observed = cache.find(filter);
  const check = () => {
    prove();
    if (
      !observed ||
      cache.find(filter) !== observed ||
      observed.state.data === undefined ||
      isReadDenied(observed.state.error)
    ) {
      throw new DOMException(
        "Composio settings are no longer accessible",
        "AbortError",
      );
    }
  };
  check();
  try {
    if (change.kind === "remove") await deleteComposioKey(org, change.revision);
    else await setComposioKey(org, change.input);
  } finally {
    // openapi-fetch can finish reading the body after response headers passed the session fence.
    check();
  }
  saved();
  await Promise.all([
    queryClient.invalidateQueries(filter),
    change.kind === "remove" &&
      queryClient.invalidateQueries({
        predicate: ({ queryKey: [key] }) =>
          key.scope !== "account" &&
          key.orgId === org &&
          key.domain === "connectors",
      }),
  ]);
  prove();
}
