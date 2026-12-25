import { Tooltip } from "../../components/ui/Tooltip";
import { readable } from "../../api/workspace";
import { ValidationError } from "../../i18n/validation-error";
import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ContextError,
  deleteMemory,
  memoriesQuery,
  memoryQuery,
  memorySaveConflict,
  revisionConflict,
  saveMemory,
  type ContextProof,
} from "../../api/agent-context";
import {
  memoryIssue,
  memoryLimits,
  memoryWriteBody,
  type MemoryFence,
  utf8Size,
  type RevisionDraft,
} from "../../api/agent-context-model";
import { formatBytes } from "../../api/format";
import type { Schema } from "../../api/session";
import {
  Button,
  EmptyState,
  ErrorState,
  Field,
  Icon,
  Input,
} from "../../components/ui";
import { ConfirmAction, Time } from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import { ContextGuide } from "./ContextGuide";
import {
  Badge,
  Conflict,
  MarkdownWorkbench,
  QueryState,
  useSelectionGuard,
  useWorkbenchAction,
  inheritedTargets,
  type ModuleProps,
} from "./Workbench";

export function useMemoryDraftLock(
  canWrite: boolean,
  lock: ModuleProps["lock"],
) {
  const [dirty, setLocalDirty] = useState(false);
  const { setDirty: setWorkbenchDirty, setEditing } = lock;
  const setDirty = useCallback(
    (dirty: boolean) => {
      setLocalDirty(dirty);
      if (canWrite) setWorkbenchDirty("memory", dirty);
    },
    [canWrite, setWorkbenchDirty],
  );
  const releaseEditor = useCallback(() => {
    if (!canWrite) return;
    setEditing(false);
    setDirty(false);
  }, [canWrite, setEditing, setDirty]);
  return { dirty, setDirty, releaseEditor };
}

type MemoryFile = Schema<"MemoryFile">;
type Summary = Schema<"MemoryFileSummary">;
type Selection =
  { kind: "file"; path: string } | { kind: "new"; path: string; key: number };
const indexPath = "MEMORY.md";
const sorted = (items: readonly Summary[]) =>
  [...items].sort((a, b) =>
    a.path === indexPath
      ? -1
      : b.path === indexPath
        ? 1
        : a.path.localeCompare(b.path),
  );

export function Memory(props: ModuleProps) {
  const { target, inheritanceWorkspace, lock } = props;
  const { t } = useLocale();
  const [expanded, setExpanded] = useState(false);
  const inherited = inheritedTargets(props);
  return (
    <div className="context-flow">
      <div className="context-resource-head">
        <p className="context-scope-line">{t("context.memoryIntro")}</p>
        {target.layer === "organization" && (
          <Badge>{t("context.orgMemoryBadge")}</Badge>
        )}
      </div>
      <MemoryWorkbench {...props} />
      {inherited.length > 0 && (
        <details
          className="context-inherited"
          onToggle={({ currentTarget }) => {
            if (!lock.pending) setExpanded(currentTarget.open);
          }}
        >
          <summary
            onClick={(event) => {
              if (lock.locked()) event.preventDefault();
            }}
          >
            {t("context.inheritedMemory")}
          </summary>
          {expanded && (
            <div className="context-inherited-body">
              {inherited.map((scope) => (
                <section className="context-inherited-layer" key={scope.layer}>
                  <div className="context-resource-head">
                    <h3>
                      {scope.layer === "workspace"
                        ? inheritanceWorkspace?.name
                        : t(scope.layer)}
                    </h3>
                    {scope.layer === "organization" && (
                      <Badge>{t("context.orgMemoryBadge")}</Badge>
                    )}
                  </div>
                  <MemoryWorkbench {...props} target={scope} canWrite={false} />
                </section>
              ))}
            </div>
          )}
        </details>
      )}
    </div>
  );
}

