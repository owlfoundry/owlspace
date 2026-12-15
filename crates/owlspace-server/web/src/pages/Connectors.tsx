import { useLayoutEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useSearchParams } from "react-router";
import {
  connectorCapabilities,
  workspaceCapabilities,
} from "../api/capabilities";
import {
  authorizeUrl,
  connectorActions,
  connectorScope,
  connectorScopes,
} from "../api/connector-model";
import {
  checkConnectorOAuth,
  composioConfig,
  composioKey,
  connectorDetail,
  connectorsKey,
  deleteComposioKey,
  deleteConnector,
  disconnectConnector,
  listConnectors,
  refreshConnector,
  setComposioKey,
  startConnectorOAuth,
  type ConnectorLocation,
} from "../api/connectors";
import { queryClient, type Schema } from "../api/session";
import { readable } from "../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  SegmentedControl,
  Skeleton,
} from "../components/ui";
import { ActionMenu } from "../components/ui/ActionMenu";
import { OperationForm } from "../components/ui/Operations";
import { field, useAction } from "../components/ui/action";
import { formatDate } from "../i18n/locale";
import { useLocale, type Key } from "../i18n/provider";
import { WorkspaceHeading, type WorkspaceProps } from "./Workspace";
import { ConnectorEditor } from "./connectors/ConnectorEditor";
import { ConnectorIcon } from "./connectors/ConnectorIcon";
import { rememberConnectorReturn } from "./connectors/OAuthNotice";

type Connector = Schema<"ConnectorSummary">;
const scopeLabel = {
  personal: "personal",
  workspace: "workspace",
  organization: "organization",
} as const satisfies Record<ConnectorLocation["scope"], Key>;
const statuses = {
  ready: "success",
  needs_auth: "warning",
  error: "danger",
  disabled: "neutral",
} as const;

export function Connectors(props: WorkspaceProps & { account: string }) {
  const [search, setSearch] = useSearchParams();
  const scope = connectorScope(search.get("scope"));
  return (
    <ConnectorScopeView
      key={scope}
      {...props}
      location={{
        org: props.org.organization_id,
        workspace: props.workspace.workspace_id,
        scope,
      }}
      changeScope={(scope) => setSearch({ scope })}
    />
  );
}

