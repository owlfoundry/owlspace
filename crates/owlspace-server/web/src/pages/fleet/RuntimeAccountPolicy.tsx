import { useState } from "react";
import type { Schema } from "../../api/session";
import {
  Button,
  ErrorState,
  FormActions,
  Pill,
  Select,
  SettingRow,
} from "../../components/ui";
import { isRevisionConflict, useAction } from "../../components/ui/action";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { useLocale } from "../../i18n/provider";
import { AccountUsage, ObservedAt } from "./AccountUsage";
import { slotName, type Observation } from "./runtime-account-data";

type Policy = Schema<"RuntimeAccountPolicy">;
type Choice = Schema<"RuntimeAccountChoice">;
type ManagedChoice = Extract<Choice, { mode: "managed" }>;
type Provider = Schema<"RuntimeAccountProvider">;
type Draft = Policy & { lastManaged: ManagedChoice | undefined };

const managedChoice = (choice: Choice) =>
  choice.mode === "managed" ? choice : undefined;

export function RuntimeAccountPolicy({
  policy,
  provider,
  directory,
  applied,
  edit,
  save,
  refresh,
}: {
  policy: Policy;
  provider: Provider | undefined;
  directory: Schema<"MachineRuntimeAccounts"> | undefined;
  applied: string | null | undefined;
  edit: boolean;
  save: (_value: Schema<"SetRuntimeAccountPolicy">) => Promise<void>;
  refresh: () => Promise<void>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [expanded, setExpanded] = useState(false);
  const [draft, setDraft] = useState<Draft>();
  const [rejected, setRejected] = useState<number>();
  const saved = managedChoice(policy.choice);
  const choice = draft?.choice ?? policy.choice;
  const managed = managedChoice(choice);
  const ids = managed?.ordered_slot_ids ?? [];
  const selected = managed?.selected_slot_id ?? null;
  const reviewing = draft?.revision ?? policy.revision;
  const conflict = reviewing !== policy.revision || rejected === reviewing;
  const available = (directory?.registered_slots ?? []).filter(
    (slot) => slot.provider === (managed?.provider ?? provider),
  );
  const byId = new Map(available.map((slot) => [slot.slot_id, slot]));
  const observations = new Map(
    (directory?.accounts ?? []).map((slot) => [slot.slot_id, slot]),
  );
  const candidateOrder = [
    ...ids,
    ...available.map((slot) => slot.slot_id).filter((id) => !ids.includes(id)),
  ];
  const name = (id: string) => {
    const slot = byId.get(id) ?? observations.get(id);
    return slot ? slotName(slot, observations.get(id)?.alias) : id.slice(-8);
  };
  const savedId = saved?.selected_slot_id;
  const savedObservation = savedId ? observations.get(savedId) : undefined;
  const verified =
    directory?.reporting === "enabled" &&
    !!savedId &&
    byId.has(savedId) &&
    savedId === applied &&
    !!savedObservation?.selectable &&
    savedObservation.usage.status !== "expired";
  const previousApplied = saved && applied !== savedId ? applied : undefined;
  const dirty = JSON.stringify(choice) !== JSON.stringify(policy.choice);
  const managing = expanded || dirty || conflict;
  const retired = (id: string) => !!directory && !byId.has(id);
  const invalid = ids.some(retired);
  const disabled = !edit || !directory || action.pending;
  const savedIds = saved?.ordered_slot_ids ?? [];
  const next =
    savedIds.length > 0
      ? savedIds[
          (savedIds.indexOf(saved?.selected_slot_id ?? "") + 1) %
            savedIds.length
        ]
      : undefined;
  useNavigationDraft(dirty || (!!draft && conflict), "machine");
  useNavigationLock(action.pending);

  const update = (value: Choice, lastManaged?: ManagedChoice) =>
    setDraft(
      !lastManaged &&
        JSON.stringify(value) === JSON.stringify(policy.choice) &&
        reviewing === policy.revision
        ? undefined
        : { revision: reviewing, choice: value, lastManaged },
    );
  const commit = (value: Choice) =>
    action.run(async () => {
      try {
        await save({ expected_revision: reviewing, choice: value });
        setDraft(undefined);
      } catch (error) {
        if (!isRevisionConflict(error)) throw error;
        setRejected(reviewing);
      } finally {
        await refresh();
      }
    });
  const reviewSaved = () => {
    setDraft(undefined);
    setRejected(undefined);
  };

  return (
    <>
      <div className="runtime-account-section">
        <div className="row spread operation-wrap">
          <div className="runtime-account-identity">
            {managing ? (
              <strong>{t("runtimeAccounts.candidates")}</strong>
            ) : (
              <>
                <strong>
                  <bdi>
                    {savedId
                      ? name(savedId)
                      : t(
                          saved
                            ? "runtimeAccounts.none"
                            : "runtimeAccounts.defaultSlot",
                        )}
                  </bdi>
                </strong>
                {savedId && !retired(savedId) && (
                  <Pill tone={verified ? "accent" : "neutral"}>
                    {t(
                      verified
                        ? "runtimeAccounts.verifiedSelection"
                        : "runtimeAccounts.savedSelection",
                    )}
                  </Pill>
                )}
              </>
            )}
          </div>
          <Button
            size="sm"
            onClick={() => {
              if (managing) setDraft(undefined);
              setExpanded(!managing);
            }}
            aria-expanded={managing}
            disabled={dirty || conflict || action.pending}
          >
            {t(
              managing
                ? "runtimeAccounts.hideAccounts"
                : edit
                  ? "runtimeAccounts.manageAccounts"
                  : "runtimeAccounts.viewAccounts",
            )}
          </Button>
        </div>
        {!managing && savedObservation && (
          <AccountUsage usage={savedObservation.usage} />
        )}
      </div>
      {managing && (
        <SettingRow
          label={t("runtimeAccounts.selection")}
          hint={t(
            managed
              ? "runtimeAccounts.managedHint"
              : "runtimeAccounts.nativeHint",
          )}
        >
          {edit ? (
            <Select
              value={choice.mode}
              disabled={disabled}
              onValueChange={(mode) => {
                const remembered = draft?.lastManaged ?? saved;
                if (mode === "native_default") {
                  update({ mode }, managed);
                } else if (remembered) {
                  update(remembered);
                } else if (provider) {
                  const ordered_slot_ids = (directory?.registered_slots ?? [])
                    .filter((slot) => slot.provider === provider)
                    .map((slot) => slot.slot_id);
                  update({
                    mode: "managed",
                    provider,
                    ordered_slot_ids,
                    selected_slot_id: ordered_slot_ids[0] ?? null,
                  });
                }
              }}
              options={[
                {
                  value: "native_default",
                  label: t("runtimeAccounts.defaultSlot"),
                },
                {
                  value: "managed",
                  label: t("runtimeAccounts.managed"),
                  disabled: !provider,
                },
              ]}
            />
          ) : (
            <Pill>
              {t(
                managed
                  ? "runtimeAccounts.managed"
                  : "runtimeAccounts.defaultSlot",
              )}
            </Pill>
          )}
        </SettingRow>
      )}
      {((saved && !verified) ||
        (previousApplied &&
          (!managing ||
            !managed ||
            !candidateOrder.includes(previousApplied))) ||
        (managing && !edit)) && (
        <div className="runtime-account-section">
          {saved && !savedId ? (
            <p className="runtime-account-warning" role="status">
              {t("runtimeAccounts.executionBlocked")}
            </p>
          ) : savedId && retired(savedId) ? (
            <p className="runtime-account-warning" role="status">
              {t("runtimeAccounts.selectionRemoved")}
            </p>
          ) : (
            savedId &&
            !verified && (
              <p className="muted" role="status">
                {t("runtimeAccounts.notVerified")}
              </p>
            )
          )}
          {previousApplied &&
            (!managing ||
              !managed ||
              !candidateOrder.includes(previousApplied)) && (
              <p className="muted">
                {t("runtimeAccounts.applied", {
                  account: name(previousApplied),
                })}
              </p>
            )}
          {managing && !edit && (
            <p className="muted">{t("runtimeAccounts.policyWriteRequired")}</p>
          )}
        </div>
      )}
      {managing && managed && candidateOrder.length > 0 && (
        <ul
          className="runtime-account-list"
          aria-label={t("runtimeAccounts.candidates")}
        >
          {candidateOrder.map((id) => {
            const index = ids.indexOf(id);
            const account = observations.get(id);
            const label = name(id);
            return (
              <Candidate
                key={id}
                label={label}
                account={account}
                index={index}
                selected={selected === id}
                saved={savedId === id}
                applied={previousApplied === id}
                verified={verified && savedId === id}
                retired={retired(id)}
                editable={edit}
                disabled={disabled}
                last={index === ids.length - 1}
                toggle={(allow) =>
                  update({
                    ...managed,
                    ordered_slot_ids: allow
                      ? [...ids, id]
                      : ids.filter((item) => item !== id),
                    selected_slot_id:
                      !allow && selected === id ? null : selected,
                  })
                }
                choose={() => update({ ...managed, selected_slot_id: id })}
                move={(step) => {
                  const order = [...ids];
                  [order[index], order[index + step]] = [
                    order[index + step]!,
                    order[index]!,
                  ];
                  update({ ...managed, ordered_slot_ids: order });
                }}
              />
            );
          })}
        </ul>
      )}
      {managing && edit && (dirty || managed || conflict) && (
        <>
          {conflict ? (
            <p
              className="runtime-account-section runtime-account-warning"
              role="alert"
            >
              {t("runtimeAccounts.policyConflict")}
            </p>
          ) : (
            <ErrorState error={action.error} />
          )}
          {dirty && invalid && (
            <p
              className="runtime-account-section runtime-account-warning"
              role="status"
            >
              {t("runtimeAccounts.removeRetired")}
            </p>
          )}
          <FormActions>
            {dirty || conflict ? (
              <>
                <Button disabled={action.pending} onClick={reviewSaved}>
                  {t(
                    conflict
                      ? "runtimeAccounts.loadSaved"
                      : "runtimeAccounts.discard",
                  )}
                </Button>
                {dirty && (
                  <Button
                    variant="primary"
                    pending={action.pending}
                    disabled={
                      disabled ||
                      conflict ||
                      invalid ||
                      !(!managed || managed.provider)
                    }
                    onClick={() => void commit(choice)}
                  >
                    {t("runtimeAccounts.savePolicy")}
                  </Button>
                )}
              </>
            ) : (
              saved?.provider &&
              next &&
              next !== saved.selected_slot_id && (
                <Button
                  pending={action.pending}
                  disabled={disabled || invalid}
                  onClick={() =>
                    void commit({ ...saved, selected_slot_id: next })
                  }
                >
                  {t("runtimeAccounts.useNext")}
                </Button>
              )
            )}
          </FormActions>
        </>
      )}
    </>
  );
}

function Candidate({
  label,
  account,
  index,
  selected,
  saved,
  applied,
  verified,
  retired,
  editable,
  disabled,
  last,
  toggle,
  choose,
  move,
}: {
  label: string;
  account: Observation | undefined;
  index: number;
  selected: boolean;
  saved: boolean;
  applied: boolean;
  verified: boolean;
  retired: boolean;
  editable: boolean;
  disabled: boolean;
  last: boolean;
  toggle: (_allow: boolean) => void;
  choose: () => void;
  move: (_step: number) => void;
}) {
  const { t } = useLocale();
  const allowed = index >= 0;
  return (
    <li className="runtime-account-section">
      <div className="row spread operation-wrap runtime-account-heading">
        <label className="runtime-account-check">
          {editable && (
            <input
              type="checkbox"
              checked={allowed}
              disabled={disabled}
              aria-label={t("runtimeAccounts.allow", { account: label })}
              onChange={(event) => toggle(event.currentTarget.checked)}
            />
          )}
          <strong>
            <bdi>{label}</bdi>
          </strong>
        </label>
        <div className="row operation-wrap">
          {allowed && <Pill>{`#${index + 1}`}</Pill>}
          {verified ? (
            <Pill tone="accent">{t("runtimeAccounts.verifiedSelection")}</Pill>
          ) : saved ? (
            <Pill>{t("runtimeAccounts.savedSelection")}</Pill>
          ) : applied ? (
            <Pill>{t("runtimeAccounts.lastVerified")}</Pill>
          ) : null}
          {selected && !saved && (
            <Pill tone="accent">{t("runtimeAccounts.draftSelection")}</Pill>
          )}
          {retired && (
            <Pill tone="warning">{t("runtimeAccounts.removed")}</Pill>
          )}
        </div>
      </div>
      {account ? (
        <>
          <AccountUsage usage={account.usage} />
          <ObservedAt at={account.observed_at} />
        </>
      ) : (
        !retired && <p className="muted">{t("runtimeAccounts.unobserved")}</p>
      )}
      {editable && allowed && !retired && (
        <div className="row operation-wrap">
          {!selected && (
            <Button
              size="sm"
              variant="secondary"
              disabled={disabled}
              aria-label={t("runtimeAccounts.choose", { account: label })}
              onClick={choose}
            >
              {t("runtimeAccounts.chooseShort")}
            </Button>
          )}
          <Button
            size="sm"
            variant="quiet"
            disabled={disabled || index === 0}
            aria-label={t("runtimeAccounts.moveUp", { account: label })}
            onClick={() => move(-1)}
          >
            {t("runtimeAccounts.up")}
          </Button>
          <Button
            size="sm"
            variant="quiet"
            disabled={disabled || last}
            aria-label={t("runtimeAccounts.moveDown", { account: label })}
            onClick={() => move(1)}
          >
            {t("runtimeAccounts.down")}
          </Button>
        </div>
      )}
    </li>
  );
}