function MemoryWorkbench(props: ModuleProps) {
  const { target, canWrite, lock } = props;
  const { locale, t } = useLocale();
  const list = useQuery(memoriesQuery(target));
  const newKey = useRef(0);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [filter, setFilter] = useState("");
  const { dirty, setDirty, releaseEditor } = useMemoryDraftLock(canWrite, lock);
  const guard = useSelectionGuard(dirty, lock.pending);
  const select = (next: Selection | null) =>
    guard.select(() => {
      setSelection(next);
      setDirty(false);
    });
  const data = readable(list);
  if (!data)
    return <QueryState error={list.error} retry={() => void list.refetch()} />;
  const items = sorted(data);
  const full = items.length >= memoryLimits.count;
  const newFile = (path: string) =>
    select({ kind: "new", path, key: ++newKey.current });
  if (!items.length && !selection)
    return (
      <div className="context-empty">
        <EmptyState
          variant="section"
          title={t("context.memoryEmpty")}
          {...(canWrite && { detail: t("context.memoryHint") })}
        >
          {canWrite && (
            <>
              <Button
                variant="primary"
                disabled={lock.pending}
                onClick={() => newFile(indexPath)}
              >
                {t("context.createIndex")}
              </Button>
              <Button disabled={lock.pending} onClick={() => newFile("")}>
                {t("context.newFile")}
              </Button>
            </>
          )}
        </EmptyState>
        {canWrite && !list.error && <ContextGuide tab="memory" />}
      </div>
    );
  return (
    <div className={`context-master ${selection ? "context-has-detail" : ""}`}>
      <aside
        className="context-master-menu"
        aria-label={t("context.memoryFiles")}
      >
        <div className="context-menu-heading">
          <h3>{t("context.memoryFiles")}</h3>
          {canWrite && (
            <Button
              variant="quiet"
              size="sm"
              disabled={lock.pending || full}
              icon={<Icon name="plus" />}
              onClick={() => newFile("")}
            >
              {t("context.newFile")}
            </Button>
          )}
        </div>
        {items.length > 5 && (
          <div className="context-list-search">
            <Input
              type="search"
              controlSize="full"
              aria-label={t("context.filterFiles")}
              placeholder={t("context.filterFiles")}
              value={filter}
              disabled={lock.pending}
              onChange={({ currentTarget }) => setFilter(currentTarget.value)}
            />
          </div>
        )}
        <ul className="context-list">
          {items
            .filter(({ path }) =>
              path.toLocaleLowerCase().includes(filter.toLocaleLowerCase()),
            )
            .map(({ path }) => (
              <li key={path}>
                <Tooltip
                  text={
                    path === indexPath
                      ? t("context.memoryInjection", {
                          size: formatBytes(memoryLimits.injected, locale),
                          count: memoryLimits.summaries,
                        })
                      : undefined
                  }
                  describe
                >
                  <button
                    type="button"
                    aria-current={
                      selection?.kind === "file" && selection.path === path
                        ? "true"
                        : undefined
                    }
                    disabled={lock.pending}
                    onClick={() => {
                      if (selection?.path !== path || selection.kind !== "file")
                        select({ kind: "file", path });
                    }}
                  >
                    <Icon name="file" />
                    <span className="context-list-copy">
                      <strong>{path}</strong>
                      {path === indexPath && (
                        <Badge>
                          {t("context.autoInject", {
                            size: formatBytes(memoryLimits.injected, locale),
                          })}
                        </Badge>
                      )}
                    </span>
                  </button>
                </Tooltip>
              </li>
            ))}
        </ul>
        <div className="context-quota">
          {t("context.memoryQuota", {
            count: items.length,
            limit: memoryLimits.count,
            used: formatBytes(
              items.reduce((sum, { byte_len }) => sum + byte_len, 0),
              locale,
            ),
            total: formatBytes(memoryLimits.total, locale),
          })}
        </div>
      </aside>
      <div className="context-master-detail">
        {selection ? (
          <>
            <Button
              className="context-mobile-back"
              variant="quiet"
              size="sm"
              disabled={lock.pending}
              onClick={() => select(null)}
            >
              {t("context.backToFiles")}
            </Button>
            {selection.kind === "new" ? (
              <MemoryEditor
                key={`new:${selection.key}`}
                {...props}
                initialPath={selection.path}
                items={items}
                setDirty={setDirty}
                releaseEditor={releaseEditor}
                close={() => setSelection(null)}
                open={(path) => setSelection({ kind: "file", path })}
              />
            ) : (
              <MemoryDetail
                key={selection.path}
                {...props}
                path={selection.path}
                items={items}
                setDirty={setDirty}
                releaseEditor={releaseEditor}
                close={() => setSelection(null)}
                open={(path) => setSelection({ kind: "file", path })}
              />
            )}
          </>
        ) : (
          <EmptyState variant="section" title={t("context.chooseFile")} />
        )}
      </div>
      {guard.dialog}
    </div>
  );
}