function ConnectorScopeView({
  org,
  workspace,
  account,
  location,
  changeScope,
}: WorkspaceProps & {
  account: string;
  location: ConnectorLocation;
  changeScope: (_scope: ConnectorLocation["scope"]) => void;
}) {
  const { t } = useLocale();
  const [editor, setEditor] = useState<Connector | "add" | null>(null);
  const [inspect, setInspect] = useState<Connector>();
  const key = connectorsKey(location.org);
  const configKey = composioKey(location.org);
  const caps = connectorCapabilities(org, workspace);
  const writable = caps[location.scope];
  const showConfig =
    location.scope === "organization" &&
    workspaceCapabilities(org, workspace).organizationAdmin;
  const items = useQuery({
    queryKey: [
      ...key,
      "list",
      location.scope,
      location.scope === "workspace" ? location.workspace : null,
    ],
    queryFn: ({ signal }) => listConnectors(location, signal),
  });
  const config = useQuery({
    queryKey: [...configKey, "config"],
    enabled: showConfig || editor === "add",
    queryFn: ({ signal }) => composioConfig(location.org, signal),
  });
  const change = async () => {
    await queryClient.invalidateQueries({ queryKey: key });
  };
  const data = readable(items);
  return (
    <div className="collab-surface connectors-page">
      <WorkspaceHeading
        title={t("settings.connectors")}
        detail={t("connectors.subtitle")}
      >
        {writable && (
          <Button variant="primary" onClick={() => setEditor("add")}>
            {t("connectors.add")}
          </Button>
        )}
      </WorkspaceHeading>
      <div className="collab-tabs">
        <SegmentedControl
          label={t("connectors.scope")}
          value={location.scope}
          options={connectorScopes.map((scope) => ({
            value: scope,
            label: t(scopeLabel[scope]),
          }))}
          onChange={changeScope}
        />
      </div>
      {showConfig && (
        <>
          {config.isPending && (
            <Skeleton label={t("connectors.loadingConfig")} />
          )}
          <ErrorState
            error={config.error}
            again={() => void config.refetch()}
          />
          {readable(config) && config.data && (
            <ComposioConfig
              org={location.org}
              status={config.data}
              writable={caps.organization}
              changed={async () => {
                await Promise.all([
                  change(),
                  queryClient.invalidateQueries({ queryKey: configKey }),
                ]);
              }}
            />
          )}
        </>
      )}
      <ErrorState error={items.error} again={() => void items.refetch()} />
      {items.isPending && <Skeleton label={t("connectors.loading")} />}
      {data &&
        (data.connectors.length ? (
          <ul className="collab-list connector-list">
            {data.connectors.map((item) => (
              <ConnectorRow
                key={item.id}
                item={item}
                location={location}
                account={account}
                writable={writable}
                changed={change}
                inspect={() => setInspect(item)}
                edit={() => setEditor(item)}
              />
            ))}
          </ul>
        ) : (
          <EmptyState
            title={t("connectors.empty")}
            detail={t(
              writable ? "connectors.emptyWrite" : "connectors.emptyRead",
            )}
          />
        ))}
      {editor && writable && (
        <ConnectorEditor
          location={location}
          current={editor === "add" ? undefined : editor}
          composioConfigured={!!readable(config)?.configured && !config.error}
          changed={change}
          close={() => setEditor(null)}
        />
      )}
      {inspect && (
        <ConnectorTools
          key={inspect.id}
          location={location}
          item={inspect}
          close={() => setInspect(undefined)}
        />
      )}
    </div>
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
  account,
  writable,
  changed,
  inspect,
  edit,
}: {
  item: Connector;
  location: ConnectorLocation;
  account: string;
  writable: boolean;
  changed: () => Promise<void>;
  inspect: () => void;
  edit: () => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const alive = useRef(false);
  const [confirmation, setConfirmation] = useState<ConnectorConfirmation>();
  const [notice, setNotice] = useState<
    "connectors.checkPending" | "connectors.refreshNeedsAuth"
  >();
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const available = connectorActions(item, writable);
  const run = (operation: () => Promise<void>) =>
    void action.run(async () => {
      setNotice(undefined);
      await operation();
    });
  const perform = async ({ kind, id, revision }: ConnectorConfirmation) => {
    if (kind === "disconnect") await disconnectConnector(location, id);
    else await deleteConnector(location, id, revision);
    await changed();
    setConfirmation(undefined);
  };
  return (
    <li className="connector-row">
      <div className="connector-row-main">
        <button
          type="button"
          className="connector-identity connector-inspect"
          onClick={inspect}
        >
          <ConnectorIcon preset={item.preset_key} name={item.title} />
          <span>
            <strong>{item.title}</strong>
            <span className="mono muted">{item.slug}</span>
          </span>
        </button>
        <div className="connector-facts">
          <Pill tone={statuses[item.status]}>
            {t(`connectors.status.${item.status}`)}
          </Pill>
          <span className="muted connector-count">
            {t("connectors.toolCount", { count: item.tool_count })}
          </span>
        </div>
        <div className="connector-row-actions">
          {available.connect && (
            <Button
              size="sm"
              variant="primary"
              disabled={action.pending}
              onClick={() =>
                run(async () => {
                  const response = await startConnectorOAuth(location, item.id);
                  if (!alive.current) return;
                  const url = authorizeUrl(response.authorization_url);
                  rememberConnectorReturn(account, location);
                  window.location.assign(url);
                })
              }
            >
              {t("connectors.connect")}
            </Button>
          )}
          {available.refresh && (
            <Button
              size="sm"
              disabled={action.pending}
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
            <Button size="sm" variant="quiet" onClick={inspect}>
              {t("connectors.tools")}
            </Button>
            {writable && (
              <Button
                size="sm"
                variant="quiet"
                disabled={action.pending}
                onClick={edit}
              >
                {t("connectors.edit")}
              </Button>
            )}
            {available.check && (
              <Button
                size="sm"
                variant="quiet"
                disabled={action.pending}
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
                disabled={action.pending}
                onClick={() =>
                  setConfirmation(
                    snapshotConnectorConfirmation("disconnect", item),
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
                disabled={action.pending}
                onClick={() =>
                  setConfirmation(snapshotConnectorConfirmation("delete", item))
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
      {confirmation && (
        <Confirm
          title={t(`connectors.${confirmation.kind}`)}
          text={t(`connectors.${confirmation.kind}Detail`, {
            name: confirmation.title,
          })}
          close={() => setConfirmation(undefined)}
          submit={() => perform(confirmation)}
        />
      )}
    </li>
  );
}

function ComposioConfig({
  org,
  status,
  writable,
  changed,
}: {
  org: string;
  status: Schema<"ComposioConfigStatus">;
  writable: boolean;
  changed: () => Promise<void>;
}) {
  const { t } = useLocale();
  const [dialog, setDialog] = useState<{
    kind: "edit" | "remove";
    revision: number | null;
  }>();
  const [pending, setPending] = useState(false);
  const close = () => setDialog(undefined);
  const revision = status.configuration_revision ?? null;
  const title = t(
    status.configured ? "connectors.updateKey" : "connectors.configureKey",
  );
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
            onClick={() => setDialog({ kind: "edit", revision })}
          >
            {title}
          </Button>
          {status.configured && revision !== null && (
            <Button
              size="sm"
              variant="quiet-danger"
              onClick={() => setDialog({ kind: "remove", revision })}
            >
              {t("common.remove")}
            </Button>
          )}
        </div>
      )}
      {dialog?.kind === "edit" && (
        <Dialog
          open
          kind="compact"
          title={title}
          close={close}
          dismissible={!pending}
        >
          <OperationForm
            label={t("common.save")}
            onPendingChange={setPending}
            onSubmit={async (data) => {
              await setComposioKey(org, {
                api_key: field(data, "api_key"),
                expected_revision: dialog.revision,
              });
              await changed();
              close();
            }}
          >
            <Field label={t("connectors.apiKey")}>
              <Input
                type="password"
                name="api_key"
                autoComplete="new-password"
                required
              />
            </Field>
          </OperationForm>
        </Dialog>
      )}
      {dialog?.kind === "remove" && dialog.revision !== null && (
        <Confirm
          title={t("connectors.removeKey")}
          text={t("connectors.removeKeyDetail")}
          close={close}
          submit={async () => {
            if (dialog.revision === null) return;
            await deleteComposioKey(org, dialog.revision);
            await changed();
            close();
          }}
        />
      )}
    </section>
  );
}

function Confirm({
  title,
  text,
  close,
  submit,
}: {
  title: string;
  text: string;
  close: () => void;
  submit: () => Promise<void>;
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
        <ErrorState error={action.error} />
        <div className="form-actions">
          <Button disabled={action.pending} onClick={close}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="danger"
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
  const details = useQuery({
    queryKey: [
      ...connectorsKey(location.org),
      "detail",
      item.id,
      item.configuration_revision,
      item.catalog_revision,
    ],
    queryFn: ({ signal }) => connectorDetail(location, item.id, signal),
  });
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
            ) : (
              <EmptyState
                title={t(
                  data.tools.length
                    ? "connectors.noMatches"
                    : "connectors.noTools",
                )}
                detail={t(
                  data.tools.length
                    ? "connectors.trySearch"
                    : "connectors.noToolsDetail",
                )}
              />
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
