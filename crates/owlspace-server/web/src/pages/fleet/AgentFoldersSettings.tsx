import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import {
  agentFoldersOptions,
  sameFolders,
  saveAgentFolders,
} from "../../api/agent-folders";
import {
  isReadDenied,
  scopedSessionProof,
  useScopeGeneration,
  useSession,
  type Schema,
} from "../../api/session";
import { AgentFoldersEditor } from "../../components/AgentFoldersEditor";
import { Button, Checkbox, Dialog, ErrorState } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { useLocale, type Key } from "../../i18n/provider";
import type { AgentPath } from "./Runtime";

type Settings = Schema<"MachineAgentFolders">;
type Agent = Schema<"AgentFolders">;
type Result = Schema<"SetAgentFoldersResult">;
const statusLabels = {
  changed: "folders.statusChanged",
  unchanged: "folders.statusUnchanged",
  conflict: "folders.statusConflict",
  incompatible: "folders.statusIncompatible",
  stale: "folders.statusStale",
} as const satisfies Record<Schema<"AgentFoldersStatus">, Key>;

export function AgentFoldersSettings({
  path,
  agent,
  edit,
}: {
  path: AgentPath;
  agent: Schema<"AgentRegistration">;
  edit: boolean;
}) {
  const account = useSession().data?.account_id;
  const generation = useScopeGeneration(path);
  const query = useQuery(agentFoldersOptions(path));
  const { t } = useLocale();
  if (!account || isReadDenied(query.error)) return null;
  const settings = query.isError ? undefined : query.data;
  const source = settings?.agents.find((item) => item.agent_id === path.agent);
  const refresh = async () => {
    const result = await query.refetch({ throwOnError: true });
    return result.data;
  };
  return (
    <section className="stack agent-folders-settings" id="agent-folders">
      <h2>{t("folders.title")}</h2>
      {!settings && <ErrorState error={query.error} />}
      {!settings && !query.isError && (
        <p className="muted">{t("common.loading")}</p>
      )}
      {settings && source && (
        <FolderDraft
          key={JSON.stringify([
            account,
            path.org,
            path.workspace,
            path.machine,
            path.agent,
            generation,
          ])}
          path={path}
          settings={settings}
          source={source}
          edit={edit}
          refresh={refresh}
          harness={
            agent.observed_runtime_state?.effective.harness ??
            agent.desired_runtime_config?.harness ??
            undefined
          }
        />
      )}
    </section>
  );
}

