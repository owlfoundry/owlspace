import { accountKey } from "../../api/query-keys.ts";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import {
  composioConfigOptions,
  composioToolkitOptions,
  createConnector,
  listPresets,
  updateConnector,
  type ConnectorLocation,
} from "../../api/connectors";
import {
  connectorSlug,
  connectorSlugPattern,
  validConnectorSlug,
  remoteAuth,
  remoteCredentials,
  tokenMethods,
  type RemoteAuth,
} from "../../api/connector-model";
import { isReadDenied, queryClient, type Schema } from "../../api/session";
import { readable } from "../../api/workspace";
import { ValidationError } from "../../i18n/validation-error";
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
import { field, isRevisionConflict } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { ConnectorIcon } from "./ConnectorIcon";
import { RevisionReview, useConnectorRevision } from "./RevisionReview";

type Preset = Schema<"ConnectorPreset">;
type Toolkit = Schema<"ComposioToolkit">;
type Connector = Schema<"ConnectorSummary">;
type Setup =
  | { preset?: Preset; toolkit?: never; configurationRevision?: never }
  | { preset?: never; toolkit: Toolkit; configurationRevision: number };

export function ConnectorEditor({
  location,
  current,
  projectRevision,
  projectReady,
  projectFeedback,
  reload,
  close,
  changed,
}: {
  location: ConnectorLocation;
  current?: Connector | undefined;
  projectRevision: number | undefined;
  projectReady: boolean;
  projectFeedback: ReactNode;
  reload: (_id: string) => Promise<Connector | undefined>;
  close: () => void;
  changed: () => Promise<void>;
}) {
  const { t } = useLocale();
  const [setup, setSetup] = useState<Setup>();
  const [pending, setPending] = useState(false);
  const toolkitChanged =
    !!setup?.toolkit && setup.configurationRevision !== projectRevision;
  useLayoutEffect(() => {
    // Keep the submitted form and its dialog lock until that request settles.
    if (toolkitChanged && !pending) setSetup(undefined);
  }, [pending, toolkitChanged]);
  return (
    <Dialog
      open
      kind="wide"
      title={t(current ? "connectors.edit" : "connectors.add")}
      close={close}
      dismissible={!pending}
    >
      {current || (setup && (!toolkitChanged || pending)) ? (
        <ConnectorForm
          location={location}
          current={current}
          setup={setup}
          toolkitUnavailable={
            !!setup?.toolkit && (!projectReady || toolkitChanged)
          }
          projectFeedback={
            toolkitChanged ? (
              <p role="status">{t("connectors.toolkitChanged")}</p>
            ) : (
              projectFeedback
            )
          }
          reload={() =>
            current ? reload(current.id) : Promise.resolve(undefined)
          }
          back={() => (current ? close() : setSetup(undefined))}
          busy={setPending}
          saved={async () => {
            close();
            await changed();
          }}
        />
      ) : (
        <ConnectorPicker
          org={location.org}
          projectRevision={projectReady ? projectRevision : undefined}
          projectFeedback={projectFeedback}
          choose={setSetup}
        />
      )}
    </Dialog>
  );
}

