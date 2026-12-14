import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { instructionsQuery, saveInstructions } from "../../api/agent-context";
import {
  instructionLimit,
  scalarCount,
  type ContextTarget,
} from "../../api/agent-context-model";
import { Button, ErrorState } from "../../components/ui";
import { SafeMarkdown } from "../../components/SafeMarkdown";
import { useLocale } from "../../i18n/provider";
import {
  Conflict,
  Empty,
  MarkdownWorkbench,
  QueryState,
  useWorkbenchAction,
  visibleInherited,
  type ModuleProps,
} from "./Workbench";

export function Instructions(
  props: ModuleProps & { orgName: string; workspaceName: string },
) {
  const { target, workspaceRead, orgName, workspaceName, lock } = props;
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const inherited = visibleInherited(target.layer, workspaceRead);
  return (
    <div className="context-flow">
      <p className="context-scope-line">
        {t(`context.instructionsScope.${target.layer}`, {
          name: target.layer === "workspace" ? workspaceName : orgName,
        })}
      </p>
      <InstructionEditor {...props} />
      {inherited.length > 0 && (
        <details
          className="context-inherited"
          onToggle={({ currentTarget }) => setExpanded(currentTarget.open)}
        >
          <summary
            onClick={(event) => {
              if (lock.locked()) event.preventDefault();
            }}
          >
            {t("context.inheritedInstructions")}
          </summary>
          {expanded && (
            <div className="context-inherited-body">
              {inherited.map((layer) => (
                <InheritedInstructions
                  key={layer}
                  target={{ ...target, layer }}
                />
              ))}
            </div>
          )}
        </details>
      )}
      {lock.pending && (
        <div className="sr-only" role="status">
          {t("auth.saving")}
        </div>
      )}
    </div>
  );
}

function InheritedInstructions({ target }: { target: ContextTarget }) {
  const { t } = useLocale();
  const query = useQuery(instructionsQuery(target));
  return (
    <section className="context-inherited-layer">
      <h3>{t(target.layer)}</h3>
      {query.data ? (
        query.data.instructions ? (
          <SafeMarkdown body={query.data.instructions} />
        ) : (
          <p className="context-muted">{t("context.instructionsEmpty")}</p>
        )
      ) : (
        <QueryState error={query.error} retry={() => void query.refetch()} />
      )}
    </section>
  );
}

function InstructionEditor({ target, lock, canWrite }: ModuleProps) {
  const { t } = useLocale();
  const client = useQueryClient();
  const options = instructionsQuery(target);
  const query = useQuery(options);
  const [draft, setDraft] = useState<{
    base: string;
    body: string;
    conflict?: boolean;
  } | null>(null);
  const action = useWorkbenchAction(lock);
  if (!query.data)
    return (
      <QueryState error={query.error} retry={() => void query.refetch()} />
    );
  const saved = query.data.instructions;
  const limit = instructionLimit(target.layer);
  const length = draft ? scalarCount(draft.body) : 0;
  const invalid = !!draft && (length > limit || draft.body.includes("\0"));
  const dirty = !!draft && draft.body !== draft.base;
  const edit = () => {
    action.clear();
    setDraft({ base: saved, body: saved });
  };
  async function readLatest() {
    return (
      (await query.refetch({ throwOnError: true })).data?.instructions ?? ""
    );
  }
  function save(overwrite: boolean) {
    if (!canWrite || !draft || !dirty || invalid || lock.pending) return;
    void action.run(async (proof) => {
      const latest = await readLatest();
      if (!overwrite && latest !== draft.base) {
        setDraft({ ...draft, conflict: true });
        return;
      }
      await saveInstructions(target, draft.body, proof);
      proof();
      client.setQueryData(options.queryKey, { instructions: draft.body });
      setDraft(null);
      lock.setDirty("instructions", false);
    });
  }
  if (!draft || !canWrite)
    return (
      <>
        {!saved ? (
          <Empty
            icon="sliders"
            title={t("context.instructionsEmpty")}
            detail={t("context.instructionsHint")}
          >
            {canWrite && (
              <Button variant="primary" disabled={lock.pending} onClick={edit}>
                {t("context.writeInstructions")}
              </Button>
            )}
          </Empty>
        ) : (
          <section className="context-panel context-instructions">
            <MarkdownWorkbench
              key="saved"
              body={saved}
              label={t("context.instructions")}
              pending={lock.pending}
            />
            {canWrite && (
              <div className="context-footer">
                <Button
                  variant="primary"
                  disabled={lock.pending}
                  onClick={edit}
                >
                  {t("context.editInstructions")}
                </Button>
              </div>
            )}
          </section>
        )}
      </>
    );
  return (
    <section
      className="context-panel context-instructions"
      aria-busy={lock.pending}
    >
      <MarkdownWorkbench
        key="draft"
        body={draft.body}
        onChange={(body) => {
          setDraft({ ...draft, body });
          lock.setDirty("instructions", body !== draft.base);
        }}
        label={t("context.instructions")}
        pending={lock.pending}
      />
      {invalid && (
        <p className="context-problem" role="alert">
          {t("context.instructionLimit", { limit: limit.toLocaleString() })}
        </p>
      )}
      <ErrorState error={action.error} />
      {draft.conflict && (
        <Conflict
          kind="save"
          pending={lock.pending}
          reload={() =>
            void action.run(async (proof) => {
              const body = await readLatest();
              proof();
              setDraft({ base: body, body });
              lock.setDirty("instructions", false);
            })
          }
          {...(!invalid && dirty && { overwrite: () => save(true) })}
        />
      )}
      <div className="context-footer">
        <span className="context-counter">
          {length.toLocaleString()} / {limit.toLocaleString()}
        </span>
        <div className="context-actions">
          <Button
            disabled={lock.pending}
            onClick={() => {
              action.clear();
              setDraft(null);
              lock.setDirty("instructions", false);
            }}
          >
            {t("context.discard")}
          </Button>
          <Button
            variant="primary"
            pending={lock.pending}
            disabled={!dirty || invalid || !!draft.conflict}
            onClick={() => save(false)}
          >
            {t("common.save")}
          </Button>
        </div>
      </div>
    </section>
  );
}
