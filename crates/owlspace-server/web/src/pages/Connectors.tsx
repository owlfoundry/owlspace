import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Link, useLocation } from "react-router";
import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { connectorCapabilities } from "../api/capabilities";
import { connectorActions } from "../api/connector-model";
import {
  checkConnectorOAuth,
  composioConfigOptions,
  connectorAuthorityScope,
  connectorDetailOptions,
  connectorDetailsKey,
  connectorListOptions,
  connectorScopeKey,
  deleteConnector,
  disconnectConnector,
  refreshConnector,
  startConnectorOAuth,
  type ConnectorLocation,
} from "../api/connectors";
import {
  isReadDenied,
  queryClient,
  revalidateSession,
  sessionProof,
  useScopeGeneration,
  type Schema,
} from "../api/session";
import { readable } from "../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Icon,
  Input,
  Pill,
  Skeleton,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { OperationForm } from "../components/ui/Operations";
import { field, isRevisionConflict, useAction } from "../components/ui/action";
import { formatDate } from "../i18n/locale";
import { useLocale } from "../i18n/provider";
import { organizationSettingsPath } from "../routes";
import { isOrgAdmin, WorkspaceHeading, type WorkspaceProps } from "./Workspace";
import {
  ConnectorEditor,
  ConnectorSearchEmpty,
} from "./connectors/ConnectorEditor";
import { ConnectorGuide } from "./SettingsGuides";
import { writeComposioKey } from "./connectors/composio-write";
import { ConnectorIcon } from "./connectors/ConnectorIcon";
import {
  forgetConnectorReturn,
  rememberConnectorReturn,
} from "./connectors/OAuthNotice";
import {
  createConnectorActionOwner,
  matchesConnectorOAuthTarget,
  redirectConnectorOAuth,
} from "./connectors/redirect-owner";
import {
  RevisionReview,
  useConnectorRevision,
} from "./connectors/RevisionReview";

type Connector = Schema<"ConnectorSummary">;
type Config = Schema<"ComposioConfigStatus">;
type Items = UseQueryResult<Schema<"ConnectorList">>;
const statuses = {
  ready: "success",
  needs_auth: "warning",
  error: "danger",
  disabled: "neutral",
} as const;

export function Connectors(
  props: {
    account: string;
    org: WorkspaceProps["org"];
    tenancy?: WorkspaceProps["tenancy"];
  } & (
    | { scope: "workspace"; workspace: WorkspaceProps["workspace"] }
    | { scope: "personal" | "organization"; workspace?: never }
  ),
) {
  const org = props.org.organization_id;
  const location: ConnectorLocation =
    props.scope === "workspace"
      ? { org, workspace: props.workspace.workspace_id, scope: props.scope }
      : { org, scope: props.scope };
  const generation = useScopeGeneration(connectorAuthorityScope(location));
  return (
    <ConnectorScopeView
      location={location}
      orgModel={props.org}
      tenancy={props.tenancy ?? "single_organization"}
      account={props.account}
      writable={connectorCapabilities(props.org, props.workspace)[props.scope]}
      generation={generation}
    />
  );
}

function ConnectorScopeView({
  account,
  location,
  orgModel,
  tenancy,
  writable,
  generation,
}: {
  account: string;
  location: ConnectorLocation;
  orgModel: WorkspaceProps["org"];
  tenancy: WorkspaceProps["tenancy"];
  writable: boolean;
  generation: number;
}) {
  const { t } = useLocale();
  const oauthStarting = useRef(false);
  const items = useQuery({
    ...connectorListOptions(location),
    enabled: () => !oauthStarting.current,
  });
  const denied = isReadDenied(items.error);
  const scopeKey = JSON.stringify(connectorScopeKey(location));
  useLayoutEffect(() => {
    if (!denied) return;
    queryClient.removeQueries({
      queryKey: [
        ...(JSON.parse(scopeKey) as ReturnType<typeof connectorScopeKey>),
        "detail",
      ],
    });
    void revalidateSession().catch(() => {});
  }, [denied, scopeKey]);
  const data = readable(items);
  return (
    <div className="collab-surface">
      {data ? (
        <ConnectorDirectory
          location={location}
          orgModel={orgModel}
          tenancy={tenancy}
          items={items}
          rows={data.connectors}
          oauthStarting={oauthStarting}
          writable={writable}
          account={account}
          key={generation}
        />
      ) : (
        <>
          <ConnectorHeading />
          <ErrorState error={items.error} again={() => void items.refetch()} />
          {items.isPending && <Skeleton label={t("connectors.loading")} />}
        </>
      )}
    </div>
  );
}

