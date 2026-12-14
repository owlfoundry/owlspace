import { useState } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ContextError,
  createInstruction,
  deleteInstruction,
  instructionFailure,
  instructionsQuery,
  updateInstruction,
  type ContextProof,
} from "../../api/agent-context";
import {
  cancelInstructionConflict,
  instructionEditingLocked,
  instructionIssue,
  instructionMovePlan,
  instructionTitleLimit,
  nextInstructionPosition,
  renderInstructionXml,
  scalarCount,
  selectedInstruction,
  type InstructionEditorState,
  type InstructionFields,
  type InstructionIntent,
  type InstructionItem,
} from "../../api/agent-context-model";
import {
  Button,
  CodeBlock,
  Dialog,
  ErrorState,
  Field,
  Icon,
  Input,
} from "../../components/ui";
import { SafeMarkdown } from "../../components/SafeMarkdown";
import { useLocale } from "../../i18n/provider";
import {
  Badge,
  Empty,
  MarkdownWorkbench,
  QueryState,
  useSelectionGuard,
  useWorkbenchAction,
  visibleInherited,
  type ModuleProps,
} from "./Workbench";

const blank: InstructionFields = { title: "", body: "", enabled: true };
const fieldsOf = ({ title, body, enabled }: InstructionFields) => ({
  title,
  body,
  enabled,
});

export function Instructions(
  props: ModuleProps & { orgName: string; workspaceName: string },
) {
  const { target, orgName, workspaceName } = props;
  const { t } = useLocale();
  return (
    <div className="context-flow">
      <p className="context-scope-line">
        {t(`context.instructionsScope.${target.layer}`, {
          name: target.layer === "workspace" ? workspaceName : orgName,
        })}
      </p>
      <InstructionEditor {...props} />
      <InstructionProjections {...props} />
    </div>
  );
}

