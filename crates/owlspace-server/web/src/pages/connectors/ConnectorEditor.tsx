import { useState } from "react";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import {
  composioKey,
  composioToolkits,
  createConnector,
  listPresets,
  updateConnector,
  type ConnectorLocation,
} from "../../api/connectors";
import {
  connectorSlug,
  remoteAuth,
  remoteCredentials,
  tokenMethods,
  type RemoteAuth,
} from "../../api/connector-model";
import type { Schema } from "../../api/session";
import {
  Button,
  Checkbox,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Option,
  Pill,
  SegmentedControl,
  Select,
  Skeleton,
  Textarea,
} from "../../components/ui";
import { OperationForm } from "../../components/ui/Operations";
import { field } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { ConnectorIcon } from "./ConnectorIcon";

type Preset = Schema<"ConnectorPreset">;
type Toolkit = Schema<"ComposioToolkit">;
type Connector = Schema<"ConnectorSummary">;
type Setup = { preset?: Preset; toolkit?: Toolkit };

export function ConnectorEditor({
  location,
  current,
  composioConfigured,
  close,
  changed,
}: {
  location: ConnectorLocation;
  current?: Connector | undefined;
  composioConfigured: boolean;
  close: () => void;
  changed: () => Promise<void>;
}) {
  const { t } = useLocale();
  const [setup, setSetup] = useState<Setup>();
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      open
      kind="wide"
      title={t(current ? "connectors.edit" : "connectors.add")}
      close={close}
      dismissible={!pending}
    >
      {current || setup ? (
        <ConnectorForm
          location={location}
          current={current}
          setup={setup}
          back={() => (current ? close() : setSetup(undefined))}
          busy={setPending}
          saved={async () => {
            await changed();
            close();
          }}
        />
      ) : (
        <ConnectorPicker
          org={location.org}
          composioConfigured={composioConfigured}
          choose={setSetup}
        />
      )}
    </Dialog>
  );
}

function ConnectorPicker({
  org,
  composioConfigured,
  choose,
}: {
  org: string;
  composioConfigured: boolean;
  choose: (_setup: Setup) => void;
}) {
  const { t } = useLocale();
  const [mode, setMode] = useState<"presets" | "custom" | "composio">(
    "presets",
  );
  const active = !composioConfigured && mode === "composio" ? "presets" : mode;
  return (
    <div className="stack">
      <SegmentedControl
        label={t("connectors.creationPath")}
        value={active}
        options={[
          { value: "presets", label: t("connectors.presets") },
          { value: "custom", label: t("connectors.custom") },
          ...(composioConfigured
            ? [{ value: "composio" as const, label: "Composio Cloud" }]
            : []),
        ]}
        onChange={setMode}
      />
      {active === "presets" && (
        <Presets choose={(preset) => choose({ preset })} />
      )}
      {active === "custom" && (
        <div className="connector-picker-option">
          <ConnectorIcon name="Remote MCP" />
          <div>
            <strong>{t("connectors.custom")}</strong>
            <p className="muted">{t("connectors.customDetail")}</p>
          </div>
          <Button variant="primary" onClick={() => choose({})}>
            {t("connectors.continue")}
          </Button>
        </div>
      )}
      {active === "composio" && (
        <Toolkits org={org} choose={(toolkit) => choose({ toolkit })} />
      )}
    </div>
  );
}

