import { Tooltip } from "./ui/Tooltip";
import { labelDescriptionLimit, scalarCount } from "../api/text-limits";
import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { checkRevision, labelsOptions } from "../api/boards";
import { api, type Schema } from "../api/session";
import { readable, workspaceApi, type Scope } from "../api/workspace";
import { useLocale } from "../i18n/provider";
import { LABEL_SWATCHES } from "../lib/labelColor";
import { ActionMenu } from "./ui/ActionMenu";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  FormActions,
  Icon,
  Input,
  LabelTag,
  SettingsCard,
  Textarea,
} from "./ui";
import { EditConflict, RevisionDelete } from "./ui/RevisionDialogs";
import { isRevisionConflict, useAction, useRevisionDraft } from "./ui/action";

type Label = Schema<"Label">;
type Fields = Schema<"LabelFields">;
const labelsPath = `${workspaceApi}/labels` as const;
const itemPath = `${labelsPath}/{id}` as const;

function EditLabel({
  scope,
  latest,
  editing,
  close,
  refresh,
}: {
  scope: Scope;
  latest: Label | undefined;
  editing: boolean;
  close: () => void;
  refresh: () => Promise<unknown>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const draft = useRevisionDraft(latest);
  const original: Fields = draft.initial ?? {
    name: "",
    color: LABEL_SWATCHES.slate,
  };
  const [name, setName] = useState(original.name);
  const [color, setColor] = useState(original.color);
  const [description, setDescription] = useState(original.description ?? "");
  const dirty =
    name.trim() !== original.name ||
    color !== original.color ||
    description !== (original.description ?? "");
  const descriptionTooLong = scalarCount(description) > labelDescriptionLimit;
  const locked =
    action.pending ||
    draft.conflicted ||
    (editing && (!latest || Boolean(latest.archived_at)));
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (locked || descriptionTooLong || !dirty || !name.trim()) return;
    const body = { name: name.trim(), color, description };
    void action.run(async () => {
      try {
        if (draft.initial && draft.revision !== undefined) {
          checkRevision(
            await api.PATCH(itemPath, {
              params: {
                path: { ...scope, id: draft.initial.id },
                query: { expected_revision: draft.revision },
              },
              body,
            }),
          );
        } else {
          checkRevision(
            await api.POST(labelsPath, { params: { path: scope }, body }),
          );
        }
      } catch (error) {
        if (editing && isRevisionConflict(error)) {
          draft.reject();
          await refresh();
        }
        throw error;
      }
      await refresh();
      close();
    });
  }
  return (
    <Dialog
      open
      title={t(editing ? "labels.edit" : "labels.create")}
      close={close}
      dismissible={!action.pending}
    >
      <form className="stack" onSubmit={submit}>
        <Field label={t("labels.name")}>
          <Input
            required
            maxLength={64}
            value={name}
            disabled={action.pending}
            onChange={(event) => setName(event.currentTarget.value)}
          />
        </Field>
        <fieldset className="stack" disabled={action.pending}>
          <legend>{t("labels.color")}</legend>
          <div className="label-swatches">
            {Object.entries(LABEL_SWATCHES).map(([swatch, hex]) => {
              const colorName = t(
                `labels.color.${swatch as keyof typeof LABEL_SWATCHES}`,
              );
              return (
                <Tooltip key={swatch} text={colorName}>
                  <label data-swatch={swatch}>
                    <input
                      type="radio"
                      name="label-color"
                      aria-label={colorName}
                      value={hex}
                      checked={color.toUpperCase() === hex}
                      onChange={() => setColor(hex)}
                    />
                    <Icon name="check" />
                  </label>
                </Tooltip>
              );
            })}
          </div>
        </fieldset>
        <div className="row">
          <small className="muted">{t("labels.preview")}</small>
          <LabelTag
            label={{ color, name: name.trim() || t("labels.example") }}
          />
        </div>
        <Field
          label={t("labels.description")}
          hint={descriptionTooLong && t("labels.descriptionLimit")}
        >
          <Textarea
            aria-invalid={descriptionTooLong}
            value={description}
            disabled={action.pending}
            onChange={(event) => setDescription(event.currentTarget.value)}
          />
        </Field>
        {draft.conflicted && draft.revision !== undefined && latest ? (
          <EditConflict
            revision={draft.revision}
            latestRevision={latest.revision}
            acceptLatest={draft.acceptLatest}
            refresh={refresh}
          >
            <div className="row">
              <LabelTag label={latest} />
              <span>{latest.description}</span>
            </div>
          </EditConflict>
        ) : (
          <ErrorState error={action.error} />
        )}
        <FormActions>
          <Button onClick={close} disabled={action.pending}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            disabled={locked || descriptionTooLong || !dirty || !name.trim()}
          >
            {t(editing ? "common.save" : "labels.create")}
          </Button>
        </FormActions>
      </form>
    </Dialog>
  );
}