function ConnectorPicker({
  org,
  projectRevision,
  projectFeedback,
  choose,
}: {
  org: string;
  projectRevision: number | undefined;
  projectFeedback: ReactNode;
  choose: (_setup: Setup) => void;
}) {
  const { t } = useLocale();
  const [mode, setMode] = useState<"presets" | "custom" | "composio">(
    "presets",
  );
  return (
    <div className="stack">
      <SegmentedControl
        label={t("connectors.creationPath")}
        value={mode}
        options={[
          { value: "presets", label: t("connectors.presets") },
          { value: "custom", label: t("connectors.custom") },
          { value: "composio", label: "Composio Cloud" },
        ]}
        onChange={setMode}
      />
      {mode === "presets" && (
        <Presets choose={(preset) => choose({ preset })} />
      )}
      {mode === "custom" && (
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
      {mode === "composio" &&
        (projectRevision === undefined ? (
          projectFeedback
        ) : (
          <Toolkits
            org={org}
            revision={projectRevision}
            choose={(toolkit) =>
              choose({ toolkit, configurationRevision: projectRevision })
            }
          />
        ))}
    </div>
  );
}

export function ConnectorSearchEmpty({
  clear,
}: {
  clear: (() => void) | undefined;
}) {
  const { t } = useLocale();
  return (
    <EmptyState
      variant={clear ? "filtered" : "section"}
      title={t("connectors.noMatches")}
    >
      {clear && (
        <Button size="sm" onClick={clear}>
          {t("connectors.clearSearch")}
        </Button>
      )}
    </EmptyState>
  );
}

function Presets({ choose }: { choose: (_preset: Preset) => void }) {
  const { t } = useLocale();
  const [search, setSearch] = useState("");
  const presets = useQuery({
    queryKey: accountKey("connector-presets", "list"),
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
          <ConnectorSearchEmpty
            clear={search.trim() ? () => setSearch("") : undefined}
          />
        ))}
    </>
  );
}