type EditorProps = ModuleProps & {
  items: Summary[];
  setDirty: (_dirty: boolean) => void;
  releaseEditor: () => void;
  close: () => void;
  open: (_path: string) => void;
};
function MemoryDetail({ path, ...props }: EditorProps & { path: string }) {
  const query = useQuery(memoryQuery(props.target, path));
  const current = readable(query);
  if (!current)
    return (
      <QueryState error={query.error} retry={() => void query.refetch()} />
    );
  return <MemoryEditor {...props} initialPath={path} current={current} />;
}

type MemoryEditorProps = EditorProps & {
  initialPath: string;
  current?: MemoryFile;
};

export function useMemoryDraft({
  target,
  lock,
  canWrite,
  items,
  initialPath,
  current,
  setDirty,
  close,
  open,
}: Omit<MemoryEditorProps, "releaseEditor">) {
  const client = useQueryClient();
  const [draft, setDraft] = useState<
    | (RevisionDraft<{
        path: string;
        content: string;
      }> & { fileId?: string })
    | null
  >(current ? null : { value: { path: initialPath, content: "" } });
  const [duplicate, setDuplicate] = useState(false);
  const action = useWorkbenchAction(lock);
  const value = draft?.value ?? {
    path: initialPath,
    content: current?.content ?? "",
  };
  const problem =
    draft && memoryIssue(value.path, value.content, items, !current);
  const addFile = !current;
  const changed =
    !!draft &&
    (addFile ||
      draft.value.content !== current.content ||
      draft.revision !== current.revision ||
      draft.fileId !== current.file_id);
  const update = (next: typeof value) => {
    if (addFile && next.path !== value.path) {
      setDuplicate(false);
      setDraft({ value: next });
      action.clear();
    } else {
      setDraft({
        ...draft,
        value: next,
        ...(!draft &&
          current && { revision: current.revision, fileId: current.file_id }),
      });
    }
    setDirty(
      addFile
        ? next.path !== initialPath || !!next.content
        : next.content !== current.content ||
            (draft?.revision !== undefined &&
              (draft.revision !== current.revision ||
                draft.fileId !== current.file_id)),
    );
  };
  const listKey = memoriesQuery(target).queryKey;
  function discard() {
    setDuplicate(false);
    setDirty(false);
    action.clear();
    if (current) setDraft(null);
    else close();
  }
  async function latest(proof: ContextProof) {
    const found = await client
      .fetchQuery({ ...memoryQuery(target, value.path), staleTime: 0 })
      .catch((error: unknown) => {
        if (!(
          addFile &&
          duplicate &&
          error instanceof ContextError &&
          error.status === 404
        ))
          throw error;
      });
    proof();
    if (!found) {
      setDraft({ value });
      setDuplicate(false);
      await client.invalidateQueries({ queryKey: listKey, exact: true });
    }
    return found;
  }
  function put(overwrite: boolean) {
    if (!canWrite || !draft || problem || !changed || lock.pending) return;
    return action.run(async (proof) => {
      let fence =
        draft.fileId && draft.revision !== undefined
          ? { file_id: draft.fileId, revision: draft.revision }
          : undefined;
      if (overwrite) {
        const found = await latest(proof);
        if (!found) return;
        if (fence && found.file_id !== fence.file_id) {
          throw new ValidationError("context.memoryReplaced");
        }
        fence = found;
      }
      try {
        const saved = await saveMemory(
          target,
          memoryWriteBody(value, fence),
          proof,
        );
        const detailKey = memoryQuery(target, saved.path).queryKey;
        await client.cancelQueries({ queryKey: detailKey, exact: true });
        proof();
        client.setQueryData(detailKey, saved);
        setDraft(null);
        setDuplicate(false);
        setDirty(false);
        open(saved.path);
        await client.invalidateQueries({ queryKey: listKey, exact: true });
      } catch (error) {
        if (!memorySaveConflict(error)) throw error;
        setDuplicate(
          error instanceof ContextError && error.code === "memory_exists",
        );
        setDraft({ ...draft, conflict: "save" });
      }
    });
  }
  function reload() {
    return action.run(async (proof) => {
      const found = await latest(proof);
      if (!found) return;
      setDraft(null);
      setDuplicate(false);
      setDirty(false);
      open(found.path);
      await client.invalidateQueries({ queryKey: listKey, exact: true });
    });
  }
  return {
    value,
    draft,
    setDraft,
    duplicate,
    error: action.error,
    addFile,
    changed,
    problem,
    update,
    discard,
    put,
    reload,
  };
}

