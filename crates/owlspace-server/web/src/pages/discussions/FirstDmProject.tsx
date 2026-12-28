import type { People } from "../../api/boards";
import {
  channelApi,
  channelOptions,
  channelsOptions,
  type DiscussionPath,
} from "../../api/discussions";
import { api, queryClient, required } from "../../api/session";
import { OnboardingProjectRow } from "../../components/OnboardingProjectRow";
import { setProjectIfUnset } from "../../components/onboarding-project";

export function FirstDmProject({
  path,
  agent,
  people,
  generation,
  visible,
}: {
  path: DiscussionPath;
  agent?: string | null | undefined;
  people: People;
  generation: number;
  visible: boolean;
}) {
  const machine = people.fleet.find(
    ({ machine, agents }) =>
      machine.owned_by_me &&
      machine.kind === "local_daemon" &&
      machine.credential_active &&
      agents.some(({ agent_id }) => agent_id === agent),
  )?.machine;
  if (!machine) return null;
  return (
    <OnboardingProjectRow
      key={`${machine.machine_id}:${generation}`}
      scope={{ org: path.org, workspace: path.workspace }}
      machine={machine.machine_id}
      attached
      canWrite
      hideWhenEmpty
      visible={visible}
      onUse={async ({ project_id }, proof) => {
        try {
          const current = required(
            await api.GET(channelApi, { params: { path } }),
          );
          await setProjectIfUnset(current, project_id, async (body) =>
            required(
              await api.PATCH(channelApi, {
                params: { path },
                headers: proof(),
                body,
              }),
            ),
          );
        } finally {
          // Refresh the project selection without unmounting the empty-DM row
          // (and dropping a new project's receipt) during a history refetch.
          for (const { queryKey } of [
            channelOptions(path),
            channelsOptions(path),
          ])
            void queryClient.invalidateQueries({ queryKey, exact: true });
        }
      }}
    />
  );
}