export function LabelManager({
  scope,
  canWrite,
  compact = false,
  collapsible = false,
}: {
  scope: Scope;
  canWrite: boolean;
  compact?: boolean;
  collapsible?: boolean;
}) {
  const { t } = useLocale();
  const query = useQuery(labelsOptions(scope));
  const [edit, setEdit] = useState<Label | "new">();
  const [archive, setArchive] = useState<Label>();
  const labels = (readable(query) ?? []).filter((item) => !item.archived_at);
  const refresh = () => query.refetch();
  const create = canWrite ? (
    <Button
      size="sm"
      onClick={() => setEdit("new")}
      icon={<Icon name="plus" />}
    >
      {t("labels.create")}
    </Button>
  ) : null;
  const entries = (
    <>
      <ErrorState error={query.error} />
      {!labels.length && !query.isPending && !query.isError ? (
        <EmptyState
          variant="section"
          title={t("labels.empty")}
          detail={t("labels.emptyHelp")}
        />
      ) : (
        <ul className="definition-list">
          {labels.map((label) => (
            <li key={label.id} className="row spread">
              <div className="row definition-name">
                <LabelTag label={label} />
                {label.description && (
                  <span className="muted">{label.description}</span>
                )}
              </div>
              {canWrite && (
                <ActionMenu label={t("labels.actions", { name: label.name })}>
                  <Button variant="quiet" onClick={() => setEdit(label)}>
                    {t("labels.edit")}
                  </Button>
                  <Button
                    variant="quiet-danger"
                    onClick={() => setArchive(label)}
                  >
                    {t("labels.archive")}
                  </Button>
                </ActionMenu>
              )}
            </li>
          ))}
        </ul>
      )}
    </>
  );
  return (
    <>
      {collapsible ? (
        <details className="settings-disclosure">
          <summary>
            <span className="settings-disclosure-title">
              <span>{t("labels.title")}</span>
            </span>
            <span className="settings-disclosure-meta">
              {!query.isPending && (
                <span>{t("labels.activeCount", { count: labels.length })}</span>
              )}
              <Icon name="chevron" className="settings-disclosure-chevron" />
            </span>
          </summary>
          <div className="settings-disclosure-body stack">
            {create && <div className="row spread">{create}</div>}
            {entries}
          </div>
        </details>
      ) : compact ? (
        <section className="stack">
          <div className="row spread">
            <strong>{t("labels.title")}</strong>
            {create}
          </div>
          {entries}
        </section>
      ) : (
        <SettingsCard title={t("labels.title")} actions={create}>
          {entries}
        </SettingsCard>
      )}
      {edit && canWrite && (
        <EditLabel
          key={edit === "new" ? "new" : edit.id}
          scope={scope}
          editing={edit !== "new"}
          latest={
            edit === "new" ? undefined : labels.find(({ id }) => id === edit.id)
          }
          close={() => setEdit(undefined)}
          refresh={refresh}
        />
      )}
      {archive && canWrite && (
        <RevisionDelete
          title={t("labels.archive")}
          label={t("labels.archive")}
          close={() => setArchive(undefined)}
          revision={archive.revision}
          latestRevision={
            labels.find(({ id }) => id === archive.id)?.revision ??
            archive.revision
          }
          refresh={refresh}
          remove={async (expected_revision) => {
            checkRevision(
              await api.DELETE(itemPath, {
                params: {
                  path: { ...scope, id: archive.id },
                  query: { expected_revision },
                },
              }),
            );
          }}
        >
          <p>{t("labels.archiveHelp", { name: archive.name })}</p>
        </RevisionDelete>
      )}
    </>
  );
}