function MemoryEditor(props: MemoryEditorProps) {
  const { target, lock, canWrite, current, setDirty, releaseEditor, close } =
    props;
  const { locale, t } = useLocale();
  const client = useQueryClient();
  useEffect(() => releaseEditor, [releaseEditor]);
  const [confirmFence, setConfirmFence] = useState<MemoryFence>();
  const {
    value,
    draft,
    setDraft,
    duplicate,
    error,
    addFile,
    changed,
    problem,
    update,
    discard,
    put,
    reload,
  } = useMemoryDraft(props);
  const closeConfirm = () => {
    setConfirmFence(undefined);
    lock.setEditing(false);
  };
  return (
    <section className="context-detail" aria-busy={lock.pending}>
      <div className="context-detail-head">
        <h3>{current?.path ?? t("context.newFile")}</h3>
        {current && (
          <div className="context-actions">
            <Badge>
              {t("context.revision", {
                revision: draft?.revision ?? current.revision,
              })}
            </Badge>
            <Time value={current.updated_at} />
          </div>
        )}
      </div>
      {addFile && (
        <Field label={t("context.path")}>
          <Input
            value={value.path}
            disabled={lock.pending}
            controlSize="full"
            onChange={({ currentTarget }) =>
              update({ ...value, path: currentTarget.value })
            }
          />
        </Field>
      )}
      <MarkdownWorkbench
        body={value.content}
        label={t("context.memoryContent")}
        pending={lock.pending}
        {...(canWrite && {
          onChange: (content: string) => update({ ...value, content }),
        })}
      />
      {problem && changed && !!value.path && (
        <p className="context-problem" role="alert">
          {t(`context.${problem}`)}
        </p>
      )}
      <ErrorState error={error} />
      {draft?.conflict && (
        <Conflict
          kind={draft.conflict}
          {...(duplicate && { message: t("context.memoryCreateConflict") })}
          pending={lock.pending}
          reload={() => void reload()}
          {...(!problem && { overwrite: () => void put(true) })}
        />
      )}
      <div className="context-footer">
        <span className="context-counter">
          {formatBytes(utf8Size(value.content), locale)} /{" "}
          {formatBytes(memoryLimits.file, locale)}
        </span>
        {canWrite && (
          <div className="context-actions">
            {current && (
              <Button
                variant="quiet-danger"
                disabled={lock.pending || !!draft?.conflict}
                onClick={() => {
                  lock.setEditing(true);
                  setConfirmFence({
                    file_id: draft?.fileId ?? current.file_id,
                    revision: draft?.revision ?? current.revision,
                  });
                }}
              >
                {t("context.deleteFile")}
              </Button>
            )}
            {draft && (
              <Button disabled={lock.pending} onClick={discard}>
                {t("context.discard")}
              </Button>
            )}
            <Button
              variant="primary"
              pending={lock.pending}
              disabled={!changed || !!problem || !!draft?.conflict}
              onClick={() => void put(false)}
            >
              {t("common.save")}
            </Button>
          </div>
        )}
      </div>
      {canWrite && confirmFence !== undefined && current && (
        <ConfirmAction
          title={t("context.deleteFile")}
          detail={t("context.deleteFileDetail", { name: current.path })}
          label={t("context.deleteFile")}
          close={closeConfirm}
          perform={() =>
            lock.run(async (proof) => {
              try {
                await deleteMemory(target, current.path, confirmFence, proof);
                proof();
              } catch (error) {
                if (!revisionConflict(error)) throw error;
                setDraft({
                  ...(draft ?? {
                    value,
                    revision: confirmFence.revision,
                    fileId: confirmFence.file_id,
                  }),
                  conflict: "delete",
                });
                return;
              }
              setDirty(false);
              closeConfirm();
              close();
              client.removeQueries({
                queryKey: memoryQuery(target, current.path).queryKey,
                exact: true,
              });
              await client.invalidateQueries({
                queryKey: memoriesQuery(target).queryKey,
                exact: true,
              });
            })
          }
        />
      )}
    </section>
  );
}