function InstructionEditor({ target, canWrite, lock }: ModuleProps) {
  const { t, locale } = useLocale();
  const client = useQueryClient();
  const options = instructionsQuery(target);
  const query = useQuery(options);
  const [selection, setSelection] = useState<string | null>(null);
  const [editor, setEditor] = useState<InstructionEditorState>({
    draft: null,
    conflict: null,
  });
  const { draft, conflict } = editor;
  const [confirm, setConfirm] = useState<InstructionItem | null>(null);
  const action = useWorkbenchAction(lock);
  const guard = useSelectionGuard(!!draft, lock.pending || !!conflict);
  if (!query.data)
    return (
      <QueryState error={query.error} retry={() => void query.refetch()} />
    );
  const list = query.data;
  const selected = selectedInstruction(list.items, selection, editor);
  const creating = !!draft && !draft.base;
  const value = draft?.fields ?? (selected ? fieldsOf(selected) : blank);
  const format = (number: number) => number.toLocaleString(locale);
  const issue = draft && instructionIssue(value, list, draft.base?.id);
  const full =
    list.items.length >= list.max_items ||
    list.total_chars >= list.max_total_chars;
  const blocked = lock.pending || !!conflict;
  const editingLocked = instructionEditingLocked(conflict, lock.pending);
  const deleteTarget = conflict?.kind === "delete" ? conflict.item : null;

  function setDraft(draft: InstructionEditorState["draft"]) {
    setEditor((state) => ({ ...state, draft }));
  }
  function setConflict(conflict: InstructionEditorState["conflict"]) {
    setEditor((state) => ({ ...state, conflict }));
  }
  function cancelConflict() {
    action.clear();
    setEditor(cancelInstructionConflict);
  }

  function clearDraft() {
    setDraft(null);
    lock.setDirty("instructions", false);
  }
  function edit(fields: InstructionFields) {
    if (editingLocked) return;
    action.clear();
    if (creating) {
      setDraft({ fields });
      return;
    }
    const base = selected;
    if (!base) return;
    if (
      base.title === fields.title &&
      base.body === fields.body &&
      base.enabled === fields.enabled &&
      !conflict
    )
      clearDraft();
    else {
      setSelection(base.id);
      setDraft({ fields, base });
      lock.setDirty("instructions", true);
    }
  }
  function select(id: string) {
    guard.select(() => {
      action.clear();
      clearDraft();
      setSelection(id);
    });
  }
  function begin() {
    guard.select(() => {
      action.clear();
      setDraft({ fields: blank });
      lock.setDirty("instructions", true);
    });
  }
  async function latest(proof: ContextProof) {
    const response = await query.refetch({ throwOnError: true });
    proof();
    if (!response.data) throw new ContextError(404);
    return response.data;
  }
  function closeConfirm() {
    setConfirm(null);
    lock.setEditing(false);
  }
  function submit(intent: InstructionIntent, overwrite = false) {
    if (!canWrite || lock.pending) return;
    if (
      intent.kind === "save" &&
      (!draft || (!overwrite && (issue || conflict)))
    )
      return;
    void action.run(async (proof) => {
      // For explicit recovery, read the latest version under the same session proof.
      try {
        const observed = overwrite ? await latest(proof) : list;
        const find = (id: string) => {
          const item = observed.items.find((entry) => entry.id === id);
          if (!item) throw new ContextError(404);
          return item;
        };
        switch (intent.kind) {
          case "save": {
            if (!draft) return;
            const next = draft.base
              ? await updateInstruction(
                  target,
                  draft.base.id,
                  {
                    ...draft.fields,
                    expected_revision: overwrite
                      ? find(draft.base.id).revision
                      : draft.base.revision,
                  },
                  proof,
                )
              : await createInstruction(
                  target,
                  {
                    ...draft.fields,
                    position: nextInstructionPosition(observed.items),
                  },
                  proof,
                );
            proof();
            setSelection(next.id);
            clearDraft();
            break;
          }
          case "toggle":
            await updateInstruction(
              target,
              intent.item.id,
              {
                enabled: intent.enabled,
                expected_revision: overwrite
                  ? find(intent.item.id).revision
                  : intent.item.revision,
              },
              proof,
            );
            proof();
            break;
          case "move": {
            const plan = instructionMovePlan(observed.items, intent.move);
            if (!plan) throw new ContextError(404);
            for (const { id, revision, position } of plan) {
              await updateInstruction(
                target,
                id,
                { position, expected_revision: revision },
                proof,
              );
              proof();
            }
            const updated = await latest(proof);
            if (instructionMovePlan(updated.items, intent.move)?.length !== 0) {
              setConflict(intent);
              return;
            }
            break;
          }
          case "delete":
            await deleteInstruction(
              target,
              intent.item.id,
              overwrite ? find(intent.item.id).revision : intent.item.revision,
              proof,
            );
            proof();
            clearDraft();
            setSelection(null);
            break;
        }
        setConflict(null);
      } catch (error) {
        const stale = instructionFailure(error) === "revision";
        proof();
        if (stale || intent.kind === "move") setConflict(intent);
        if (!stale) throw error;
      } finally {
        // A multi-row move may have written some rows before a conflict.
        proof();
        closeConfirm();
        await client.invalidateQueries({
          queryKey: options.queryKey,
          exact: true,
        });
      }
    });
  }
  function reload() {
    void action.run(async (proof) => {
      const updated = await latest(proof);
      if (conflict?.kind === "save" || conflict?.kind === "delete") {
        const id = deleteTarget?.id ?? draft?.base?.id;
        if (!updated.items.some((item) => item.id === id)) setSelection(null);
        clearDraft();
      }
      setConflict(null);
    });
  }
  const counters = (count: number, max: number) =>
    t("context.instructionCount", { count: format(count), max: format(max) });

  return (
    <section className="context-instruction-workbench" aria-busy={lock.pending}>
      <div className="context-instruction-status context-resource-head">
        <div>
          <h2>{t("context.instructions")}</h2>
          <p className="context-counter">
            {t("context.instructionQuota", {
              items: counters(list.items.length, list.max_items),
              chars: counters(list.total_chars, list.max_total_chars),
            })}
          </p>
        </div>
        {canWrite && (
          <Button variant="primary" disabled={blocked || full} onClick={begin}>
            <Icon name="plus" />
            {t("context.newInstruction")}
          </Button>
        )}
      </div>
      {full && canWrite && (
        <p className="context-problem">{t("context.instructionQuotaFull")}</p>
      )}
      <ErrorState error={action.error} />
      {conflict && (
        <div className="context-conflict">
          <p role="alert">
            {deleteTarget
              ? t("context.instructionDeleteConflict", {
                  title: deleteTarget.title,
                })
              : t(draft ? "context.conflict" : "context.instructionConflict")}
          </p>
          <div className="context-actions">
            {conflict.kind !== "save" && (
              <Button
                size="sm"
                disabled={lock.pending}
                onClick={cancelConflict}
              >
                {t("common.cancel")}
              </Button>
            )}
            <Button size="sm" disabled={lock.pending} onClick={reload}>
              {t("context.reloadLatest")}
            </Button>
            <Button
              size="sm"
              disabled={lock.pending || (conflict.kind === "save" && !!issue)}
              onClick={() => submit(conflict, true)}
            >
              {t(
                conflict.kind === "delete"
                  ? "context.deleteLatestInstruction"
                  : conflict.kind === "save"
                    ? "context.overwrite"
                    : "context.instructionRetry",
              )}
            </Button>
          </div>
        </div>
      )}
      {list.items.length > 0 || draft || deleteTarget ? (
        <div className="context-instruction-split">
          <ul
            className="context-instruction-list"
            aria-label={t("context.instructionList")}
          >
            {creating && (
              <li className="context-instruction-new" aria-current="true">
                <Icon name="plus" />
                {t("context.newInstruction")}
              </li>
            )}
            {list.items.map((item, index) => (
              <li
                key={item.id}
                className="context-instruction-row"
                data-current={
                  (!creating && item.id === selected?.id) || undefined
                }
              >
                <button
                  type="button"
                  className="context-instruction-item"
                  aria-current={
                    (!creating && item.id === selected?.id) || undefined
                  }
                  disabled={blocked}
                  onClick={() => select(item.id)}
                >
                  <strong>{item.title}</strong>
                  <span>{item.body}</span>
                </button>
                <div className="context-instruction-meta">
                  {canWrite ? (
                    <EnableSwitch
                      item={item}
                      disabled={blocked || !!draft}
                      onChange={() =>
                        submit({ kind: "toggle", item, enabled: !item.enabled })
                      }
                    />
                  ) : (
                    <InstructionStatus enabled={item.enabled} />
                  )}
                  <Badge>
                    {t("context.revision", { revision: item.revision })}
                  </Badge>
                  {canWrite && (
                    <div className="context-instruction-order">
                      {([-1, 1] as const).map((direction) => {
                        const neighbor = list.items[index + direction];
                        const label = t(
                          direction === -1
                            ? "context.instructionMoveUp"
                            : "context.instructionMoveDown",
                          { title: item.title },
                        );
                        return (
                          <Button
                            key={direction}
                            size="sm"
                            variant="quiet"
                            className="context-instruction-arrow"
                            aria-label={label}
                            title={label}
                            data-up={direction === -1 || undefined}
                            disabled={!neighbor || blocked || !!draft}
                            onClick={() =>
                              neighbor &&
                              submit({
                                kind: "move",
                                move: {
                                  id: item.id,
                                  neighbor: neighbor.id,
                                  direction,
                                },
                              })
                            }
                          >
                            <Icon name="chevron" />
                          </Button>
                        );
                      })}
                    </div>
                  )}
                </div>
              </li>
            ))}
          </ul>
          {creating || selected ? (
            <div className="context-detail context-instruction-detail">
              <div className="context-detail-head">
                <h3>
                  {t(
                    creating
                      ? "context.newInstruction"
                      : "context.instructionDetails",
                  )}
                </h3>
                {canWrite ? (
                  <EnableSwitch
                    item={value}
                    disabled={editingLocked}
                    onChange={() => edit({ ...value, enabled: !value.enabled })}
                  />
                ) : (
                  selected && <InstructionStatus enabled={selected.enabled} />
                )}
              </div>
              {canWrite ? (
                <Field label={t("context.instructionTitle")}>
                  <Input
                    controlSize="full"
                    value={value.title}
                    disabled={editingLocked}
                    onChange={({ currentTarget }) =>
                      edit({ ...value, title: currentTarget.value })
                    }
                  />
                  <span className="context-counter">
                    {counters(scalarCount(value.title), instructionTitleLimit)}
                  </span>
                </Field>
              ) : (
                <h4 className="context-instruction-read-title">
                  {value.title}
                </h4>
              )}
              <MarkdownWorkbench
                key={creating ? "new" : selected?.id}
                body={value.body}
                label={t("context.instructionBody")}
                pending={editingLocked}
                {...(canWrite && {
                  onChange: (body: string) => edit({ ...value, body }),
                })}
              />
              {issue && (
                <p className="context-problem" role="alert">
                  {t(`context.instructionIssue.${issue}`, {
                    limit: format(
                      issue === "title"
                        ? instructionTitleLimit
                        : list.max_item_chars,
                    ),
                  })}
                </p>
              )}
              <div className="context-footer">
                <span className="context-counter">
                  {counters(scalarCount(value.body), list.max_item_chars)}
                </span>
                {canWrite && (
                  <div className="context-actions">
                    {selected && !creating && (
                      <Button
                        variant="quiet-danger"
                        disabled={blocked}
                        onClick={() => {
                          lock.setEditing(true);
                          setSelection(selected.id);
                          setConfirm(selected);
                        }}
                      >
                        {t("context.deleteInstruction")}
                      </Button>
                    )}
                    {draft && (
                      <Button
                        disabled={blocked}
                        onClick={() => {
                          action.clear();
                          clearDraft();
                        }}
                      >
                        {t("context.discard")}
                      </Button>
                    )}
                    <Button
                      variant="primary"
                      disabled={!draft || !!issue || blocked}
                      onClick={() => submit({ kind: "save" })}
                    >
                      {t("common.save")}
                    </Button>
                  </div>
                )}
              </div>
            </div>
          ) : (
            <Empty icon="sliders" title={t("context.instructionChoose")} />
          )}
        </div>
      ) : (
        <Empty
          icon="sliders"
          title={t("context.instructionsEmpty")}
          detail={t("context.instructionsHint")}
        />
      )}
      {guard.dialog}
      {confirm && (
        <Dialog
          open
          close={closeConfirm}
          title={t("context.deleteInstruction")}
          dismissible={!lock.pending}
        >
          <p>
            {t("context.deleteInstructionDetail", { title: confirm.title })}
          </p>
          <div className="dialog-actions">
            <Button disabled={lock.pending} onClick={closeConfirm}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              pending={lock.pending}
              onClick={() => submit({ kind: "delete", item: confirm })}
            >
              {t("context.deleteInstruction")}
            </Button>
          </div>
        </Dialog>
      )}
    </section>
  );
}

