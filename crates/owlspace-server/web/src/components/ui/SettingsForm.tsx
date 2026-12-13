import { codeLabel } from "../../i18n/labels";
import { useLocale } from "../../i18n/provider";
import { useEffect, useState, type ReactNode } from "react";
import { RevisionConflict } from "../../api/boards";
import { Button } from "./Button";
import { ErrorState } from "./Surface";
import { useAction } from "./action";

// An edit belongs to the entity, not its latest server revision. Unedited fields
// continue to follow the server, so an explicit retry only reapplies user input.
export function SettingsForm<Key extends string>({
  fields,
  fence,
  className = "product-form",
  label,
  disabled,
  action: sharedAction,
  refresh,
  commit,
  children,
}: {
  fields: Record<Key, string>;
  fence: string | number | null;
  className?: string;
  label: string;
  disabled?: boolean;
  action?: ReturnType<typeof useAction>;
  refresh: () => Promise<unknown>;
  commit: (_values: Record<Key, string>) => Promise<void>;
  children: (
    _values: Record<Key, string>,
    _set: (_key: Key, _value: string) => void,
    _locked: boolean,
  ) => ReactNode;
}) {
  const { t } = useLocale();
  type Edits = { fence: typeof fence; edits: Partial<Record<Key, string>> };
  const [draft, setDraft] = useState<Edits | null>(null);
  const [saved, setSaved] = useState<Edits | null>(null);
  const [rejectedFence, setRejectedFence] = useState<typeof fence>();
  const localAction = useAction();
  const action = sharedAction ?? localAction;
  const awaitingRefresh = saved !== null && saved.fence === fence;
  useEffect(() => {
    if (saved && saved.fence !== fence) setSaved(null);
  }, [saved, fence]);
  const locked = action.pending || !!disabled || awaitingRefresh;
  const values = {
    ...fields,
    ...(awaitingRefresh ? saved.edits : draft?.edits),
  };
  const waitingForCurrent = rejectedFence === fence;
  const conflict =
    !!draft && (rejectedFence !== undefined || draft.fence !== fence);
  function set(key: Key, value: string) {
    const edits: Partial<Record<Key, string>> = { ...draft?.edits };
    if (value === fields[key]) delete edits[key];
    else edits[key] = value;
    setDraft(
      Object.keys(edits).length
        ? { edits, fence: draft ? draft.fence : fence }
        : null,
    );
    if (!Object.keys(edits).length) setRejectedFence(undefined);
  }
  function submit() {
    if (!draft || locked) return;
    void action.run(async () => {
      try {
        await commit(values);
      } catch (error) {
        if (!(error instanceof RevisionConflict)) throw error;
        setRejectedFence(fence);
        await refresh();
        return;
      }
      setSaved({ fence, edits: draft.edits });
      setDraft(null);
      setRejectedFence(undefined);
      await refresh();
    });
  }
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        if (!conflict && draft && !locked) submit();
      }}
    >
      <fieldset
        className={`operation-fieldset settings-fields ${className}`}
        disabled={locked}
      >
        {children(values, set, locked)}
        {!disabled && (
          <Button type="submit" disabled={!draft || conflict}>
            {label}
          </Button>
        )}
        {conflict && (
          <div className="product-conflict" role="status">
            <p>{t("settingsForm.settingsChangedOnTheServerYourEdits")}</p>
            {waitingForCurrent ? (
              <p>{t("settingsForm.reloadToConfirmTheLatestServerValues")}</p>
            ) : (
              <p>
                {t("settingsForm.currentServerValues")}{" "}
                {Object.entries(fields)
                  .map(
                    ([key, value]) =>
                      `${codeLabel(t, key)}: ${value === "" ? "—" : String(value)}`,
                  )
                  .join(" · ")}
              </p>
            )}
            <div className="product-actions">
              <Button
                type="button"
                onClick={() =>
                  void action.run(async () => {
                    await refresh();
                  })
                }
              >
                {t("settingsForm.reloadCompare")}
              </Button>
              <Button
                type="button"
                disabled={waitingForCurrent}
                onClick={(event) => {
                  if (
                    draft &&
                    !locked &&
                    event.currentTarget.form?.reportValidity()
                  )
                    submit();
                }}
              >
                {t("settingsForm.retryChanges")}
              </Button>
              <Button
                type="button"
                onClick={() => {
                  setDraft(null);
                  setRejectedFence(undefined);
                }}
              >
                {t("settingsForm.discardEdits")}
              </Button>
            </div>
          </div>
        )}
      </fieldset>
      {awaitingRefresh && !action.pending && (
        <div className="product-conflict" role="status">
          <p>{t("settingsForm.changesWereSavedRefreshToConfirmThe")}</p>
          <Button
            onClick={() =>
              void action.run(async () => {
                await refresh();
              })
            }
          >
            {t("settingsForm.refreshSettings")}
          </Button>
        </div>
      )}
      <ErrorState error={action.error} />
    </form>
  );
}
