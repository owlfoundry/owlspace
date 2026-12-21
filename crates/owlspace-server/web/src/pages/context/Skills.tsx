import { readable } from "../../api/workspace";
import { useMemo, useRef, useState, type DragEvent } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  createSkill,
  deleteSkill,
  fetchSkill,
  revisionConflict,
  skillQuery,
  skillsQuery,
  updateSkill,
  type ContextProof,
} from "../../api/agent-context";
import {
  markDraftConflict,
  packSkillFiles,
  readSkillFile,
  relativePath,
  skillFileFromBytes,
  skillFilesIssue,
  skillFileSize,
  skillLimits,
  skillOverrides,
  skillPackageSize,
  type ContextLayer,
  type RevisionDraft,
  type SkillFile,
} from "../../api/agent-context-model";
import {
  skillFrontmatterIssue,
  skillTemplate,
} from "../../api/agent-context-frontmatter";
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
import { InlineFileTrigger } from "../../components/ui/FilePicker";
import { ConfirmAction } from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import { ContextGuide } from "./ContextGuide";
import { ValidationError } from "../../i18n/validation-error";
import {
  Badge,
  contextLayerTarget,
  inheritedTargets,
  Conflict,
  MarkdownWorkbench,
  QueryState,
  useSelectionGuard,
  useWorkbenchAction,
  type ModuleProps,
} from "./Workbench";

type Summary = Schema<"SkillSummary">;
type Detail = Schema<"SkillDetail">;
type Selection =
  | { kind: "new"; files: SkillFile[]; key: number }
  | { kind: "skill"; skill: Summary };
const root = "SKILL.md";
const textFile = (path: string, text = ""): SkillFile => ({
  path,
  text,
  kind: "text",
});