function InstructionStatus({ enabled }: { enabled: boolean }) {
  const { t } = useLocale();
  return (
    <span
      className="context-instruction-state"
      data-enabled={enabled || undefined}
    >
      {t(
        enabled ? "context.instructionEnabled" : "context.instructionDisabled",
      )}
    </span>
  );
}

function EnableSwitch({
  item,
  disabled,
  onChange,
}: {
  item: Pick<InstructionItem, "title" | "enabled">;
  disabled: boolean;
  onChange: () => void;
}) {
  const { t } = useLocale();
  return (
    <button
      type="button"
      className="context-instruction-switch"
      role="switch"
      aria-label={t("context.instructionToggle", {
        title: item.title || t("context.newInstruction"),
      })}
      aria-checked={item.enabled}
      disabled={disabled}
      onClick={onChange}
    >
      <InstructionStatus enabled={item.enabled} />
    </button>
  );
}

function InstructionProjections({ target, workspaceRead, lock }: ModuleProps) {
  const { t } = useLocale();
  const [inheritedOpen, setInheritedOpen] = useState(false);
  const [xmlOpen, setXmlOpen] = useState(false);
  const inherited = visibleInherited(target.layer, workspaceRead);
  const layers = [...inherited, target.layer];
  const queries = useQueries({
    queries: layers.map((layer) => ({
      ...instructionsQuery({ ...target, layer }),
      enabled: xmlOpen || (inheritedOpen && layer !== target.layer),
    })),
  });
  const sets = queries.map(({ data }) => data?.items);
  const projection =
    xmlOpen && sets.every((set) => set !== undefined)
      ? renderInstructionXml(sets)
      : undefined;
  const pending = queries.find((query) => !query.data);
  return (
    <>
      {inherited.length > 0 && (
        <details
          className="context-inherited"
          onToggle={({ currentTarget }) => setInheritedOpen(currentTarget.open)}
        >
          <summary
            onClick={(event) => {
              if (lock.locked()) event.preventDefault();
            }}
          >
            {t("context.inheritedInstructions")}
          </summary>
          {inheritedOpen && (
            <div className="context-inherited-body">
              {inherited.map((layer, index) => {
                const query = queries[index]!;
                const items = query.data?.items.filter((item) => item.enabled);
                return (
                  <section
                    key={layer}
                    className="context-inherited-layer context-instruction-inherited"
                  >
                    <h3>{t(layer)}</h3>
                    {items ? (
                      items.length ? (
                        items.map((item) => (
                          <details
                            className="context-inherited-item"
                            key={item.id}
                          >
                            <summary>
                              <strong>{item.title}</strong>
                              <span>{item.body}</span>
                            </summary>
                            <SafeMarkdown body={item.body} />
                          </details>
                        ))
                      ) : (
                        <p className="context-muted">
                          {t("context.instructionNoneEnabled")}
                        </p>
                      )
                    ) : (
                      <QueryState
                        error={query.error}
                        retry={() => void query.refetch()}
                      />
                    )}
                  </section>
                );
              })}
            </div>
          )}
        </details>
      )}
      <details
        className="context-inherited context-instruction-xml"
        onToggle={({ currentTarget }) => setXmlOpen(currentTarget.open)}
      >
        <summary
          onClick={(event) => {
            if (lock.locked()) event.preventDefault();
          }}
        >
          {t("context.instructionXml")}
        </summary>
        {xmlOpen && (
          <div className="context-inherited-body">
            <p className="context-muted">{t("context.instructionXmlScope")}</p>
            {projection ? (
              <>
                {projection.omitted > 0 && (
                  <p className="context-problem">
                    {t("context.instructionXmlOmitted", {
                      count: projection.omitted,
                    })}
                  </p>
                )}
                {projection.xml ? (
                  <div
                    inert={lock.pending}
                    className="context-instruction-code"
                    dir="ltr"
                  >
                    <CodeBlock key={projection.xml} code={projection.xml} />
                  </div>
                ) : (
                  <p className="context-muted">
                    {t("context.instructionNoneEnabled")}
                  </p>
                )}
              </>
            ) : (
              pending && (
                <QueryState
                  error={pending.error}
                  retry={() => void pending.refetch()}
                />
              )
            )}
          </div>
        )}
      </details>
    </>
  );
}
