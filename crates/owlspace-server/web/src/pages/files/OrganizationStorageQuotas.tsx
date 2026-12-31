import { orgKey } from "../../api/query-keys.ts";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import {
  fetchOrganizationUsage,
  organizationUsageKey,
  organizationUsageOptions,
  setDefaultPersonalFileQuota,
  setMemberPersonalFileQuota,
} from "../../api/files";
import { formatBytes } from "../../api/format";
import { api, queryClient, required, type Schema } from "../../api/session";
import {
  isQuotaUnit,
  memberDiffersFromOrgDefault,
  parseMemberQuotaDraft,
  parseQuotaDraft,
  quotaBytesToDraft,
  quotaUnits,
  type QuotaUnit,
} from "../../api/space-files-model";
import { readable } from "../../api/workspace";
import {
  Avatar,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  FormActions,
  Input,
  Option,
  Pill,
  Select,
  SettingRow,
  SettingsCard,
  Toast,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { OrganizationLimitAction } from "../../components/ui/Surface";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import { roleLabels } from "../../i18n/labels";
import { useLocale, type Translate } from "../../i18n/provider";
import { ValidationError } from "../../i18n/validation-error";
import type { Org } from "../../routes";
import { useSignaturePagedRows } from "./useSignaturePagedRows";

function formatQuotaSummary(
  limit: number | null | undefined,
  locale: "en" | "zh",
  t: Translate,
) {
  if (limit == null) return t("storage.unlimited");
  if (limit === 0) return t("storage.uploadsDisabledShort");
  return formatBytes(limit, locale);
}

function formatUsedWithReserved(
  used: number,
  reserved: number,
  locale: "en" | "zh",
  t: Translate,
) {
  const base = formatBytes(used, locale);
  return reserved > 0
    ? `${base} · ${t("storage.reservedCount", {
        reserved: formatBytes(reserved, locale),
      })}`
    : base;
}

export function OrganizationStorageQuotas({
  org,
  editable,
}: {
  org: Org;
  editable: boolean;
}) {
  const { locale, t } = useLocale();
  const usageQuery = useQuery(organizationUsageOptions(org.organization_id));
  const membersQuery = useQuery({
    queryKey: orgKey(org.organization_id, "org-members", "list"),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/members", {
          params: { path: { org: org.organization_id } },
          signal,
        }),
      ),
  });
  const usage = readable(usageQuery);
  const memberDirectory = new Map(
    (readable(membersQuery) ?? []).map((entry) => [entry.account_id, entry]),
  );
  const workspaceDirectory = new Map(
    org.workspaces.map((entry) => [entry.workspace_id, entry]),
  );

  const [editingMember, setEditingMember] = useState<{
    orgId: string;
    member: Schema<"PersonalFileUsage">;
  }>();
  const [toast, setToast] = useState("");
  const orgId = org.organization_id;
  const drives = usage?.space_file_drives;
  const workspaces = useSignaturePagedRows({
    scope: orgId,
    first: drives && {
      rows: drives.workspaces,
      nextAfter: drives.next_workspace_after ?? null,
    },
    rowId: (row) => row.workspace_id,
    loadPage: async (cursor) => {
      const { space_file_drives: next } = await fetchOrganizationUsage(orgId, {
        workspace_after: cursor,
      });
      return {
        rows: next.workspaces,
        nextAfter: next.next_workspace_after ?? null,
      };
    },
  });
  const members = useSignaturePagedRows({
    scope: orgId,
    first: drives && {
      rows: drives.members,
      nextAfter: drives.next_member_after ?? null,
    },
    rowId: (row) => row.account_id,
    version: drives?.default_personal_file_quota_bytes,
    loadPage: async (cursor) => {
      const { space_file_drives: next } = await fetchOrganizationUsage(orgId, {
        member_after: cursor,
      });
      return { rows: next.members, nextAfter: next.next_member_after ?? null };
    },
  });
  const prevOrgIdRef = useRef(orgId);
  useEffect(() => {
    if (prevOrgIdRef.current === orgId) return;
    prevOrgIdRef.current = orgId;
    setEditingMember(undefined);
    setToast("");
    workspaces.clearError();
    members.clearError();
  }, [orgId, workspaces, members]);
  useEffect(() => {
    if (!editable) setEditingMember(undefined);
  }, [editable]);

  const refreshUsage = async () => {
    workspaces.reset();
    members.reset();
    await Promise.all([
      queryClient.invalidateQueries({
        queryKey: organizationUsageKey(org.organization_id),
      }),
      queryClient.invalidateQueries({
        queryKey: orgKey(org.organization_id, "personal-file-usage", "usage"),
      }),
    ]);
  };

  const pool = usage?.space_files;
  const poolLimit = pool?.limit;
  const poolUsed =
    pool && drives ? pool.used + drives.external_bytes : undefined;
  const poolCommitted =
    poolUsed !== undefined && pool ? poolUsed + pool.reserved : undefined;
  const knownWorkspaces = org.workspaces.filter(
    (entry) => entry.lifecycle !== "deleted",
  );
  const knownMembers = readable(membersQuery) ?? [];
  const workspaceSkeletonCount = Math.max(
    2,
    Math.min(knownWorkspaces.length, 25),
  );
  const memberSkeletonCount = Math.max(2, Math.min(knownMembers.length, 25));

  return (
    <div
      className="settings-stack storage-quotas-stack"
      aria-label={t("storage.sectionTitle")}
      aria-busy={usageQuery.isPending || undefined}
    >
      <ErrorState
        error={usageQuery.error}
        again={() => void usageQuery.refetch()}
      />
      <SettingsCard
        title={t("storage.poolTitle")}
        detail={t("storage.poolDetail")}
        actions={
          <Button
            size="sm"
            pending={Boolean(usage) && usageQuery.isFetching}
            disabled={usageQuery.isPending}
            onClick={() => void refreshUsage()}
          >
            {t("storage.refreshUsage")}
          </Button>
        }
      >
        {(usage && drives && pool) || usageQuery.isPending ? (
          <>
            {usageQuery.isPending && !usage && (
              <span className="sr-only" role="status">
                {t("storage.loading")}
              </span>
            )}
            <SettingRow
              key="pool"
              label={t("storage.organizationPool")}
              hint={
                usage && pool ? (
                  poolLimit != null ? (
                    t("storage.poolLimitHint", {
                      limit: formatBytes(poolLimit, locale),
                    })
                  ) : (
                    t("storage.unlimited")
                  )
                ) : (
                  <span
                    className="storage-skeleton-line storage-skeleton-line--hint"
                    aria-hidden="true"
                  />
                )
              }
            >
              {usage &&
              pool &&
              poolUsed !== undefined &&
              poolCommitted !== undefined ? (
                <div className="storage-metric-cell">
                  <span className="mono storage-metric-value">
                    {poolLimit != null
                      ? `${formatBytes(poolUsed, locale)} / ${formatBytes(poolLimit, locale)}`
                      : formatBytes(poolUsed, locale)}
                  </span>
                  {pool.reserved > 0 && (
                    <small className="muted mono">
                      {t("storage.reservedCount", {
                        reserved: formatBytes(pool.reserved, locale),
                      })}
                    </small>
                  )}
                  {poolLimit != null && poolLimit > 0 && (
                    <progress
                      className="storage-meter"
                      value={Math.min(poolCommitted, poolLimit)}
                      max={poolLimit}
                    />
                  )}
                  {poolLimit != null && poolCommitted >= poolLimit && (
                    <OrganizationLimitAction
                      org={orgId}
                      context="storage"
                      manageUrl={usage.manage_url}
                    />
                  )}
                </div>
              ) : (
                <div className="storage-metric-cell" aria-hidden="true">
                  <span className="mono storage-metric-value">
                    <span className="storage-skeleton-line storage-skeleton-line--metric" />
                  </span>
                  <span className="storage-meter storage-meter--skeleton" />
                </div>
              )}
            </SettingRow>
            <SettingRow key="org-drive" label={t("files.scopeOrganization")}>
              {drives ? (
                <span className="mono storage-metric-value">
                  {formatUsedWithReserved(
                    drives.organization.used,
                    drives.organization.reserved,
                    locale,
                    t,
                  )}
                </span>
              ) : (
                <span className="mono storage-metric-value" aria-hidden="true">
                  <span className="storage-skeleton-line storage-skeleton-line--value" />
                </span>
              )}
            </SettingRow>
            <SettingRow
              key="workspace-drives"
              label={t("storage.workspaceDrivesTotal")}
            >
              {drives ? (
                <span className="mono storage-metric-value">
                  {formatUsedWithReserved(
                    drives.workspace.used,
                    drives.workspace.reserved,
                    locale,
                    t,
                  )}
                </span>
              ) : (
                <span className="mono storage-metric-value" aria-hidden="true">
                  <span className="storage-skeleton-line storage-skeleton-line--value" />
                </span>
              )}
            </SettingRow>
            <SettingRow
              key="personal-drives"
              label={t("storage.personalDrivesTotal")}
            >
              {drives ? (
                <span className="mono storage-metric-value">
                  {formatUsedWithReserved(
                    drives.personal.used,
                    drives.personal.reserved,
                    locale,
                    t,
                  )}
                </span>
              ) : (
                <span className="mono storage-metric-value" aria-hidden="true">
                  <span className="storage-skeleton-line storage-skeleton-line--value" />
                </span>
              )}
            </SettingRow>
            {drives && drives.external_bytes > 0 && (
              <SettingRow
                key="external-bytes"
                label={t("storage.externalBytes")}
              >
                <span className="mono storage-metric-value">
                  {formatBytes(drives.external_bytes, locale)}
                </span>
              </SettingRow>
            )}
          </>
        ) : (
          !usageQuery.error && (
            <EmptyState variant="section" title={t("files.notConfigured")} />
          )
        )}
      </SettingsCard>

      {usage && drives ? (
        <DefaultPersonalQuotaCard
          key={org.organization_id}
          orgId={org.organization_id}
          currentBytes={drives.default_personal_file_quota_bytes ?? null}
          editable={editable}
          onSaved={async () => {
            await refreshUsage();
            setToast(t("storage.defaultQuotaSaved"));
          }}
        />
      ) : (
        usageQuery.isPending && (
          <SettingsCard
            title={t("storage.defaultPersonalTitle")}
            detail={t("storage.defaultPersonalDetail")}
          >
            <div className="settings-card-form" aria-hidden="true">
              <SettingRow
                label={t("storage.defaultPersonalLabel")}
                hint={
                  <span className="storage-skeleton-line storage-skeleton-line--hint" />
                }
              >
                <div className="quota-input-group">
                  <Input
                    type="text"
                    controlSize="sm"
                    placeholder={t("storage.unlimited")}
                    value=""
                    disabled
                    tabIndex={-1}
                  />
                  <Select
                    aria-label={t("storage.unit")}
                    controlSize="sm"
                    value="MiB"
                    disabled
                  >
                    <Option value="MiB">MiB</Option>
                  </Select>
                </div>
              </SettingRow>
              {editable && (
                <FormActions>
                  <Button variant="quiet" disabled tabIndex={-1}>
                    {t("storage.disableUploadsPreset")}
                  </Button>
                  <Button variant="quiet" disabled tabIndex={-1}>
                    {t("storage.clearLimit")}
                  </Button>
                  <Button variant="secondary" disabled tabIndex={-1}>
                    {t("common.save")}
                  </Button>
                </FormActions>
              )}
            </div>
          </SettingsCard>
        )
      )}

      {(usage && drives) || usageQuery.isPending ? (
        <>
          <SettingsCard
            kind="collection"
            title={t("storage.workspacesTitle")}
            detail={t("storage.workspacesDetail")}
          >
            <div className="storage-collection-slot">
              {usageQuery.isPending && !drives ? (
                <ul
                  className="settings-list collection-list"
                  aria-hidden="true"
                >
                  {Array.from({ length: workspaceSkeletonCount }, (_, idx) => {
                    const ws = knownWorkspaces[idx];
                    return (
                      <li
                        key={ws?.workspace_id ?? `ws-skeleton-${idx}`}
                        className="row spread storage-usage-row"
                      >
                        <div className="row storage-usage-identity">
                          {ws ? (
                            <>
                              <strong>
                                <bdi>{ws.name}</bdi>
                              </strong>
                              {ws.lifecycle === "archived" && (
                                <Pill>{t("org.archived")}</Pill>
                              )}
                            </>
                          ) : (
                            <span className="storage-skeleton-line storage-skeleton-line--name" />
                          )}
                        </div>
                        <span className="mono storage-metric-value">
                          <span className="storage-skeleton-line storage-skeleton-line--value" />
                        </span>
                      </li>
                    );
                  })}
                </ul>
              ) : workspaces.rows.length > 0 ? (
                <ul className="settings-list collection-list">
                  {workspaces.rows.map((entry) => {
                    const ws = workspaceDirectory.get(entry.workspace_id);
                    const over =
                      entry.limit != null &&
                      entry.limit > 0 &&
                      entry.used > entry.limit;
                    return (
                      <li
                        key={entry.workspace_id}
                        className="row spread storage-usage-row"
                      >
                        <div className="row storage-usage-identity">
                          <strong>
                            <bdi>{ws?.name ?? entry.workspace_id}</bdi>
                          </strong>
                          {ws?.lifecycle === "archived" && (
                            <Pill>{t("org.archived")}</Pill>
                          )}
                          {over && (
                            <Pill tone="warning">{t("storage.overQuota")}</Pill>
                          )}
                        </div>
                        <span className="mono storage-metric-value">
                          {formatUsedWithReserved(
                            entry.used,
                            entry.reserved,
                            locale,
                            t,
                          )}
                          {entry.limit != null
                            ? ` / ${formatBytes(entry.limit, locale)}`
                            : ""}
                        </span>
                      </li>
                    );
                  })}
                </ul>
              ) : (
                <EmptyState
                  variant="section"
                  title={t("storage.noWorkspaces")}
                />
              )}
            </div>
            <ErrorState error={workspaces.error} />
            {workspaces.nextAfter && (
              <div className="storage-list-footer">
                <Button
                  size="sm"
                  disabled={workspaces.pending}
                  onClick={workspaces.loadMore}
                >
                  {t("storage.loadMoreWorkspaces")}
                </Button>
              </div>
            )}
          </SettingsCard>

          <SettingsCard
            kind="collection"
            title={t("storage.membersTitle")}
            detail={t("storage.membersDetail")}
          >
            <ErrorState error={membersQuery.error} />
            <div className="storage-collection-slot">
              {usageQuery.isPending && !drives ? (
                <ul
                  className="settings-list collection-list"
                  aria-hidden="true"
                >
                  {Array.from({ length: memberSkeletonCount }, (_, idx) => {
                    const knownMember = knownMembers[idx];
                    return (
                      <li
                        key={
                          knownMember?.account_id ?? `member-skeleton-${idx}`
                        }
                        className="row spread storage-usage-row"
                      >
                        <div className="row storage-usage-identity">
                          {knownMember ? (
                            <>
                              <Avatar name={knownMember.display_name} />
                              <strong>
                                <bdi>{knownMember.display_name}</bdi>
                              </strong>
                              <Pill>{t(roleLabels[knownMember.role])}</Pill>
                            </>
                          ) : (
                            <>
                              <span className="storage-skeleton-avatar" />
                              <span className="storage-skeleton-line storage-skeleton-line--name" />
                            </>
                          )}
                        </div>
                        <div className="row storage-usage-actions">
                          <span className="mono storage-metric-value">
                            <span className="storage-skeleton-line storage-skeleton-line--metric" />
                          </span>
                          {editable && (
                            <Button size="sm" disabled tabIndex={-1}>
                              {t("storage.setQuota")}
                            </Button>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              ) : members.rows.length > 0 ? (
                <ul className="settings-list collection-list">
                  {members.rows.map((entry) => {
                    const member = memberDirectory.get(entry.account_id);
                    const displayName =
                      member?.display_name ?? entry.account_id;
                    const differs = memberDiffersFromOrgDefault(
                      entry.limit,
                      drives?.default_personal_file_quota_bytes,
                    );
                    const over =
                      entry.limit != null &&
                      entry.limit > 0 &&
                      entry.used > entry.limit;
                    return (
                      <li
                        key={entry.account_id}
                        className="row spread storage-usage-row"
                      >
                        <div className="row storage-usage-identity">
                          <Avatar name={displayName} />
                          <strong>
                            <bdi>{displayName}</bdi>
                          </strong>
                          {member && <Pill>{t(roleLabels[member.role])}</Pill>}
                          {differs && (
                            <Pill tone="info">{t("storage.customQuota")}</Pill>
                          )}
                          {over && (
                            <Pill tone="warning">{t("storage.overQuota")}</Pill>
                          )}
                        </div>
                        <div className="row storage-usage-actions">
                          <span className="mono storage-metric-value">
                            {formatUsedWithReserved(
                              entry.used,
                              entry.reserved,
                              locale,
                              t,
                            )}{" "}
                            · {formatQuotaSummary(entry.limit, locale, t)}
                          </span>
                          {editable && (
                            <Button
                              size="sm"
                              onClick={() =>
                                setEditingMember({
                                  orgId: org.organization_id,
                                  member: entry,
                                })
                              }
                            >
                              {t("storage.setQuota")}
                            </Button>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              ) : (
                <EmptyState variant="section" title={t("storage.noMembers")} />
              )}
            </div>
            <ErrorState error={members.error} />
            {members.nextAfter && (
              <div className="storage-list-footer">
                <Button
                  size="sm"
                  disabled={members.pending}
                  onClick={members.loadMore}
                >
                  {t("storage.loadMoreMembers")}
                </Button>
              </div>
            )}
          </SettingsCard>

          {editable &&
            editingMember &&
            editingMember.orgId === org.organization_id &&
            drives && (
              <MemberQuotaDialog
                key={`${org.organization_id}:${editingMember.member.account_id}`}
                orgId={org.organization_id}
                member={editingMember.member}
                memberName={
                  memberDirectory.get(editingMember.member.account_id)
                    ?.display_name ?? editingMember.member.account_id
                }
                orgDefaultBytes={
                  drives.default_personal_file_quota_bytes ?? null
                }
                close={() => setEditingMember(undefined)}
                onSaved={async () => {
                  setEditingMember(undefined);
                  await refreshUsage();
                  setToast(t("storage.memberQuotaSaved"));
                }}
              />
            )}
        </>
      ) : null}
      <Toast message={toast} />
    </div>
  );
}

function DefaultPersonalQuotaCard({
  orgId,
  currentBytes,
  editable,
  onSaved,
}: {
  orgId: string;
  currentBytes: number | null;
  editable: boolean;
  onSaved: () => Promise<void>;
}) {
  const { locale, t } = useLocale();
  const [syncedBytes, setSyncedBytes] = useState(currentBytes);
  const initial = quotaBytesToDraft(currentBytes);
  const [amount, setAmount] = useState(initial.amount);
  const [unit, setUnit] = useState<QuotaUnit>(initial.unit);
  const action = useAction();

  const parsed = parseQuotaDraft(amount, unit);
  const dirty = !parsed.ok || parsed.bytes !== syncedBytes;

  useEffect(() => {
    if (currentBytes !== syncedBytes && !dirty) {
      const next = quotaBytesToDraft(currentBytes);
      setSyncedBytes(currentBytes);
      setAmount(next.amount);
      setUnit(next.unit);
    }
  }, [currentBytes, syncedBytes, dirty]);

  useEffect(() => {
    if (!editable) {
      const next = quotaBytesToDraft(currentBytes);
      setSyncedBytes(currentBytes);
      setAmount(next.amount);
      setUnit(next.unit);
    }
  }, [editable, currentBytes]);

  useNavigationDraft(editable && dirty);
  useNavigationLock(action.pending);

  const resetDraft = (bytes: number | null) => {
    const next = quotaBytesToDraft(bytes);
    setSyncedBytes(bytes);
    setAmount(next.amount);
    setUnit(next.unit);
    action.clear();
  };

  const saveQuota = async (nextBytes: number | null) => {
    await setDefaultPersonalFileQuota(orgId, nextBytes);
    queryClient.setQueryData<Schema<"OrganizationUsageResponse">>(
      organizationUsageKey(orgId),
      (prev) =>
        prev
          ? {
              ...prev,
              space_file_drives: {
                ...prev.space_file_drives,
                default_personal_file_quota_bytes: nextBytes,
              },
            }
          : prev,
    );
    resetDraft(nextBytes);
    await onSaved();
  };

  return (
    <SettingsCard
      title={t("storage.defaultPersonalTitle")}
      detail={t("storage.defaultPersonalDetail")}
    >
      <form
        className="settings-card-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (!editable || action.pending || !dirty) return;
          void action.run(async () => {
            if (!parsed.ok)
              throw new ValidationError("validation.defaultQuotaValue");
            await saveQuota(parsed.bytes);
          });
        }}
      >
        <SettingRow
          label={t("storage.defaultPersonalLabel")}
          hint={t("storage.currentEffective", {
            value: formatQuotaSummary(currentBytes, locale, t),
          })}
        >
          <div className="quota-input-group">
            <Input
              name="default_personal_quota"
              type="text"
              inputMode="numeric"
              controlSize="sm"
              placeholder={t("storage.unlimited")}
              value={amount}
              disabled={!editable || action.pending}
              onChange={(event) => setAmount(event.currentTarget.value)}
            />
            <Select
              aria-label={t("storage.unit")}
              controlSize="sm"
              value={unit}
              disabled={!editable || action.pending}
              onValueChange={(value) => {
                if (isQuotaUnit(value)) setUnit(value);
              }}
            >
              {quotaUnits.map((item) => (
                <Option key={item} value={item}>
                  {item}
                </Option>
              ))}
            </Select>
          </div>
        </SettingRow>
        <ErrorState error={action.error} />
        {editable && (
          <FormActions>
            {dirty && (
              <Button
                variant="quiet"
                disabled={action.pending}
                onClick={() => resetDraft(currentBytes)}
              >
                {t("common.cancel")}
              </Button>
            )}
            <Button
              variant="quiet"
              disabled={action.pending || currentBytes === 0}
              onClick={() => {
                void action.run(() => saveQuota(0));
              }}
            >
              {t("storage.disableUploadsPreset")}
            </Button>
            <Button
              variant="quiet"
              disabled={action.pending || currentBytes === null}
              onClick={() => {
                void action.run(() => saveQuota(null));
              }}
            >
              {t("storage.clearLimit")}
            </Button>
            <Button
              type="submit"
              variant={dirty ? "primary" : "secondary"}
              disabled={action.pending || !dirty}
            >
              {t("common.save")}
            </Button>
          </FormActions>
        )}
      </form>
    </SettingsCard>
  );
}

function MemberQuotaDialog({
  orgId,
  member,
  memberName,
  orgDefaultBytes,
  close,
  onSaved,
}: {
  orgId: string;
  member: Schema<"PersonalFileUsage">;
  memberName: string;
  orgDefaultBytes: number | null;
  close: () => void;
  onSaved: () => Promise<void>;
}) {
  const { locale, t } = useLocale();
  const initialBytes = member.limit ?? null;
  const initial = quotaBytesToDraft(initialBytes);
  const [amount, setAmount] = useState(initial.amount);
  const [unit, setUnit] = useState<QuotaUnit>(initial.unit);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const action = useAction();

  const trimmed = amount.trim();
  const parsed = parseMemberQuotaDraft(amount, unit);
  const unchanged =
    (trimmed === "" && initialBytes === null) ||
    (parsed.ok && parsed.bytes === initialBytes);
  const dirty = !unchanged;

  useNavigationDraft(dirty);

  const requestClose = () => {
    if (action.pending) return;
    if (dirty) setConfirmDiscard(true);
    else close();
  };

  const alert = confirmDiscard ? (
    <p className="callout" role="alert">
      {t("context.leaveDetail")}
    </p>
  ) : undefined;

  const footer = confirmDiscard ? (
    <>
      <Button onClick={() => setConfirmDiscard(false)}>
        {t("common.cancel")}
      </Button>
      <Button variant="danger" onClick={close}>
        {t("context.discard")}
      </Button>
    </>
  ) : undefined;

  const saveMemberQuota = async (nextBytes: number | null) => {
    await setMemberPersonalFileQuota(orgId, member.account_id, nextBytes);
    queryClient.setQueryData<Schema<"OrganizationUsageResponse">>(
      organizationUsageKey(orgId),
      (prev) =>
        prev
          ? {
              ...prev,
              space_file_drives: {
                ...prev.space_file_drives,
                members: prev.space_file_drives.members.map((entry) =>
                  entry.account_id === member.account_id
                    ? {
                        ...entry,
                        limit:
                          nextBytes ??
                          prev.space_file_drives
                            .default_personal_file_quota_bytes ??
                          null,
                      }
                    : entry,
                ),
              },
            }
          : prev,
    );
    await onSaved();
  };

  return (
    <Dialog
      open
      close={requestClose}
      title={t("storage.memberQuotaDialogTitle")}
      dismissible={!action.pending}
      alert={alert}
      footer={footer}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (action.pending || unchanged || confirmDiscard) return;
          void action.run(async () => {
            if (!parsed.ok)
              throw new ValidationError("validation.memberQuotaValue");
            await saveMemberQuota(parsed.bytes);
          });
        }}
      >
        <p>
          <strong>
            <bdi>{memberName}</bdi>
          </strong>{" "}
          <span className="meta mono">
            · {formatUsedWithReserved(member.used, member.reserved, locale, t)}
          </span>
        </p>
        <p className="meta">
          {t("storage.memberOrgDefaultHint", {
            value: formatQuotaSummary(orgDefaultBytes, locale, t),
          })}
        </p>
        <Field
          label={t("storage.memberQuotaLabel")}
          hint={t("storage.memberQuotaHint")}
        >
          <div className="quota-input-group">
            <Input
              name="member_personal_quota"
              type="text"
              inputMode="numeric"
              autoFocus
              placeholder={t("storage.unlimited")}
              value={amount}
              disabled={action.pending}
              onChange={(event) => {
                setConfirmDiscard(false);
                setAmount(event.currentTarget.value);
              }}
            />
            <Select
              aria-label={t("storage.unit")}
              value={unit}
              disabled={action.pending}
              onValueChange={(value) => {
                if (isQuotaUnit(value)) {
                  setConfirmDiscard(false);
                  setUnit(value);
                }
              }}
            >
              {quotaUnits.map((item) => (
                <Option key={item} value={item}>
                  {item}
                </Option>
              ))}
            </Select>
          </div>
        </Field>
        <ErrorState error={action.error} />
        {!confirmDiscard && (
          <div className="row collab-wrap">
            <Button
              type="submit"
              variant="primary"
              disabled={action.pending || unchanged}
            >
              {t("common.save")}
            </Button>
            <Button
              variant="secondary"
              disabled={action.pending}
              onClick={() => void action.run(() => saveMemberQuota(null))}
            >
              {t("storage.useOrgDefault")}
            </Button>
            <Button
              variant="quiet"
              disabled={action.pending}
              onClick={requestClose}
            >
              {t("common.cancel")}
            </Button>
          </div>
        )}
      </form>
    </Dialog>
  );
}