export function Skills(props: ModuleProps) {
  const { target, lock, canWrite, inheritanceWorkspace } = props;
  const { t } = useLocale();
  const list = useQuery(skillsQuery(target));
  const inheritedQueries = useQueries({
    queries: inheritedTargets(props).map(skillsQuery),
  });
  const newKey = useRef(0);
  const [selection, setSelection] = useState<Selection | null>(null);
  const [dirty, setLocalDirty] = useState(false);
  const setDirty = (dirty: boolean) => {
    setLocalDirty(dirty);
    lock.setDirty("skills", dirty);
  };
  const [inherit, setInherit] = useState(false);
  const { select, dialog } = useSelectionGuard(dirty, lock.pending);
  const action = useWorkbenchAction(lock);
  const template = () =>
    textFile(root, skillTemplate(t("context.skillTemplate")));
  const choose = (next: Selection | null) =>
    select(() => {
      action.clear();
      setSelection(next);
      setDirty(false);
    });
  const local = readable(list);
  if (!local)
    return <QueryState error={list.error} retry={() => void list.refetch()} />;
  const inherited = inheritedQueries.flatMap((query) => readable(query) ?? []);
  const related = skillOverrides([...local, ...inherited]);
  const room = local.length < skillLimits.count;
  const create = () =>
    choose({ kind: "new", files: [template()], key: ++newKey.current });
  function importNew(files: File[]) {
    if (!canWrite || !room || lock.pending) return;
    select(
      () =>
        void action.run(async () => {
          const extras = files.some((file) => file.name === root)
            ? []
            : [template()];
          setSelection({
            kind: "new",
            key: ++newKey.current,
            files: await importFiles(files, extras),
          });
          setDirty(true);
        }),
    );
  }
  const selectedTarget =
    selection?.kind === "skill"
      ? contextLayerTarget(target, selection.skill.scope, inheritanceWorkspace)
      : null;
  const selected = selection?.kind === "skill" ? selection.skill : null;
  function open(skill: Summary) {
    if (selected?.id !== skill.id) choose({ kind: "skill", skill });
  }
  const picker = (
    <InlineFileTrigger
      disabled={lock.pending || !room}
      label={t("context.importFiles")}
      text={t("context.importFiles")}
      onFiles={importNew}
    />
  );
  return (
    <div className="context-flow">
      <p className="context-scope-line">
        {t("context.skillsIntro")} · {t("context.staticOverrides")}
      </p>
      <ErrorState error={action.error} />
      {!local.length && !selection && (
        <div
          className="context-empty"
          onDragOver={canWrite ? allowDrop : undefined}
          onDrop={
            canWrite
              ? (event) => {
                  const files = dropped(event);
                  if (files.length) importNew(files);
                }
              : undefined
          }
        >
          <EmptyState
            variant="section"
            title={t("context.skillsEmpty")}
            {...(canWrite && { detail: t("context.skillsHint") })}
          >
            {canWrite && (
              <>
                <Button
                  variant="primary"
                  disabled={lock.pending}
                  onClick={create}
                >
                  {t("context.newSkill")}
                </Button>
                {picker}
              </>
            )}
          </EmptyState>
          {canWrite && !list.error && !action.error && (
            <ContextGuide tab="skills" />
          )}
        </div>
      )}
      {(local.length > 0 || selection) && (
        <div
          className={`context-master context-skill-master ${selection ? "context-has-detail" : ""}`}
        >
          <aside
            className="context-master-menu"
            aria-label={t("context.skills")}
          >
            <div className="context-menu-heading">
              <h3>{t("context.skills")}</h3>
              {canWrite && (
                <Button
                  variant="quiet"
                  size="sm"
                  disabled={lock.pending || !room}
                  icon={<Icon name="plus" />}
                  onClick={create}
                >
                  {t("context.newSkill")}
                </Button>
              )}
            </div>
            <SkillRows
              rows={local}
              selected={selected?.id}
              open={open}
              related={related}
              pending={lock.pending}
            />
            {inheritedQueries.length > 0 && (
              <>
                <Button
                  className="context-inherited-toggle"
                  variant="quiet"
                  size="sm"
                  disabled={lock.pending}
                  aria-expanded={inherit}
                  onClick={() => setInherit(!inherit)}
                  icon={<Icon name="chevron" />}
                >
                  {t("context.inheritedSkills")}
                </Button>
                {inherit && (
                  <div className="context-inherited-skills">
                    {inheritanceWorkspace && (
                      <p className="muted">{inheritanceWorkspace.name}</p>
                    )}
                    {inheritedQueries
                      .filter((query) => !readable(query))
                      .map((query, i) => (
                        <QueryState
                          key={i}
                          error={query.error}
                          retry={() => void query.refetch()}
                        />
                      ))}
                    {inherited.length > 0 ? (
                      <SkillRows
                        rows={inherited}
                        selected={selected?.id}
                        open={open}
                        related={related}
                        pending={lock.pending}
                      />
                    ) : (
                      inheritedQueries.every((query) => readable(query)) && (
                        <p className="context-muted">
                          {t("context.noInheritedSkills")}
                        </p>
                      )
                    )}
                  </div>
                )}
              </>
            )}
            <div className="context-quota">
              {t("context.skillQuota", {
                count: local.length,
                limit: skillLimits.count,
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
                  onClick={() => choose(null)}
                >
                  {t("context.backToSkills")}
                </Button>
                {selection.kind === "new" ? (
                  <SkillEditor
                    {...props}
                    key={`new:${selection.key}`}
                    initial={selection.files}
                    setDirty={setDirty}
                    close={() => setSelection(null)}
                    open={(skill) => setSelection({ kind: "skill", skill })}
                  />
                ) : (
                  selectedTarget && (
                    <SkillDetail
                      {...props}
                      key={selection.skill.id}
                      target={selectedTarget}
                      canWrite={
                        canWrite && selection.skill.scope === target.layer
                      }
                      id={selection.skill.id}
                      setDirty={setDirty}
                      close={() => setSelection(null)}
                      open={(skill) => setSelection({ kind: "skill", skill })}
                    />
                  )
                )}
              </>
            ) : (
              <EmptyState variant="section" title={t("context.chooseSkill")} />
            )}
          </div>
        </div>
      )}
      {!local.length && !selection && inheritedQueries.length > 0 && (
        <details
          className="context-inherited"
          onToggle={({ currentTarget }) => setInherit(currentTarget.open)}
        >
          <summary
            onClick={(event) => {
              if (lock.locked()) event.preventDefault();
            }}
          >
            {t("context.inheritedSkills")}
          </summary>
          {inherit && (
            <div className="context-inherited-body">
              {inheritedQueries
                .filter((query) => !readable(query))
                .map((query, i) => (
                  <QueryState
                    key={i}
                    error={query.error}
                    retry={() => void query.refetch()}
                  />
                ))}
              {inherited.length > 0 ? (
                <SkillRows
                  rows={inherited}
                  selected={undefined}
                  open={open}
                  related={related}
                  pending={lock.pending}
                />
              ) : (
                inheritedQueries.every((query) => readable(query)) && (
                  <p className="context-muted">
                    {t("context.noInheritedSkills")}
                  </p>
                )
              )}
            </div>
          )}
        </details>
      )}
      {dialog}
    </div>
  );
}

function SkillRows({
  rows,
  selected,
  open,
  related,
  pending,
}: {
  rows: Summary[];
  selected: string | undefined;
  open: (_skill: Summary) => void;
  related: ReturnType<typeof skillOverrides<Summary>>;
  pending: boolean;
}) {
  const { locale, t } = useLocale();
  return (
    <ul className="context-list context-skill-list">
      {rows.map((skill) => {
        const status = related.get(skill.id);
        return (
          <li key={skill.id}>
            <button
              type="button"
              aria-current={selected === skill.id ? "true" : undefined}
              disabled={pending}
              onClick={() => open(skill)}
            >
              <Icon name="folder" />
              <span className="context-list-copy">
                <strong>{skill.slug}</strong>
                <span className="context-description">{skill.description}</span>
                <span className="context-list-meta">
                  {t("context.skillSummary", {
                    count: skill.file_count,
                    size: formatBytes(skill.total_bytes, locale),
                    revision: skill.revision,
                  })}
                </span>
                <span className="context-row-badges">
                  <Badge>{t(skill.scope)}</Badge>
                  {status?.winner.id !== skill.id && status && (
                    <Badge>
                      {t(`context.shadowed.${status.winner.scope}`)}
                    </Badge>
                  )}
                  {status?.winner.id === skill.id &&
                    status.overridden.map(({ scope }) => (
                      <Badge key={scope}>
                        {t(`context.overrides.${scope}`)}
                      </Badge>
                    ))}
                </span>
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

const localPath = (file: File) => file.webkitRelativePath || file.name;
function allowDrop(event: DragEvent) {
  if (event.dataTransfer.types.includes("Files")) event.preventDefault();
}
function dropped(event: DragEvent) {
  if (!event.dataTransfer.types.includes("Files")) return [];
  event.preventDefault();
  return Array.from(event.dataTransfer.files);
}

async function importFiles(inputs: File[], files: SkillFile[]) {
  const paths = inputs.map(localPath);
  if (files.length + inputs.length > skillLimits.files)
    throw new ValidationError("context.skillFileCount");
  if (paths.some((path) => !relativePath(path, skillLimits.path)))
    throw new ValidationError("context.skillFilePath");
  if (
    new Set([...files.map(({ path }) => path), ...paths]).size !==
    files.length + paths.length
  )
    throw new ValidationError("context.skillDuplicatePath");
  if (inputs.some(({ size }) => size > skillLimits.file))
    throw new ValidationError("context.skillFileSize");
  if (
    skillPackageSize(files) + inputs.reduce((sum, { size }) => sum + size, 0) >
    skillLimits.total
  )
    throw new ValidationError("context.skillTotal");
  const imported = await Promise.all(
    inputs.map(async (file) =>
      skillFileFromBytes(
        localPath(file),
        new Uint8Array(await file.arrayBuffer()),
      ),
    ),
  );
  const result = [...files, ...imported];
  if (!result.some((file) => file.path === root && file.kind === "text"))
    throw new ValidationError("context.skillRoot");
  return result;
}

type EditorProps = ModuleProps & {
  setDirty: (_dirty: boolean) => void;
  close: () => void;
  open: (_skill: Summary) => void;
};
function SkillDetail({ id, ...props }: EditorProps & { id: string }) {
  const query = useQuery(skillQuery(props.target, id));
  const current = readable(query);
  if (!current)
    return (
      <QueryState error={query.error} retry={() => void query.refetch()} />
    );
  return <SkillEditor {...props} current={current} />;
}

function SkillEditor({
  target,
  lock,
  canWrite,
  current,
  initial,
  setDirty,
  close,
  open,
}: EditorProps & { current?: Detail; initial?: SkillFile[] }) {
  const { locale, t } = useLocale();
  const client = useQueryClient();
  const [draft, setDraft] = useState<RevisionDraft<SkillFile[]> | null>(
    initial ? { value: initial } : null,
  );
  const [active, setActive] = useState(root);
  const [pathEntry, setPathEntry] = useState<{
    kind: "add" | "rename";
    path: string;
  } | null>(null);
  const [confirmRevision, setConfirmRevision] = useState<number>();
  const action = useWorkbenchAction(lock);
  const savedFiles = useMemo(
    () => current?.files.map(readSkillFile) ?? [],
    [current?.files],
  );
  const files = draft?.value ?? savedFiles;
  const file =
    files.find(({ path }) => path === active) ??
    files.find(({ path }) => path === root);
  const rootFile = files.find(({ path }) => path === root);
  const problem = draft
    ? (skillFilesIssue(files) ??
      (rootFile?.kind === "text"
        ? skillFrontmatterIssue(rootFile.text)
        : "skillRoot"))
    : undefined;
  const listKey = skillsQuery(target).queryKey;
  const update = (value: SkillFile[]) => {
    setDraft({
      ...draft,
      value,
      ...(!draft && current && { revision: current.revision }),
    });
    setDirty(true);
  };
  function addImports(inputs: File[]) {
    const first = inputs[0];
    if (!first || !canWrite || lock.pending) return;
    void action.run(async () => {
      const next = await importFiles(inputs, files);
      update(next);
      setActive(localPath(first));
      setPathEntry(null);
    });
  }
  function setPath() {
    if (!pathEntry || !canWrite || lock.pending) return;
    const { path, kind } = pathEntry;
    if (
      !relativePath(path, skillLimits.path) ||
      files.some((other) => other.path === path)
    )
      return;
    update(
      kind === "add"
        ? [...files, textFile(path)]
        : files.map((other) => (other === file ? { ...other, path } : other)),
    );
    setActive(path);
    setPathEntry(null);
  }
  async function publish(saved: Detail, proof: ContextProof) {
    proof();
    const detailKey = skillQuery(target, saved.id).queryKey;
    await client.cancelQueries({ queryKey: detailKey, exact: true });
    proof();
    client.setQueryData(detailKey, saved);
    setDraft(null);
    setDirty(false);
    setPathEntry(null);
    open(saved);
    await client.invalidateQueries({ queryKey: listKey, exact: true });
  }
  function save(overwrite: boolean) {
    if (!canWrite || !draft || problem || lock.pending) return;
    void action.run(async (proof) => {
      const revision =
        current && overwrite
          ? (await fetchSkill(target, current.id)).revision
          : draft.revision;
      const payload = packSkillFiles(draft.value);
      try {
        if (current && revision !== undefined)
          await publish(
            await updateSkill(target, current.id, revision, payload, proof),
            proof,
          );
        else if (!current)
          await publish(await createSkill(target, payload, proof), proof);
      } catch (error) {
        if (!revisionConflict(error)) throw error;
        setDraft(markDraftConflict(draft, "save"));
      }
    });
  }
  const reload = () =>
    void action.run(async (proof) => {
      if (current) await publish(await fetchSkill(target, current.id), proof);
    });
  const closeConfirm = () => {
    setConfirmRevision(undefined);
    lock.setEditing(false);
  };
  const invalidPath =
    !!pathEntry &&
    (!relativePath(pathEntry.path, skillLimits.path) ||
      files.some(({ path }) => path === pathEntry.path));
  const scope: ContextLayer = current?.scope ?? target.layer;
  return (
    <section
      className="context-detail"
      aria-busy={lock.pending}
      onDragOver={canWrite ? allowDrop : undefined}
      onDrop={
        canWrite
          ? (event) => {
              const inputs = dropped(event);
              if (inputs.length) addImports(inputs);
            }
          : undefined
      }
    >
      <div className="context-detail-head">
        <h3>{current?.slug ?? t("context.newSkill")}</h3>
        <div className="context-actions">
          <Badge>{t(scope)}</Badge>
          {current && (
            <Badge>
              {t("context.revision", {
                revision: draft?.revision ?? current.revision,
              })}
            </Badge>
          )}
        </div>
      </div>
      <div className="context-package-files">
        <div className="context-menu-heading">
          <h4>{t("context.packageFiles")}</h4>
          {canWrite && (
            <div className="context-actions">
              <Button
                variant="quiet"
                size="sm"
                icon={<Icon name="plus" />}
                disabled={lock.pending || files.length >= skillLimits.files}
                onClick={() => setPathEntry({ kind: "add", path: "" })}
              >
                {t("context.addFile")}
              </Button>
              <InlineFileTrigger
                disabled={lock.pending || files.length >= skillLimits.files}
                label={t("context.importFiles")}
                text={t("context.importFiles")}
                onFiles={addImports}
              />
            </div>
          )}
        </div>
        <ul
          className="context-file-choices"
          aria-label={t("context.packageFiles")}
        >
          {[...files]
            .sort((a, b) =>
              a.path === root
                ? -1
                : b.path === root
                  ? 1
                  : a.path.localeCompare(b.path),
            )
            .map((entry) => (
              <li key={entry.path}>
                <Button
                  size="sm"
                  variant="quiet"
                  aria-pressed={file?.path === entry.path}
                  disabled={lock.pending}
                  icon={<Icon name="file" />}
                  onClick={() => {
                    setActive(entry.path);
                    setPathEntry(null);
                  }}
                >
                  {entry.path}
                </Button>
              </li>
            ))}
        </ul>
      </div>
      {file && (
        <div className="context-file-bar">
          <strong>{file.path}</strong>
          {canWrite && file.path !== root && (
            <div className="context-actions">
              <Button
                size="sm"
                variant="quiet"
                disabled={lock.pending}
                onClick={() =>
                  setPathEntry({ kind: "rename", path: file.path })
                }
              >
                {t("context.renameFile")}
              </Button>
              <Button
                size="sm"
                variant="quiet-danger"
                disabled={lock.pending}
                onClick={() => {
                  update(files.filter((other) => other !== file));
                  setActive(root);
                  setPathEntry(null);
                }}
              >
                {t("context.removeFile")}
              </Button>
            </div>
          )}
        </div>
      )}
      {pathEntry && (
        <form
          className="context-path-form"
          onSubmit={(event) => {
            event.preventDefault();
            setPath();
          }}
        >
          <Field label={t("context.path")}>
            <Input
              controlSize="full"
              value={pathEntry.path}
              disabled={lock.pending}
              onChange={({ currentTarget }) =>
                setPathEntry({ ...pathEntry, path: currentTarget.value })
              }
            />
          </Field>
          <Button type="submit" disabled={lock.pending || invalidPath}>
            {t(
              pathEntry.kind === "add"
                ? "context.addFile"
                : "context.renameFile",
            )}
          </Button>
          <Button
            variant="quiet"
            disabled={lock.pending}
            onClick={() => setPathEntry(null)}
          >
            {t("common.cancel")}
          </Button>
        </form>
      )}
      {file?.kind === "text" && (
        <MarkdownWorkbench
          key={file.path}
          body={file.text}
          label={t("context.fileContent", { name: file.path })}
          plain={!/\.md(?:own)?$/i.test(file.path)}
          pending={lock.pending}
          {...(canWrite && {
            onChange: (content: string) =>
              update(
                files.map((other) =>
                  other === file ? textFile(file.path, content) : other,
                ),
              ),
          })}
        />
      )}
      {file?.kind === "binary" && (
        <div className="context-binary">
          <Icon name="file" />
          <span>
            {t("context.binaryFile", {
              size: formatBytes(skillFileSize(file), locale),
            })}
          </span>
        </div>
      )}
      {problem && (
        <p className="context-problem" role="alert">
          {t(`context.${problem}`)}
        </p>
      )}
      <ErrorState error={action.error} />
      {draft?.conflict && (
        <Conflict
          kind={draft.conflict}
          pending={lock.pending}
          reload={reload}
          {...(!problem && { overwrite: () => save(true) })}
        />
      )}
      <div className="context-footer">
        <span className="context-counter">
          {t("context.packageQuota", {
            count: files.length,
            limit: skillLimits.files,
            size: formatBytes(skillPackageSize(files), locale),
            total: formatBytes(skillLimits.total, locale),
          })}
        </span>
        {canWrite && (
          <div className="context-actions">
            {current && (
              <Button
                variant="quiet-danger"
                disabled={lock.pending || !!draft?.conflict}
                onClick={() => {
                  lock.setEditing(true);
                  setConfirmRevision(draft?.revision ?? current.revision);
                }}
              >
                {t("context.deleteSkill")}
              </Button>
            )}
            {draft && (
              <Button
                disabled={lock.pending}
                onClick={() => {
                  action.clear();
                  setDirty(false);
                  if (current) {
                    setDraft(null);
                    setPathEntry(null);
                    setActive(root);
                  } else close();
                }}
              >
                {t("context.discard")}
              </Button>
            )}
            <Button
              variant="primary"
              pending={lock.pending}
              disabled={!draft || !!problem || !!draft.conflict || !!pathEntry}
              onClick={() => save(false)}
            >
              {t("common.save")}
            </Button>
          </div>
        )}
      </div>
      {confirmRevision !== undefined && current && (
        <ConfirmAction
          title={t("context.deleteSkill")}
          detail={t("context.deleteSkillDetail", { name: current.slug })}
          label={t("context.deleteSkill")}
          close={closeConfirm}
          perform={() =>
            lock.run(async (proof) => {
              try {
                await deleteSkill(target, current.id, confirmRevision, proof);
                proof();
              } catch (error) {
                if (!revisionConflict(error)) throw error;
                setDraft(
                  markDraftConflict(
                    draft ?? { value: files, revision: confirmRevision },
                    "delete",
                  ),
                );
                return;
              }
              setDirty(false);
              closeConfirm();
              close();
              client.removeQueries({
                queryKey: skillQuery(target, current.id).queryKey,
                exact: true,
              });
              await client.invalidateQueries({
                queryKey: listKey,
                exact: true,
              });
            })
          }
        />
      )}
    </section>
  );
}