function FolderDraft({
  path,
  settings,
  source,
  edit,
  refresh,
  harness,
}: {
  path: AgentPath;
  settings: Settings;
  source: Agent;
  edit: boolean;
  refresh: () => Promise<Settings | undefined>;
  harness?: string | undefined;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState<{ revision: number; value: string[] }>();
  const [result, setResult] = useState<Result>();
  const [sync, setSync] = useState(false);
  const action = useAction();
  const selected = draft?.value ?? source.workspace_folders;
  const changed = !!draft && !sameFolders(selected, source.workspace_folders);
  const inventoryPaths = new Set(
    settings.inventory.directories.map((folder) => folder.path),
  );
  const showRepair = selected.some((folder) => !inventoryPaths.has(folder));
  useNavigationDraft(edit && changed, "machine");
  useNavigationLock(action.pending);
  const update = (value: string[]) => {
    setDraft({ revision: draft?.revision ?? source.folders_revision, value });
    setResult(undefined);
    action.clear();
  };
  async function save() {
    if (!draft) return;
    const next = await saveAgentFolders(
      path,
      {
        folders: draft.value,
        targets: [
          {
            agent_id: source.agent_id,
            expected_folders_revision: draft.revision,
          },
        ],
      },
      await scopedSessionProof(path),
    );
    setResult(next);
    if (next.applied) {
      await refresh();
      setDraft(undefined);
    }
  }
  async function refreshDraft() {
    const latest = (await refresh())?.agents.find(
      (item) => item.agent_id === source.agent_id,
    );
    setDraft((value) =>
      latest?.folders_revision === value?.revision ? value : undefined,
    );
    setResult(undefined);
  }
  function discard() {
    setDraft(undefined);
    setResult(undefined);
    action.clear();
  }
  const others = settings.agents.filter(
    (item) => item.agent_id !== source.agent_id,
  );
  return (
    <>
      <AgentFoldersEditor
        inventory={settings.inventory}
        selected={selected}
        harness={harness}
        limit={source.max_folders}
        disabled={action.pending}
        onChange={edit ? update : undefined}
      />
      {showRepair && <p className="folder-stale">{t("folders.repair")}</p>}
      <div className="row operation-wrap">
        {edit && changed && (
          <Button
            size="sm"
            variant="primary"
            pending={action.pending}
            onClick={() => void action.run(save)}
          >
            {t("folders.save")}
          </Button>
        )}
        {edit && changed && (
          <Button size="sm" disabled={action.pending} onClick={discard}>
            {t("context.discard")}
          </Button>
        )}
        <Button
          size="sm"
          disabled={action.pending}
          onClick={() => void action.run(refreshDraft)}
        >
          {t("folders.refresh")}
        </Button>
        {edit && !!others.length && (
          <Button
            size="sm"
            disabled={changed || action.pending}
            onClick={() => setSync(true)}
          >
            {t("folders.sync")}
          </Button>
        )}
      </div>
      {edit && changed && !!others.length && (
        <p className="muted">{t("folders.saveBeforeSync")}</p>
      )}
      <ErrorState error={action.error} />
      {result && <BatchResult result={result} agents={[source]} />}
      {sync && (
        <SyncFolders
          path={path}
          source={source}
          settings={settings}
          close={() => setSync(false)}
          refresh={refresh}
        />
      )}
    </>
  );
}

function BatchResult({ result, agents }: { result: Result; agents: Agent[] }) {
  const { t } = useLocale();
  const names = new Map(agents.map((agent) => [agent.agent_id, agent.name]));
  return (
    <div className="stack" role={result.applied ? "status" : "alert"}>
      <strong>
        {t(result.applied ? "folders.applied" : "folders.notApplied")}
      </strong>
      <ul className="folder-list">
        {result.targets.flatMap(({ agent_id, status }) =>
          names.has(agent_id) ? (
            <li key={agent_id}>
              {names.get(agent_id)} · {t(statusLabels[status])}
            </li>
          ) : (
            []
          ),
        )}
      </ul>
    </div>
  );
}

function SyncFolders({
  path,
  source,
  settings,
  close,
  refresh,
}: {
  path: AgentPath;
  source: Agent;
  settings: Settings;
  close: () => void;
  refresh: () => Promise<Settings | undefined>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [paths, setPaths] = useState(
    () =>
      new Set(
        source.workspace_folders.filter(
          (path) => !source.stale_folders.includes(path),
        ),
      ),
  );
  const [targets, setTargets] = useState<Set<string>>(new Set());
  const [result, setResult] = useState<Result>();
  const [reviewed, setReviewed] = useState(settings.agents);
  const valid = new Set(
    settings.inventory.directories.map((folder) => folder.path),
  );
  const available = source.workspace_folders.filter((path) => valid.has(path));
  const folders = available.filter((path) => paths.has(path));
  const agents = reviewed.filter((item) => item.agent_id !== source.agent_id);
  const selected = agents.filter(
    (item) => targets.has(item.agent_id) && item.max_folders >= folders.length,
  );
  function toggle(set: Set<string>, value: string, checked: boolean) {
    const next = new Set(set);
    if (checked) next.add(value);
    else next.delete(value);
    return next;
  }
  async function submit() {
    const next = await saveAgentFolders(
      path,
      {
        folders,
        targets: selected.map(({ agent_id, folders_revision }) => ({
          agent_id,
          expected_folders_revision: folders_revision,
        })),
      },
      await scopedSessionProof(path),
    );
    setResult(next);
    if (next.applied) await refresh();
  }
  async function reload() {
    const next = await refresh();
    if (next) setReviewed(next.agents);
    setResult(undefined);
  }
  return (
    <Dialog
      open
      title={t("folders.sync")}
      kind="wide"
      close={close}
      dismissible={!action.pending}
      footer={
        <>
          <Button onClick={close} disabled={action.pending}>
            {t(result?.applied ? "common.done" : "common.cancel")}
          </Button>
          {result && !result.applied && (
            <Button
              disabled={action.pending}
              onClick={() => void action.run(reload)}
            >
              {t("folders.refresh")}
            </Button>
          )}
          {!result?.applied && (
            <Button
              variant="primary"
              pending={action.pending}
              disabled={!selected.length || !!result}
              onClick={() => void action.run(submit)}
            >
              {t("folders.replaceTargets")}
            </Button>
          )}
        </>
      }
    >
      <div className="stack folder-sync">
        <p>{t("folders.replaceExplanation")}</p>
        <fieldset className="stack" disabled={action.pending || !!result}>
          <legend>{t("folders.contentRange")}</legend>
          {available.map((path) => (
            <label className="folder-checkbox" key={path}>
              <Checkbox
                checked={paths.has(path)}
                onChange={(event) =>
                  setPaths(toggle(paths, path, event.currentTarget.checked))
                }
              />
              <code dir="ltr">{path}</code>
            </label>
          ))}
          {!folders.length && (
            <p className="folder-stale">{t("folders.clearTargets")}</p>
          )}
        </fieldset>
        <fieldset className="stack" disabled={action.pending || !!result}>
          <legend>{t("folders.targetRange")}</legend>
          <div>
            <Button
              size="sm"
              onClick={() =>
                setTargets(
                  new Set(
                    agents
                      .filter((item) => item.max_folders >= folders.length)
                      .map((item) => item.agent_id),
                  ),
                )
              }
            >
              {t("folders.selectCompatible")}
            </Button>
          </div>
          {agents.map((item) => {
            const compatible = item.max_folders >= folders.length;
            return (
              <label className="folder-checkbox" key={item.agent_id}>
                <Checkbox
                  disabled={!compatible}
                  checked={compatible && targets.has(item.agent_id)}
                  onChange={(event) =>
                    setTargets(
                      toggle(
                        targets,
                        item.agent_id,
                        event.currentTarget.checked,
                      ),
                    )
                  }
                />
                <span>
                  <strong>{item.name}</strong>
                  <span className="muted">
                    {t("folders.replaceCount", {
                      before: item.workspace_folders.length,
                      after: folders.length,
                    })}
                  </span>
                  {!compatible && (
                    <span className="folder-stale">
                      {t("folders.statusIncompatible")}
                    </span>
                  )}
                </span>
              </label>
            );
          })}
        </fieldset>
        <ErrorState error={action.error} />
        {result && <BatchResult result={result} agents={agents} />}
      </div>
    </Dialog>
  );
}