function ConnectorHeading({
  add,
  busy,
}: {
  add?: (() => void) | undefined;
  busy?: boolean;
}) {
  const { t } = useLocale();
  return (
    <WorkspaceHeading title={t("settings.connectors")}>
      {add && (
        <Button variant="primary" disabled={busy} onClick={add}>
          {t("connectors.add")}
        </Button>
      )}
    </WorkspaceHeading>
  );
}

function ConnectorDirectory({
  location,
  orgModel,
  tenancy,
  items,
  rows,
  oauthStarting,
  writable,
  account,
}: {
  location: ConnectorLocation;
  orgModel: WorkspaceProps["org"];
  tenancy: WorkspaceProps["tenancy"];
  items: Items;
  rows: Connector[];
  oauthStarting: { current: boolean };
  writable: boolean;
  account: string;
}) {
  const { t } = useLocale();
  const where = useLocation();
  const [editor, setEditor] = useState<Connector | "add" | null>(null);
  const [inspectId, setInspectId] = useState<string>();
  const [composioDialog, setComposioDialog] = useState<{
    kind: "edit" | "remove";
    status: Config;
  }>();
  const [busy, setBusy] = useState(false);
  const [owner] = useState(() => createConnectorActionOwner(setBusy));
  useLayoutEffect(
    () => () => {
      oauthStarting.current = false;
      owner.cancel();
    },
    [oauthStarting, owner],
  );
  const inspect = rows.find(({ id }) => id === inspectId);
  const editorAvailable =
    writable &&
    (editor === "add" || (editor && rows.some(({ id }) => id === editor.id)));
  useLayoutEffect(() => {
    if (!editorAvailable) setEditor(null);
    if (!inspect) setInspectId(undefined);
    if (!writable) setComposioDialog(undefined);
  }, [editorAvailable, inspect, writable]);
  const showConfig = location.scope === "organization";
  const showWorkspaceReadiness = location.scope === "workspace";
  const hasComposio = rows.some(
    ({ driver_kind }) => driver_kind === "composio",
  );
  const projectOptions = composioConfigOptions(location.org);
  const config = useQuery({
    ...projectOptions,
    enabled:
      showConfig ||
      showWorkspaceReadiness ||
      hasComposio ||
      (writable && editor === "add"),
  });
  const status = readable(config);
  const projectConfigured = config.isSuccess ? status?.configured : undefined;
  const revision = status?.configured
    ? (status.configuration_revision ?? undefined)
    : undefined;
  const canConfigureOrgComposio = isOrgAdmin(orgModel) && !orgModel.suspended;
  const missingKeyDetailKey = orgModel.suspended
    ? "connectors.composioSuspendedHint"
    : canConfigureOrgComposio
      ? showConfig
        ? "connectors.composioMissingOrgAdminHere"
        : "connectors.composioMissingOrgAdminElsewhere"
      : "connectors.missingKeyHint";
  const pageProjectFeedback = (
    <>
      {config.isPending && <Skeleton label={t("connectors.loadingConfig")} />}
      <ErrorState error={config.error} again={() => void config.refetch()} />
      {projectConfigured === false && !showWorkspaceReadiness && (
        <p className="muted">{t(missingKeyDetailKey)}</p>
      )}
    </>
  );
  const editorProjectFeedback = (
    <>
      {config.isPending && <Skeleton label={t("connectors.loadingConfig")} />}
      <ErrorState error={config.error} again={() => void config.refetch()} />
      {projectConfigured === false && (
        <EmptyState
          variant="section"
          title={t("connectors.composioMissingTitle")}
          detail={t(missingKeyDetailKey)}
        >
          {canConfigureOrgComposio &&
            (showConfig && status ? (
              <Button
                variant="primary"
                size="sm"
                disabled={busy}
                onClick={() =>
                  open(() => {
                    setEditor(null);
                    setComposioDialog({ kind: "edit", status });
                  })
                }
              >
                {t("connectors.configureKey")}
              </Button>
            ) : !showConfig ? (
              <Link
                className="button button--primary button--sm"
                to={organizationSettingsPath(tenancy, orgModel, "connectors")}
                state={where.state}
                onClick={() => setEditor(null)}
              >
                {t("connectors.configureInOrg")}
              </Link>
            ) : null)}
        </EmptyState>
      )}
    </>
  );
  const listKey = connectorListOptions(location).queryKey;
  const changed = async (id?: string) => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: listKey, exact: true }),
      id &&
        queryClient.invalidateQueries({
          queryKey: connectorDetailsKey(location, id),
        }),
    ]);
  };
  const reload = async (id: string) => {
    const { data } = await items.refetch({ throwOnError: true });
    return data?.connectors.find((item) => item.id === id);
  };
  const open = (operation: () => void) => {
    if (!owner.busy()) operation();
  };
  const startOAuth = async (item: Connector, owns: () => boolean) => {
    const prove = sessionProof(account, connectorAuthorityScope(location));
    const matches: Parameters<typeof redirectConnectorOAuth>[0]["matches"] = (
      phase,
    ) => {
      const state = queryClient.getQueryState(listKey);
      const latest =
        state && readable(state)?.connectors.find(({ id }) => id === item.id);
      if (!latest || !matchesConnectorOAuthTarget(item, latest, phase))
        return false;
      if (latest.driver_kind === "composio") {
        const project = queryClient.getQueryState(projectOptions.queryKey);
        if (
          revision === undefined ||
          project?.status !== "success" ||
          project.isInvalidated ||
          project.data?.configuration_revision !== revision
        )
          return false;
      }
      return connectorActions(latest, writable, projectConfigured).connect;
    };
    let leaving = false;
    oauthStarting.current = true;
    try {
      prove();
      const list = { queryKey: listKey, exact: true };
      await queryClient.cancelQueries(list);
      leaving = !!(await redirectConnectorOAuth({
        owns,
        matches,
        prove,
        start: () => {
          // Returning to a scope after a launch must read any pending binding it created.
          void queryClient.invalidateQueries({ ...list, refetchType: "none" });
          return startConnectorOAuth(location, item.id);
        },
        redirect(url, expiresAt) {
          rememberConnectorReturn(account, location, expiresAt);
          try {
            window.location.assign(url);
          } catch (error) {
            forgetConnectorReturn();
            throw error;
          }
        },
      }));
      return leaving ? (true as const) : undefined;
    } finally {
      // A start may have persisted a pending binding even if we never navigate.
      if (!leaving && owns()) {
        oauthStarting.current = false;
        try {
          prove();
          void changed(item.id);
        } catch {
          // Session revalidation has already retired this scope's queries.
        }
      }
    }
  };
  const add =
    writable && !items.error ? () => open(() => setEditor("add")) : undefined;
  return (
    <>
      <ConnectorHeading add={rows.length ? add : undefined} busy={busy} />
      {showConfig && status && (
        <ComposioConfig
          org={location.org}
          account={account}
          status={status}
          writable={writable}
          busy={busy}
          dialog={composioDialog}
          setDialog={setComposioDialog}
          open={open}
          reload={async () =>
            (await config.refetch({ throwOnError: true })).data
          }
        />
      )}
      {showWorkspaceReadiness && status && (
        <section className="connector-config" aria-label="Composio Cloud">
          <div className="stack connector-readiness-copy">
            <div className="row collab-wrap">
              <strong>Composio Cloud</strong>
              <Pill tone={status.configured ? "success" : "neutral"}>
                {t(
                  status.configured
                    ? "connectors.configured"
                    : "connectors.notConfigured",
                )}
              </Pill>
            </div>
            <p className="muted">
              {t(
                status.configured
                  ? "connectors.workspaceComposioReady"
                  : missingKeyDetailKey,
              )}
            </p>
          </div>
          {isOrgAdmin(orgModel) && (
            <Link
              className="button button--secondary button--sm"
              to={organizationSettingsPath(tenancy, orgModel, "connectors")}
              state={where.state}
            >
              {t(
                status.configured || orgModel.suspended
                  ? "connectors.manageInOrg"
                  : "connectors.configureInOrg",
              )}
            </Link>
          )}
        </section>
      )}
      {(showConfig || showWorkspaceReadiness || hasComposio) &&
        pageProjectFeedback}
      <ErrorState
        error={items.error}
        {...(!busy && { again: () => void items.refetch() })}
      />
      {rows.length ? (
        <ul className="collab-list collection-list">
          {rows.map((item) => (
            <ConnectorRow
              key={item.id}
              item={item}
              location={location}
              writable={writable}
              busy={busy}
              projectConfigured={projectConfigured}
              changed={() => changed(item.id)}
              reload={() => reload(item.id)}
              runOwned={owner.run}
              open={open}
              startOAuth={(owns) => startOAuth(item, owns)}
              inspect={() => setInspectId(item.id)}
              edit={() => setEditor(item)}
            />
          ))}
        </ul>
      ) : (
        !items.error && (
          <EmptyState
            icon="link"
            illustration={add && <ConnectorGuide />}
            title={t("connectors.empty")}
            {...(add && { detail: t("connectors.emptyWrite") })}
          >
            {add && (
              <Button
                variant="primary"
                icon={<Icon name="plus" />}
                disabled={busy}
                onClick={add}
              >
                {t("connectors.add")}
              </Button>
            )}
          </EmptyState>
        )
      )}
      {editor && editorAvailable && (
        <ConnectorEditor
          location={location}
          current={editor === "add" ? undefined : editor}
          projectRevision={revision}
          projectReady={projectConfigured === true}
          projectFeedback={editorProjectFeedback}
          reload={(id) => reload(id)}
          changed={() => changed(editor === "add" ? undefined : editor.id)}
          close={() => setEditor(null)}
        />
      )}
      {inspect && (
        <ConnectorTools
          key={inspect.id}
          location={location}
          item={inspect}
          close={() => setInspectId(undefined)}
        />
      )}
    </>
  );
}

