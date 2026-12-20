import { useEffect, useId, useRef, useState } from "react";
import type { Schema } from "../../api/session";
import { Button, ErrorState, FormActions } from "../../components/ui";
import { isRevisionConflict, useAction } from "../../components/ui/action";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { useLocale } from "../../i18n/provider";
import { AccountUsage, ObservedAt } from "./AccountUsage";
import {
  selectSlot,
  selectableSlots,
  slotNames,
  type ManagedChoice,
} from "./runtime-account-data";

type Policy = Schema<"RuntimeAccountPolicy">;
type Choice = Schema<"RuntimeAccountChoice">;
type Draft = Policy & {
  previousManaged?: ManagedChoice | undefined;
  explicit?: boolean;
};
const native: Choice = { mode: "native_default" };
const sameChoice = (a: Choice, b: Choice) =>
  JSON.stringify(a) === JSON.stringify(b);
const managedChoice = (choice: Choice) =>
  choice.mode === "managed" ? choice : undefined;

export function RuntimeAccountPolicy({
  policy,
  provider,
  directory,
  applied,
  account,
  offline,
  edit,
  save,
  refresh,
}: {
  policy: Policy;
  provider: Schema<"RuntimeAccountProvider"> | undefined;
  directory: Schema<"MachineRuntimeAccounts"> | undefined;
  applied: string | null | undefined;
  account: Schema<"RuntimeAccountSummary"> | null | undefined;
  offline: boolean;
  edit: boolean;
  save: (_value: Schema<"SetRuntimeAccountPolicy">) => Promise<void>;
  refresh: () => Promise<void>;
}) {
  const { t } = useLocale();
  const action = useAction();
  const pickerId = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);
  const [expanded, setExpanded] = useState(false);
  const [draft, setDraft] = useState<Draft>();
  const [rejected, setRejected] = useState<number>();
  const saved = managedChoice(policy.choice);
  const choice = draft?.choice ?? policy.choice;
  const managed = managedChoice(choice);
  const savedId = saved?.selected_slot_id;
  const ids = managed?.ordered_slot_ids ?? [];
  const selected = managed?.selected_slot_id;
  const reviewing = draft?.revision ?? policy.revision;
  const conflict = reviewing !== policy.revision || rejected === reviewing;
  const dirty = !sameChoice(choice, policy.choice);
  const choosing = edit && (expanded || dirty || conflict);
  const routeChanged = !!saved && !!provider && saved.provider !== provider;
  const candidateProvider = provider ?? saved?.provider;
  const slots = directory?.registered_slots ?? [];
  const observations = new Map(
    directory?.accounts.map((slot) => [slot.slot_id, slot]),
  );
  const names = slotNames(slots, observations);
  const name = (id: string) => names.get(id) ?? id.slice(-8);
  const providerSlots = slots.filter(
    (slot) => slot.provider === candidateProvider,
  );
  const editingGrants =
    !!managed?.provider && managed.provider === candidateProvider;
  const candidateIds = [
    ...ids,
    ...providerSlots
      .map((slot) => slot.slot_id)
      .filter((id) => !ids.includes(id)),
  ];
  // A first choice or a replacement for another provider grants only the
  // selected slot unless the owner explicitly edits the allowed list.
  const draftRestriction = managed ?? draft?.previousManaged;
  const compatibleDraft =
    draftRestriction?.provider === candidateProvider
      ? draftRestriction
      : undefined;
  const restriction =
    saved && !routeChanged
      ? (compatibleDraft ?? saved)
      : draft?.explicit
        ? compatibleDraft
        : undefined;
  const switchable = selectableSlots(providerSlots, restriction);
  const fresh = !offline && directory?.reporting === "enabled";
  const nativeUsage =
    !offline && !saved && account?.usage.status === "available"
      ? account.usage
      : undefined;
  const retired = (id: string) => !!directory && !names.has(id);
  const invalid = ids.some(retired);
  const confirmed =
    !!savedId &&
    savedId === applied &&
    !offline &&
    directory?.reporting === "enabled" &&
    !!observations.get(savedId)?.selectable;
  const current = savedId
    ? name(savedId)
    : t(saved ? "runtimeAccounts.none" : "runtimeAccounts.followMachine");
  const canChange = edit && (!!saved || providerSlots.length > 0 || choosing);
  const savedIds = saved?.ordered_slot_ids ?? [];
  const next = savedIds.length
    ? savedIds[(savedIds.indexOf(savedId ?? "") + 1) % savedIds.length]
    : undefined;
  useNavigationDraft(dirty || (!!draft && conflict), "machine");
  useNavigationLock(action.pending);
  useEffect(() => {
    if (returnFocus.current && !choosing && !action.pending) {
      returnFocus.current = false;
      trigger.current?.focus();
    }
  }, [choosing, action.pending]);

  const update = (value: Choice, explicit = draft?.explicit ?? false) =>
    setDraft(
      sameChoice(value, policy.choice) && !conflict
        ? undefined
        : {
            revision: reviewing,
            choice: value,
            explicit,
            previousManaged:
              value.mode === "native_default" ? managed : undefined,
          },
    );
  const close = () => {
    returnFocus.current = true;
    setExpanded(false);
    setDraft(undefined);
    setRejected(undefined);
  };
  const commit = (value: Choice) =>
    action.run(async () => {
      try {
        await save({ expected_revision: reviewing, choice: value });
        await refresh();
        close();
      } catch (error) {
        if (!isRevisionConflict(error)) throw error;
        // Keep the candidate and revision visible. Reloading is a separate action.
        setDraft({ ...draft, revision: reviewing, choice: value });
        setRejected(reviewing);
        await refresh();
      }
    });
  const canUseNext =
    !!saved?.provider &&
    !!next &&
    next !== savedId &&
    !!directory &&
    !routeChanged &&
    !savedIds.some(retired);
  return (
    <>
      <div className="runtime-account-section">
        <div className="row spread operation-wrap">
          <strong>
            <bdi>{current}</bdi>
          </strong>
          {canChange && (
            <Button
              ref={trigger}
              size="sm"
              aria-expanded={choosing}
              aria-controls={choosing ? pickerId : undefined}
              disabled={action.pending || dirty || conflict}
              onClick={() => (choosing ? close() : setExpanded(true))}
            >
              {t(
                choosing
                  ? "runtimeAccounts.closePicker"
                  : "runtimeAccounts.change",
              )}
            </Button>
          )}
        </div>
        {saved && !savedId ? (
          <p className="runtime-account-warning" role="status">
            {t("runtimeAccounts.executionBlocked")}
          </p>
        ) : savedId && retired(savedId) ? (
          <p className="runtime-account-warning" role="status">
            {t("runtimeAccounts.selectionRemoved")}
          </p>
        ) : savedId && (routeChanged || !confirmed) ? (
          <p className="muted" role="status">
            {t(
              routeChanged
                ? "runtimeAccounts.accountRouteChanged"
                : offline
                  ? "runtimeAccounts.machineOffline"
                  : "runtimeAccounts.notVerified",
            )}
          </p>
        ) : (
          account &&
          !offline &&
          (account.usage.status === "expired" ? (
            <p className="muted">
              {t("runtimeAccounts.expired")}{" "}
              <ObservedAt at={account.observed_at} />
            </p>
          ) : (
            <AccountUsage usage={account.usage} />
          ))
        )}
      </div>
      {choosing && (
        <div
          className="runtime-account-section runtime-account-picker"
          id={pickerId}
        >
          <fieldset disabled={action.pending || conflict}>
            <legend>{t("runtimeAccounts.nextWork")}</legend>
            <AccountOption
              label={t("runtimeAccounts.followMachine")}
              group={pickerId}
              checked={!managed}
              usage={nativeUsage}
              select={() => update(native)}
            />
            {switchable.map((slot) => {
              const observation = observations.get(slot.slot_id);
              return (
                <AccountOption
                  key={slot.slot_id}
                  label={name(slot.slot_id)}
                  group={pickerId}
                  checked={selected === slot.slot_id}
                  usage={
                    fresh && observation?.selectable
                      ? observation.usage
                      : undefined
                  }
                  select={() => update(selectSlot(slot, restriction))}
                />
              );
            })}
          </fieldset>
          {managed &&
            editingGrants &&
            !!directory &&
            candidateIds.length > 0 && (
              <details className="runtime-account-help">
                <summary>{t("runtimeAccounts.allowedAndOrder")}</summary>
                <ul className="runtime-account-list runtime-account-order">
                  {candidateIds.map((id) => {
                    const index = ids.indexOf(id);
                    const removed = retired(id);
                    const label = name(id);
                    const move = (step: number) => {
                      const order = [...ids];
                      [order[index], order[index + step]] = [
                        order[index + step]!,
                        order[index]!,
                      ];
                      update({ ...managed, ordered_slot_ids: order }, true);
                    };
                    return (
                      <li
                        key={id}
                        className={
                          index < 0
                            ? "runtime-account-option"
                            : "row spread operation-wrap"
                        }
                      >
                        <label className="runtime-account-check">
                          <input
                            type="checkbox"
                            checked={index >= 0}
                            disabled={action.pending || conflict}
                            aria-label={t("runtimeAccounts.allow", {
                              account: label,
                            })}
                            onChange={(event) => {
                              const allow = event.currentTarget.checked;
                              update(
                                {
                                  ...managed,
                                  ordered_slot_ids: allow
                                    ? [...ids, id]
                                    : ids.filter((item) => item !== id),
                                  selected_slot_id:
                                    !allow && selected === id
                                      ? null
                                      : (selected ?? null),
                                },
                                true,
                              );
                            }}
                          />
                          <bdi>{label}</bdi>
                          {removed && (
                            <small className="runtime-account-warning">
                              {t("runtimeAccounts.removed")}
                            </small>
                          )}
                        </label>
                        {index < 0 &&
                          fresh &&
                          observations.get(id)?.selectable && (
                            <OptionUsage
                              label={label}
                              usage={observations.get(id)?.usage}
                            />
                          )}
                        {index >= 0 && ids.length > 1 && (
                          <div className="row operation-wrap">
                            <Button
                              size="sm"
                              variant="quiet"
                              disabled={
                                action.pending || conflict || index === 0
                              }
                              aria-label={t("runtimeAccounts.moveUp", {
                                account: label,
                              })}
                              onClick={() => move(-1)}
                            >
                              {t("runtimeAccounts.up")}
                            </Button>
                            <Button
                              size="sm"
                              variant="quiet"
                              disabled={
                                action.pending ||
                                conflict ||
                                index === ids.length - 1
                              }
                              aria-label={t("runtimeAccounts.moveDown", {
                                account: label,
                              })}
                              onClick={() => move(1)}
                            >
                              {t("runtimeAccounts.down")}
                            </Button>
                          </div>
                        )}
                      </li>
                    );
                  })}
                </ul>
              </details>
            )}
          {dirty && saved && (!managed || (routeChanged && editingGrants)) && (
            <p className="runtime-account-warning" role="status">
              {t(
                managed
                  ? "runtimeAccounts.replaceWarning"
                  : "runtimeAccounts.followWarning",
              )}
            </p>
          )}
          {dirty && invalid && (
            <p className="runtime-account-warning" role="status">
              {t("runtimeAccounts.removeRetired")}
            </p>
          )}
          {dirty && managed && !selected && (
            <p className="runtime-account-warning" role="status">
              {t("runtimeAccounts.executionBlocked")}
            </p>
          )}
          {conflict ? (
            <p className="runtime-account-warning" role="alert">
              {t("runtimeAccounts.policyConflict")}
            </p>
          ) : (
            <ErrorState error={action.error} />
          )}
          {(dirty || conflict || canUseNext) && (
            <FormActions>
              {conflict ? (
                <Button disabled={action.pending} onClick={close}>
                  {t("runtimeAccounts.loadSaved")}
                </Button>
              ) : dirty ? (
                <>
                  <Button disabled={action.pending} onClick={close}>
                    {t("runtimeAccounts.discard")}
                  </Button>
                  <Button
                    variant="primary"
                    pending={action.pending}
                    disabled={
                      invalid || (managed && (!directory || !editingGrants))
                    }
                    onClick={() => void commit(choice)}
                  >
                    {t("runtimeAccounts.savePolicy")}
                  </Button>
                </>
              ) : canUseNext && saved && next ? (
                <Button
                  pending={action.pending}
                  onClick={() =>
                    void commit({ ...saved, selected_slot_id: next })
                  }
                >
                  {t("runtimeAccounts.useNext")}
                </Button>
              ) : null}
            </FormActions>
          )}
        </div>
      )}
    </>
  );
}

function AccountOption({
  label,
  group,
  checked,
  usage,
  select,
}: {
  label: string;
  group: string;
  checked: boolean;
  usage: Schema<"RuntimeUsage"> | undefined;
  select: () => void;
}) {
  return (
    <div className="runtime-account-option">
      <label className="runtime-account-choice">
        <input type="radio" name={group} checked={checked} onChange={select} />
        <bdi>{label}</bdi>
      </label>
      <OptionUsage label={label} usage={usage} />
    </div>
  );
}

function OptionUsage({
  label,
  usage,
}: {
  label: string;
  usage: Schema<"RuntimeUsage"> | undefined;
}) {
  const { t } = useLocale();
  if (usage?.status !== "available") return null;
  return (
    <details className="runtime-account-help runtime-account-option-usage">
      <summary aria-label={t("runtimeAccounts.usageFor", { account: label })}>
        {t("runtimeAccounts.usageDetails")}
      </summary>
      <AccountUsage usage={usage} />
    </details>
  );
}