function Toolkits({
  org,
  revision,
  choose,
}: {
  org: string;
  revision: number;
  choose: (_toolkit: Toolkit) => void;
}) {
  const { t } = useLocale();
  const [draft, setDraft] = useState("");
  const [search, setSearch] = useState("");
  const catalog = useInfiniteQuery(
    composioToolkitOptions(org, revision, search),
  );
  const denied = isReadDenied(catalog.error);
  useLayoutEffect(() => {
    if (denied)
      void queryClient.invalidateQueries({
        queryKey: composioConfigOptions(org).queryKey,
        exact: true,
      });
  }, [denied, org]);
  const items = readable(catalog)?.pages.flatMap((page) => page.items);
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
          <ConnectorSearchEmpty
            clear={
              search
                ? () => {
                    setDraft("");
                    setSearch("");
                  }
                : undefined
            }
          />
        ))}
      {items && catalog.hasNextPage && (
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

type ConnectorFormProps = {
  current?: Connector | undefined;
  setup?: Setup | undefined;
  location: ConnectorLocation;
  toolkitUnavailable: boolean;
  projectFeedback: ReactNode;
  back: () => void;
  busy: (_pending: boolean) => void;
  saved: () => Promise<void>;
};

function ConnectorForm({
  current,
  reload,
  ...props
}: ConnectorFormProps & {
  reload: () => Promise<Connector | undefined>;
}) {
  const { t } = useLocale();
  const draft = useConnectorRevision(current, reload);
  return (
    <ConnectorFormFields
      {...props}
      key={draft.base?.configuration_revision ?? "create"}
      current={draft.base}
      reject={draft.reject}
      review={
        draft.review && (
          <RevisionReview
            draft={draft}
            describe={(latest) => (
              <>
                <p>
                  {t("connectors.latestConnector", {
                    name: latest.title,
                    slug: latest.slug,
                  })}
                </p>
                <p>{latest.endpoint_url}</p>
                <p>
                  {t(
                    latest.enabled
                      ? "connectors.enabled"
                      : "connectors.status.disabled",
                  )}{" "}
                  · {t("connectors.auth")}:{" "}
                  {latest.auth_kind === "composio_oauth"
                    ? "Composio OAuth"
                    : t(`connectors.auth.${latest.auth_kind}`)}
                </p>
                <p className="muted">{t("connectors.reloadDraft")}</p>
              </>
            )}
          />
        )
      }
    />
  );
}

export function connectorFormDefaults(current?: Connector, setup?: Setup) {
  const preset = setup?.preset;
  const toolkit = setup?.toolkit;
  return {
    title: current?.title ?? preset?.title ?? toolkit?.name ?? "",
    slug:
      current?.slug ??
      preset?.key ??
      (toolkit ? connectorSlug(toolkit.slug) : undefined),
    endpoint: current?.endpoint_url ?? preset?.endpoint_url ?? "",
    auth:
      remoteAuth.find(
        (kind) => kind === (current?.auth_kind ?? preset?.auth_kind),
      ) ?? "none",
    description:
      current?.description ??
      preset?.description ??
      toolkit?.description?.slice(0, 512) ??
      "",
    enabled: current?.enabled ?? true,
  };
}

export function connectorFormValues(
  data: FormData,
  {
    title,
    endpoint,
    auth,
    composio,
    replaceCredentials,
    staticClient,
  }: {
    title: string;
    endpoint: string;
    auth: RemoteAuth;
    composio: boolean;
    replaceCredentials: boolean;
    staticClient: boolean;
  },
) {
  const slug = field(data, "slug");
  if (!validConnectorSlug(slug))
    throw new ValidationError("connectors.slugRule");
  return {
    shared: {
      title: title.trim(),
      slug,
      description: field(data, "description"),
      enabled: data.has("enabled"),
    },
    remote: composio
      ? {}
      : {
          endpoint_url: endpoint.trim(),
          auth_kind: auth,
          credentials:
            remoteCredentials(auth, data, replaceCredentials, staticClient) ??
            null,
        },
  };
}

function ConnectorFormFields({
  current,
  setup,
  location,
  toolkitUnavailable,
  projectFeedback,
  back,
  busy,
  saved,
  reject,
  review,
}: ConnectorFormProps & { reject: () => void; review: ReactNode }) {
  const { t } = useLocale();
  const fields = useRef<HTMLFieldSetElement>(null);
  const preset = setup?.preset;
  const toolkit = setup?.toolkit;
  const composio = !!toolkit || current?.driver_kind === "composio";
  const defaults = connectorFormDefaults(current, setup);
  const [title, setTitle] = useState(defaults.title);
  const [slug, setSlug] = useState(defaults.slug);
  const [endpoint, setEndpoint] = useState(defaults.endpoint);
  const [auth, setAuth] = useState(defaults.auth);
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
  const slugValue = slug ?? connectorSlug(title);
  const slugInvalid = !validConnectorSlug(slugValue);

  return (
    <OperationForm
      label={t(current ? "common.save" : "connectors.create")}
      onPendingChange={busy}
      disabled={!!review || toolkitUnavailable || slugInvalid}
      alternative={(pending) => (
        <Button disabled={pending} onClick={back}>
          {t(current ? "common.cancel" : "connectors.back")}
        </Button>
      )}
      onSubmit={async (data) => {
        const { shared, remote } = connectorFormValues(data, {
          title,
          endpoint,
          auth,
          composio,
          replaceCredentials,
          staticClient: staticClient || staticRequired,
        });
        if (current) {
          try {
            await updateConnector(location, current.id, {
              ...shared,
              ...remote,
              expected_revision: current.configuration_revision,
            });
          } catch (error) {
            if (!isRevisionConflict(error)) throw error;
            reject();
            return;
          }
        } else if (toolkit) {
          const project = queryClient.getQueryState(
            composioConfigOptions(location.org).queryKey,
          );
          if (
            project?.status !== "success" ||
            project.isInvalidated ||
            !project.data?.configured ||
            project.data.configuration_revision !== setup.configurationRevision
          ) {
            throw new ValidationError("connectors.toolkitChanged");
          }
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
        fields.current
          ?.querySelectorAll<HTMLInputElement>('input[type="password"]')
          .forEach((input) => {
            input.value = "";
          });
        await saved();
      }}
    >
      {(pending) => (
        <fieldset
          ref={fields}
          className="operation-fieldset stack"
          disabled={pending}
        >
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
            <Field label={t("connectors.slug")} hint={t("connectors.slugRule")}>
              <Input
                required
                name="slug"
                className="mono"
                maxLength={64}
                pattern={connectorSlugPattern}
                aria-invalid={slugInvalid && Boolean(title || slug)}
                value={slugValue}
                onChange={(event) => setSlug(event.target.value)}
              />
            </Field>
          </div>
          <Field label={t("connectors.description")}>
            <Textarea
              name="description"
              rows={2}
              maxLength={512}
              defaultValue={defaults.description}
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
          {review}
          {toolkitUnavailable && projectFeedback}
          <label className="row">
            <Checkbox name="enabled" defaultChecked={defaults.enabled} />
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