type ConnectorConfirmation = ReturnType<typeof snapshotConnectorConfirmation>;

export function snapshotConnectorConfirmation(
  kind: "disconnect" | "delete",
  {
    id,
    title,
    configuration_revision,
  }: Pick<Connector, "id" | "title" | "configuration_revision">,
) {
  return { kind, id, title, revision: configuration_revision };
}

export async function refreshConnectorRow(
  location: ConnectorLocation,
  id: string,
  changed: () => Promise<void>,
) {
  const refreshed = await refreshConnector(location, id);
  await changed();
  return refreshed ? undefined : ("connectors.refreshNeedsAuth" as const);
}

function ConnectorRow({
  item,
  location,
  writable,
  busy,
  projectConfigured,
  changed,
  reload,
  runOwned,
  open,
  startOAuth,
  inspect,
  edit,
}: {
  item: Connector;
  location: ConnectorLocation;
  writable: boolean;
  busy: boolean;
  projectConfigured: boolean | undefined;
  changed: () => Promise<void>;
  reload: () => Promise<Connector | undefined>;
  runOwned: ReturnType<typeof createConnectorActionOwner>["run"];
  open: (_operation: () => void) => void;
  startOAuth: (_owns: () => boolean) => Promise<true | void>;
  inspect: () => void;
  edit: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [confirmation, setConfirmation] = useState<ConnectorConfirmation>();
  const [rejectedDisconnect, setRejectedDisconnect] = useState<number>();
  const [notice, setNotice] = useState<
    "connectors.checkPending" | "connectors.refreshNeedsAuth"
  >();
  const available = connectorActions(item, writable, projectConfigured);
  const visibleConfirmation =
    writable &&
    confirmation &&
    (confirmation.kind === "delete" ||
      disconnectConfirmationCurrent(confirmation, item, available.disconnect))
      ? confirmation
      : undefined;
  useLayoutEffect(() => {
    if (!visibleConfirmation) setConfirmation(undefined);
  }, [visibleConfirmation]);
  const close = () => setConfirmation(undefined);
  const run = (operation: Parameters<typeof runOwned>[0]) =>
    void action.run(() =>
      runOwned(async (owns) => {
        setNotice(undefined);
        return operation(owns);
      }),
    );
  const performDisconnect = (snapshot: ConnectorConfirmation) =>
    runOwned(async () => {
      const latest = queryClient
        .getQueryData(connectorListOptions(location).queryKey)
        ?.connectors.find(({ id }) => id === snapshot.id);
      const config = queryClient.getQueryState(
        composioConfigOptions(location.org).queryKey,
      );
      const configured =
        config?.status === "success" ? config.data?.configured : undefined;
      if (
        !latest ||
        !disconnectConfirmationCurrent(
          snapshot,
          latest,
          connectorActions(latest, writable, configured).disconnect,
        )
      ) {
        close();
        return;
      }
      try {
        await disconnectConnector(location, snapshot.id, snapshot.revision);
      } catch (error) {
        if (!isRevisionConflict(error)) throw error;
        close();
        setRejectedDisconnect(snapshot.revision);
        await changed();
        return;
      }
      close();
      setRejectedDisconnect(undefined);
      await changed();
    });
  return (
    <li className="connector-row">
      <div className="connector-row-main">
        <button
          type="button"
          className="connector-identity connector-inspect"
          disabled={busy}
          onClick={() => open(inspect)}
        >
          <ConnectorIcon preset={item.preset_key} name={item.title} />
          <span>
            <strong>{item.title}</strong>
            <span className="mono muted">{item.slug}</span>
          </span>
        </button>
        <div className="connector-facts">
          <Pill tone={statuses[item.status]}>
            {t(
              available.status
                ? `connectors.composioStatus.${available.status}`
                : `connectors.status.${item.status}`,
            )}
          </Pill>
          <span className="muted connector-count">
            {t("connectors.toolCount", { count: item.tool_count })}
          </span>
        </div>
        <div className="connector-row-actions">
          {available.connect && (
            <Button
              variant="secondary"
              size="sm"
              pending={action.pending}
              disabled={busy}
              onClick={() => run(startOAuth)}
            >
              {t("connectors.connect")}
            </Button>
          )}
          {available.refresh && (
            <Button
              size="sm"
              disabled={busy || action.pending}
              onClick={() =>
                run(async () => {
                  setNotice(
                    await refreshConnectorRow(location, item.id, changed),
                  );
                })
              }
            >
              {t("connectors.refresh")}
            </Button>
          )}
          <ActionMenu label={t("connectors.actions", { name: item.title })}>
            <Button
              size="sm"
              variant="quiet"
              disabled={busy}
              onClick={() => open(inspect)}
            >
              {t("connectors.tools")}
            </Button>
            {writable && (
              <Button
                size="sm"
                variant="quiet"
                disabled={busy || action.pending}
                onClick={() => open(edit)}
              >
                {t("connectors.edit")}
              </Button>
            )}
            {available.check && (
              <Button
                size="sm"
                variant="quiet"
                disabled={busy || action.pending}
                onClick={() =>
                  run(async () => {
                    const connected = await checkConnectorOAuth(
                      location,
                      item.id,
                    );
                    setNotice(
                      connected ? undefined : "connectors.checkPending",
                    );
                    await changed();
                  })
                }
              >
                {t("connectors.check")}
              </Button>
            )}
            {available.disconnect && (
              <Button
                size="sm"
                variant="quiet"
                disabled={
                  busy ||
                  action.pending ||
                  rejectedDisconnect === item.configuration_revision
                }
                onClick={() =>
                  open(() =>
                    setConfirmation(
                      snapshotConnectorConfirmation("disconnect", item),
                    ),
                  )
                }
              >
                {t("connectors.disconnect")}
              </Button>
            )}
            {writable && (
              <Button
                size="sm"
                variant="quiet-danger"
                disabled={busy || action.pending}
                onClick={() =>
                  open(() =>
                    setConfirmation(
                      snapshotConnectorConfirmation("delete", item),
                    ),
                  )
                }
              >
                {t("connectors.delete")}
              </Button>
            )}
          </ActionMenu>
        </div>
      </div>
      <ErrorState error={action.error} />
      {notice && (
        <div role="status" className="connector-notice">
          {t(notice)}
        </div>
      )}
      {rejectedDisconnect !== undefined && (
        <div role="status" className="connector-notice">
          {t("connectors.disconnectChanged")}
        </div>
      )}
      {visibleConfirmation?.kind === "disconnect" && (
        <Confirm
          title={t("connectors.disconnect")}
          text={t("connectors.disconnectDetail", {
            name: visibleConfirmation.title,
          })}
          close={close}
          submit={() => performDisconnect(visibleConfirmation)}
        />
      )}
      {visibleConfirmation?.kind === "delete" && (
        <DeleteConnectorConfirmation
          snapshot={visibleConfirmation}
          close={close}
          reload={reload}
          submit={(revision) =>
            runOwned(async () => {
              await deleteConnector(location, item.id, revision);
              close();
              queryClient.removeQueries({
                queryKey: connectorDetailsKey(location, item.id),
              });
              await changed();
            })
          }
        />
      )}
    </li>
  );
}

export function disconnectConfirmationCurrent(
  snapshot: ConnectorConfirmation,
  item: Pick<Connector, "id" | "configuration_revision">,
  actionable: boolean,
) {
  return (
    actionable &&
    snapshot.id === item.id &&
    snapshot.revision === item.configuration_revision
  );
}

function DeleteConnectorConfirmation({
  snapshot,
  close,
  reload,
  submit,
}: {
  snapshot: ConnectorConfirmation;
  close: () => void;
  reload: () => Promise<Connector | undefined>;
  submit: (_revision: number) => Promise<void>;
}) {
  const { t } = useLocale();
  const draft = useConnectorRevision<
    Pick<Connector, "title" | "configuration_revision">
  >(
    { title: snapshot.title, configuration_revision: snapshot.revision },
    reload,
  );
  return (
    <Confirm
      title={t("connectors.delete")}
      text={t("connectors.deleteDetail", { name: draft.base.title })}
      close={close}
      disabled={!!draft.review}
      review={
        <RevisionReview
          draft={draft}
          describe={({ title }) => (
            <p>{t("connectors.deleteDetail", { name: title })}</p>
          )}
        />
      }
      submit={async () => {
        try {
          await submit(draft.base.configuration_revision);
        } catch (error) {
          if (!isRevisionConflict(error)) throw error;
          draft.reject();
        }
      }}
    />
  );
}

function ComposioConfig({
  org,
  account,
  status,
  writable,
  busy,
  dialog,
  setDialog,
  open,
  reload,
}: {
  org: string;
  account: string;
  status: Config;
  writable: boolean;
  busy: boolean;
  dialog: { kind: "edit" | "remove"; status: Config } | undefined;
  setDialog: (
    _next: { kind: "edit" | "remove"; status: Config } | undefined,
  ) => void;
  open: (_operation: () => void) => void;
  reload: () => Promise<Config | undefined>;
}) {
  const { t } = useLocale();
  const close = () => setDialog(undefined);
  return (
    <section className="connector-config" aria-label="Composio Cloud">
      <div className="row collab-wrap">
        <strong>Composio Cloud</strong>
        <Pill tone={status.configured ? "success" : "neutral"}>
          {t(
            status.configured
              ? "connectors.configured"
              : "connectors.notConfigured",
          )}
        </Pill>
      </div>
      {writable && (
        <div className="row collab-wrap">
          <Button
            size="sm"
            disabled={busy}
            onClick={() => open(() => setDialog({ kind: "edit", status }))}
          >
            {t(
              status.configured
                ? "connectors.updateKey"
                : "connectors.configureKey",
            )}
          </Button>
          {status.configured && status.configuration_revision != null && (
            <Button
              size="sm"
              variant="quiet-danger"
              disabled={busy}
              onClick={() => open(() => setDialog({ kind: "remove", status }))}
            >
              {t("common.remove")}
            </Button>
          )}
        </div>
      )}
      {writable && dialog && (
        <ComposioKeyDialog
          org={org}
          account={account}
          kind={dialog.kind}
          status={dialog.status}
          reload={reload}
          close={close}
        />
      )}
    </section>
  );
}

function ComposioKeyDialog({
  org,
  account,
  kind,
  status,
  reload,
  close,
}: {
  org: string;
  account: string;
  kind: "edit" | "remove";
  status: Config;
  reload: () => Promise<Config | undefined>;
  close: () => void;
}) {
  const { t } = useLocale();
  const draft = useConnectorRevision(status, reload);
  const [pending, setPending] = useState(false);
  const secret = useRef<HTMLInputElement>(null);
  const revision = draft.base.configuration_revision ?? null;
  const review = (
    <RevisionReview
      draft={draft}
      describe={(latest) => (
        <p>
          {t(
            latest.configured
              ? "connectors.configured"
              : "connectors.notConfigured",
          )}
        </p>
      )}
    />
  );
  const save = async (change: Parameters<typeof writeComposioKey>[2]) => {
    try {
      await writeComposioKey(account, org, change, () => {
        if (secret.current) secret.current.value = "";
        close();
      });
    } catch (error) {
      if (!isRevisionConflict(error)) throw error;
      draft.reject();
    }
  };
  if (kind === "remove")
    return (
      <Confirm
        title={t("connectors.removeKey")}
        text={t(
          revision === null
            ? "connectors.notConfigured"
            : "connectors.removeKeyDetail",
        )}
        close={close}
        disabled={!!draft.review || revision === null}
        review={review}
        submit={() =>
          revision === null
            ? Promise.resolve()
            : save({ kind: "remove", revision })
        }
      />
    );
  return (
    <Dialog
      open
      kind="compact"
      title={t(
        draft.base.configured
          ? "connectors.updateKey"
          : "connectors.configureKey",
      )}
      close={close}
      dismissible={!pending}
    >
      <OperationForm
        label={t("common.save")}
        disabled={!!draft.review}
        onPendingChange={setPending}
        onSubmit={(data) =>
          save({
            kind: "edit",
            input: {
              api_key: field(data, "api_key"),
              expected_revision: revision,
            },
          })
        }
      >
        {(submitting) => (
          <>
            <Field label={t("connectors.apiKey")}>
              <Input
                ref={secret}
                type="password"
                name="api_key"
                autoComplete="new-password"
                required
                disabled={submitting}
              />
            </Field>
            {review}
          </>
        )}
      </OperationForm>
    </Dialog>
  );
}

function Confirm({
  title,
  text,
  close,
  submit,
  disabled = false,
  review,
}: {
  title: string;
  text: string;
  close: () => void;
  submit: () => Promise<void>;
  disabled?: boolean;
  review?: ReactNode;
}) {
  const { t } = useLocale();
  const action = useAction();
  return (
    <Dialog
      open
      kind="compact"
      title={title}
      close={close}
      dismissible={!action.pending}
    >
      <div className="stack">
        <p>{text}</p>
        {review}
        <ErrorState error={action.error} />
        <div className="form-actions">
          <Button disabled={action.pending} onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="danger"
            disabled={disabled}
            pending={action.pending}
            onClick={() => void action.run(submit)}
          >
            {title}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

function ConnectorTools({
  location,
  item,
  close,
}: {
  location: ConnectorLocation;
  item: Connector;
  close: () => void;
}) {
  const { t, locale } = useLocale();
  const [search, setSearch] = useState("");
  const details = useQuery(connectorDetailOptions(location, item));
  const denied = isReadDenied(details.error);
  const forbidden = isReadDenied(details.error) && details.error.status === 403;
  useLayoutEffect(() => {
    if (!denied) return;
    close();
    if (forbidden) void revalidateSession().catch(() => {});
  }, [close, denied, forbidden]);
  if (denied) return null;
  const data = readable(details);
  const filter = search.trim().toLowerCase();
  const tools = data?.tools.filter(({ description, tool }) =>
    `${tool} ${description}`.toLowerCase().includes(filter),
  );
  const current = data?.connector;
  return (
    <Dialog
      open
      kind="wide"
      title={t("connectors.toolsOf", { name: item.title })}
      close={close}
    >
      <div className="stack">
        <ErrorState
          error={details.error}
          again={() => void details.refetch()}
        />
        {details.isPending && <Skeleton label={t("connectors.loadingTools")} />}
        {current && tools && (
          <>
            <div className="connector-identity">
              <ConnectorIcon preset={current.preset_key} name={current.title} />
              <div>
                <strong>{current.title}</strong>
                <div className="mono muted">{current.slug}</div>
              </div>
              <Pill tone={statuses[current.status]}>
                {t(`connectors.status.${current.status}`)}
              </Pill>
            </div>
            {current.last_error && (
              <p className="connector-notice" role="status">
                {current.last_error}
              </p>
            )}
            {(current.oauth_scope || current.oauth_expires_at) && (
              <dl className="collab-facts">
                {current.oauth_scope && (
                  <>
                    <dt>{t("connectors.scopes")}</dt>
                    <dd>{current.oauth_scope}</dd>
                  </>
                )}
                {current.oauth_expires_at && (
                  <>
                    <dt>{t("connectors.expires")}</dt>
                    <dd>{formatDate(locale, current.oauth_expires_at)}</dd>
                  </>
                )}
              </dl>
            )}
            {data.tools.length > 0 && (
              <Input
                type="search"
                aria-label={t("connectors.searchTools")}
                placeholder={t("connectors.searchTools")}
                value={search}
                onChange={(event) => setSearch(event.target.value)}
              />
            )}
            {tools.length ? (
              <ul className="collab-list connector-tool-list">
                {tools.map(({ tool, description }) => (
                  <li key={tool}>
                    {description ? (
                      <details>
                        <summary>
                          <code>{tool}</code>
                        </summary>
                        <p>{description}</p>
                      </details>
                    ) : (
                      <code>{tool}</code>
                    )}
                  </li>
                ))}
              </ul>
            ) : data.tools.length ? (
              <ConnectorSearchEmpty clear={() => setSearch("")} />
            ) : (
              <EmptyState
                variant="section"
                title={t("connectors.noTools")}
                detail={t("connectors.noToolsDetail")}
              />
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