function Presets({ choose }: { choose: (_preset: Preset) => void }) {
  const { t } = useLocale();
  const [search, setSearch] = useState("");
  const presets = useQuery({
    queryKey: ["connector-presets"],
    queryFn: ({ signal }) => listPresets(signal),
  });
  const visible = presets.data?.filter((item) =>
    `${item.title} ${item.description}`
      .toLowerCase()
      .includes(search.trim().toLowerCase()),
  );
  return (
    <>
      <Input
        type="search"
        aria-label={t("connectors.searchPresets")}
        placeholder={t("connectors.searchPresets")}
        value={search}
        onChange={(event) => setSearch(event.target.value)}
      />
      <ErrorState error={presets.error} again={() => void presets.refetch()} />
      {presets.isPending && <Skeleton label={t("connectors.loading")} />}
      {visible &&
        (visible.length ? (
          <ul className="connector-picker-list">
            {visible.map((preset) => (
              <li key={preset.key}>
                <button
                  className="connector-picker-option"
                  type="button"
                  onClick={() => choose(preset)}
                >
                  <ConnectorIcon preset={preset.key} name={preset.title} />
                  <span>
                    <strong>{preset.title}</strong>
                    <span className="muted">{preset.description}</span>
                  </span>
                  <Pill>
                    {preset.auth_kind === "bearer"
                      ? t("connectors.auth.bearer")
                      : "OAuth"}
                  </Pill>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <EmptyState
            title={t("connectors.noMatches")}
            detail={t("connectors.trySearch")}
          />
        ))}
    </>
  );
}

function Toolkits({
  org,
  choose,
}: {
  org: string;
  choose: (_toolkit: Toolkit) => void;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState("");
  const [search, setSearch] = useState("");
  const catalog = useInfiniteQuery({
    queryKey: [...composioKey(org), "toolkits", search],
    queryFn: ({ pageParam, signal }) =>
      composioToolkits(org, search, pageParam, signal),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const items = catalog.data?.pages.flatMap((page) => page.items);
  return (
    <>
      <form
        className="connector-search"
        onSubmit={(event) => {
          event.preventDefault();
          setSearch(draft.trim());
        }}
      >
        <Input
          type="search"
          aria-label={t("connectors.searchToolkits")}
          placeholder={t("connectors.searchToolkits")}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
        />
        <Button type="submit">{t("connectors.search")}</Button>
      </form>
      <ErrorState error={catalog.error} again={() => void catalog.refetch()} />
      {catalog.isPending && <Skeleton label={t("connectors.loading")} />}
      {items &&
        (items.length ? (
          <ul className="connector-picker-list">
            {[...new Map(items.map((item) => [item.slug, item])).values()].map(
              (item) => (
                <li key={item.slug}>
                  <button
                    className="connector-picker-option"
                    type="button"
                    onClick={() => choose(item)}
                    disabled={!item.composio_managed_oauth_supported}
                  >
                    <ConnectorIcon name={item.name} />
                    <span>
                      <strong>{item.name}</strong>
                      <span className="muted">{item.slug}</span>
                    </span>
                    <Pill>
                      {t(
                        item.composio_managed_oauth_supported
                          ? "connectors.managedOAuth"
                          : "connectors.unavailable",
                      )}
                    </Pill>
                  </button>
                </li>
              ),
            )}
          </ul>
        ) : (
          <EmptyState
            title={t("connectors.noMatches")}
            detail={t("connectors.trySearch")}
          />
        ))}
      {catalog.hasNextPage && (
        <Button
          disabled={catalog.isFetching}
          onClick={() => void catalog.fetchNextPage()}
        >
          {t("connectors.more")}
        </Button>
      )}
    </>
  );
}

function ConnectorForm({
  current,
  setup,
  location,
  back,
  busy,
  saved,
}: {
  current?: Connector | undefined;
  setup?: Setup | undefined;
  location: ConnectorLocation;
  back: () => void;
  busy: (_pending: boolean) => void;
  saved: () => Promise<void>;
}) {
  const { t } = useLocale();
  const preset = setup?.preset;
  const toolkit = setup?.toolkit;
  const composio = !!toolkit || current?.driver_kind === "composio";
  const [title, setTitle] = useState(
    current?.title ?? preset?.title ?? toolkit?.name ?? "",
  );
  const [slug, setSlug] = useState(
    current?.slug ??
      preset?.key ??
      (toolkit ? connectorSlug(toolkit.slug) : undefined),
  );
  const [endpoint, setEndpoint] = useState(
    current?.endpoint_url ?? preset?.endpoint_url ?? "",
  );
  const [auth, setAuth] = useState<RemoteAuth>(
    remoteAuth.find(
      (kind) => kind === (current?.auth_kind ?? preset?.auth_kind),
    ) ?? "none",
  );
  const [replace, setReplace] = useState(false);
  const [staticClient, setStaticClient] = useState(false);
  const connectionChanged =
    !!current &&
    (current.auth_kind !== auth || current.endpoint_url !== endpoint.trim());
  const offerReplace =
    !!current &&
    !connectionChanged &&
    (auth === "bearer" || auth === "custom_headers" || auth === "oauth2");
  const replaceCredentials = !current || connectionChanged || replace;
  const staticRequired =
    !connectionChanged && !!current?.oauth_has_static_client && replace;
  const configured =
    auth === "oauth2" ? current?.oauth_has_static_client : current?.has_secret;

  return (
    <OperationForm
      label={t(current ? "common.save" : "connectors.create")}
      onPendingChange={busy}
      alternative={(pending) => (
        <Button disabled={pending} onClick={back}>
          {t(current ? "common.cancel" : "connectors.back")}
        </Button>
      )}
      onSubmit={async (data) => {
        const shared = {
          title: title.trim(),
          slug: field(data, "slug").trim(),
          description: field(data, "description"),
          enabled: data.has("enabled"),
        };
        const remote = !composio
          ? {
              endpoint_url: endpoint.trim(),
              auth_kind: auth,
              credentials:
                remoteCredentials(
                  auth,
                  data,
                  replaceCredentials,
                  staticClient || staticRequired,
                ) ?? null,
            }
          : {};
        if (current) {
          await updateConnector(location, current.id, {
            ...shared,
            ...remote,
            expected_revision: current.configuration_revision,
          });
        } else if (toolkit) {
          await createConnector(location, {
            ...shared,
            scope: location.scope,
            driver_kind: "composio",
            auth_kind: "composio_oauth",
            composio_toolkit_slug: toolkit.slug,
          });
        } else {
          await createConnector(location, {
            ...shared,
            ...remote,
            scope: location.scope,
            driver_kind: "remote_mcp",
            auth_kind: auth,
            preset_key: preset?.key ?? null,
            refresh: auth !== "oauth2",
          });
        }
        await saved();
      }}
    >
      {(pending) => (
        <fieldset className="operation-fieldset stack" disabled={pending}>
          {(preset || toolkit) && (
            <div className="connector-identity">
              <ConnectorIcon
                preset={preset?.key}
                name={preset?.title ?? toolkit?.name ?? ""}
              />
              <strong>{preset?.title ?? toolkit?.name}</strong>
            </div>
          )}
          <div className="connector-form-grid">
            <Field label={t("connectors.name")}>
              <Input
                required
                maxLength={128}
                value={title}
                onChange={(event) => setTitle(event.target.value)}
              />
            </Field>
            <Field label={t("connectors.slug")}>
              <Input
                required
                name="slug"
                className="mono"
                maxLength={64}
                value={slug ?? connectorSlug(title)}
                onChange={(event) => setSlug(event.target.value)}
              />
            </Field>
          </div>
          <Field label={t("connectors.description")}>
            <Textarea
              name="description"
              rows={2}
              maxLength={512}
              defaultValue={
                current?.description ??
                preset?.description ??
                toolkit?.description?.slice(0, 512) ??
                ""
              }
            />
          </Field>
          {!composio && (
            <>
              <Field label={t("connectors.endpoint")}>
                <Input
                  required
                  type="url"
                  value={endpoint}
                  onChange={(event) => setEndpoint(event.target.value)}
                />
              </Field>
              <Field label={t("connectors.auth")}>
                <Select
                  value={auth}
                  onValueChange={(value) => {
                    const selected = remoteAuth.find((kind) => kind === value);
                    if (selected) {
                      setAuth(selected);
                      setReplace(false);
                      setStaticClient(false);
                    }
                  }}
                >
                  {remoteAuth.map((kind) => (
                    <Option key={kind} value={kind}>
                      {t(`connectors.auth.${kind}`)}
                    </Option>
                  ))}
                </Select>
              </Field>
              {offerReplace && (
                <>
                  <div className="row collab-wrap">
                    <Pill>
                      {t(
                        configured
                          ? "connectors.credentialStored"
                          : "connectors.noCredential",
                      )}
                    </Pill>
                    <label className="row">
                      <Checkbox
                        checked={replace}
                        onChange={(event) => {
                          setReplace(event.target.checked);
                          setStaticClient(false);
                        }}
                      />
                      {t(
                        auth === "oauth2"
                          ? "connectors.changeClient"
                          : "connectors.replaceCredential",
                      )}
                    </label>
                  </div>
                  {auth === "custom_headers" &&
                    !replace &&
                    !!current.header_names.length && (
                      <p className="muted mono">
                        {current.header_names.join(", ")}
                      </p>
                    )}
                </>
              )}
              {replaceCredentials && auth === "bearer" && (
                <Field label={t("connectors.auth.bearer")}>
                  <Input
                    name="bearer"
                    type="password"
                    autoComplete="new-password"
                    required
                  />
                </Field>
              )}
              {replaceCredentials && auth === "custom_headers" && (
                <Headers
                  names={connectionChanged ? [] : (current?.header_names ?? [])}
                />
              )}
              {replaceCredentials && auth === "oauth2" && (
                <StaticClient
                  enabled={staticClient || staticRequired}
                  toggle={setStaticClient}
                  required={staticRequired}
                />
              )}
            </>
          )}
          <label className="row">
            <Checkbox
              name="enabled"
              defaultChecked={current?.enabled ?? true}
            />
            {t("connectors.enabled")}
          </label>
        </fieldset>
      )}
    </OperationForm>
  );
}

function Headers({ names }: { names: string[] }) {
  const { t } = useLocale();
  const [rows, setRows] = useState(() =>
    (names.length ? names : [""]).map((name, index) => ({ name, id: index })),
  );
  return (
    <div className="stack">
      {rows.map(({ id, name }) => (
        <div key={id} className="connector-header-row">
          <Field label={t("connectors.headerName")}>
            <Input name="header_name" defaultValue={name} required />
          </Field>
          <Field label={t("connectors.headerValue")}>
            <Input
              name="header_value"
              type="password"
              autoComplete="new-password"
              required
            />
          </Field>
          {rows.length > 1 && (
            <Button
              size="sm"
              variant="quiet"
              onClick={() => setRows(rows.filter((row) => row.id !== id))}
            >
              {t("common.remove")}
            </Button>
          )}
        </div>
      ))}
      <div>
        <Button
          size="sm"
          onClick={() =>
            setRows([...rows, { name: "", id: (rows.at(-1)?.id ?? 0) + 1 }])
          }
        >
          {t("connectors.addHeader")}
        </Button>
      </div>
    </div>
  );
}

function StaticClient({
  enabled,
  toggle,
  required,
}: {
  enabled: boolean;
  required: boolean;
  toggle: (_value: boolean) => void;
}) {
  const { t } = useLocale();
  const [method, setMethod] =
    useState<Schema<"TokenEndpointAuthMethod">>("none");
  return (
    <details className="connector-advanced" open={required || undefined}>
      <summary>{t("connectors.advanced")}</summary>
      <div className="stack">
        {!required && (
          <label className="row">
            <Checkbox
              checked={enabled}
              onChange={(event) => toggle(event.target.checked)}
            />
            {t("connectors.staticClient")}
          </label>
        )}
        {enabled && (
          <>
            <Field label={t("connectors.issuer")}>
              <Input name="issuer" type="url" required />
            </Field>
            <Field label={t("connectors.clientId")}>
              <Input name="client_id" required />
            </Field>
            <Field label={t("connectors.tokenMethod")}>
              <Select
                name="method"
                value={method}
                onValueChange={(value) => {
                  const selected = tokenMethods.find(
                    (method) => method === value,
                  );
                  if (selected) setMethod(selected);
                }}
              >
                {tokenMethods.map((value) => (
                  <Option key={value} value={value}>
                    {t(`connectors.method.${value}`)}
                  </Option>
                ))}
              </Select>
            </Field>
            {method !== "none" && (
              <Field label={t("connectors.clientSecret")}>
                <Input
                  name="client_secret"
                  type="password"
                  autoComplete="new-password"
                  required
                />
              </Field>
            )}
            <Field
              label={t("connectors.scopes")}
              hint={t("connectors.scopesHint")}
            >
              <Input name="scopes" />
            </Field>
          </>
        )}
      </div>
    </details>
  );
}
