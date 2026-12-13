import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useSearchParams } from "react-router";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../api/session";
import {
  readable,
  titleCase,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import {
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Field,
  Input,
  Pill,
  Skeleton,
} from "../components/ui/Primitives";
import { field, useAction, useRevisionDraft } from "../components/ui/action";
import { EditConflict, RevisionDelete } from "../components/ui/RevisionDialogs";
import {
  isOrgAdmin,
  isReadOnly,
  WorkspaceHeading,
  type WorkspaceProps,
} from "./Workspace";

const orgApi = "/api/browser/organizations/{org}/webhooks";
const wsApi = `${workspaceApi}/webhooks` as const;
const inheritApi = `${workspaceApi}/webhook-inheritance` as const;
const orgRegistration = `${orgApi}/{webhook}` as const;
const wsRegistration = `${wsApi}/{webhook}` as const;
type Webhook = Schema<"OutboundWebhook">;
const hookKey = (scope: Scope, defaults: boolean) =>
  defaults
    ? ["organization-webhooks", scope.org]
    : workspaceKey(scope, "webhooks");
const refreshHooks = (scope: Scope, defaults: boolean) =>
  queryClient.invalidateQueries({ queryKey: hookKey(scope, defaults) });

function RegistrationForm({
  scope,
  defaults,
  catalog,
  entry: latest,
  close,
}: {
  scope: Scope;
  defaults: boolean;
  catalog: string[];
  entry?: Webhook;
  close: () => void;
}) {
  const action = useAction();
  const draft = useRevisionDraft(latest);
  const entry = draft.initial;
  return (
    <Dialog
      open
      close={close}
      title={entry ? "Edit webhook" : "Create webhook"}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (action.pending || draft.conflicted) return;
          const form = event.currentTarget;
          const data = new FormData(form);
          const event_types = catalog.filter((value) =>
            data.getAll("event").includes(value),
          );
          const enabled = data.get("enabled") === "on";
          if (!event_types.length) {
            void action.run(async () => {
              throw new Error("Choose at least one event.");
            });
            return;
          }
          const signing_secret = field(data, "signing_secret").trim();
          const secret = form.elements.namedItem("signing_secret");
          if (secret instanceof HTMLInputElement) secret.value = "";
          data.delete("signing_secret");
          const url = field(data, "url").trim();
          void action.run(async () => {
            if (entry) {
              const body = {
                expected_revision: draft.revision ?? entry.revision,
                event_types,
                enabled,
                ...(signing_secret ? { signing_secret } : {}),
              };
              const result = defaults
                ? await api.PATCH(orgRegistration, {
                    params: { path: { org: scope.org, webhook: entry.id } },
                    body,
                  })
                : await api.PATCH(wsRegistration, {
                    params: { path: { ...scope, webhook: entry.id } },
                    body,
                  });
              if (result.response.status === 409) {
                draft.reject();
                await refreshHooks(scope, defaults);
                return;
              }
              required(result);
            } else {
              const body = { url, signing_secret, enabled, event_types };
              required(
                defaults
                  ? await api.POST(orgApi, {
                      params: { path: { org: scope.org } },
                      body,
                    })
                  : await api.POST(wsApi, { params: { path: scope }, body }),
              );
            }
            close();
            await refreshHooks(scope, defaults);
          });
        }}
      >
        {entry ? (
          <p className="collab-name">
            <code>{entry.url}</code>
            <span className="meta">
              To change the destination URL, create a new webhook.
            </span>
          </p>
        ) : (
          <Field label="HTTPS destination">
            <Input
              name="url"
              type="url"
              placeholder="https://hooks.example.com/owlspace"
              required
              autoComplete="off"
            />
          </Field>
        )}
        <Field label={entry ? "Replace signing secret" : "Signing secret"}>
          <Input
            name="signing_secret"
            type="password"
            autoComplete="new-password"
            required={!entry}
            pattern={"[A-Za-z0-9_\\-]{43}"}
            minLength={43}
            maxLength={43}
            spellCheck={false}
          />
          <span className="meta">
            Enter a 32-byte HMAC key as 43 base64url characters without padding.{" "}
            {entry
              ? "Leave blank to keep the current key."
              : "Keep a copy in your receiver. The secret is write-only."}
          </span>
        </Field>
        <fieldset className="collab-fieldset">
          <legend>Subscribed events</legend>
          {catalog.map((value) => (
            <label className="row" key={value}>
              <input
                name="event"
                type="checkbox"
                value={value}
                defaultChecked={entry?.event_types.includes(value) ?? false}
              />
              <code>{value}</code>
            </label>
          ))}
        </fieldset>
        <label className="row">
          <input
            name="enabled"
            type="checkbox"
            defaultChecked={entry?.enabled ?? true}
          />{" "}
          Enabled
        </label>
        {draft.conflicted && latest && draft.revision !== undefined && (
          <EditConflict
            revision={draft.revision}
            latestRevision={latest.revision}
            acceptLatest={draft.acceptLatest}
            refresh={() => refreshHooks(scope, defaults)}
          >
            <dl className="collab-facts">
              <dt>Status</dt>
              <dd>{latest.enabled ? "Enabled" : "Disabled"}</dd>
              <dt>Subscribed events</dt>
              <dd>{latest.event_types.join(", ")}</dd>
            </dl>
            <p className="meta">
              Re-enter the signing secret if you intended to replace it.
            </p>
          </EditConflict>
        )}
        <ErrorState error={action.error} />
        <Button
          type="submit"
          variant="primary"
          disabled={action.pending || draft.conflicted}
        >
          {entry ? "Save webhook" : "Create webhook"}
        </Button>
      </form>
    </Dialog>
  );
}

function Deliveries({
  scope,
  defaults,
  entry,
  close,
}: {
  scope: Scope;
  defaults: boolean;
  entry: Webhook;
  close: () => void;
}) {
  const history = useInfiniteQuery({
    queryKey: [...hookKey(scope, defaults), entry.id, "deliveries"],
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) => {
      const query = pageParam ? { cursor: pageParam } : {};
      return required(
        defaults
          ? await api.GET(`${orgRegistration}/deliveries`, {
              params: { path: { org: scope.org, webhook: entry.id }, query },
              signal,
            })
          : await api.GET(`${wsRegistration}/deliveries`, {
              params: { path: { ...scope, webhook: entry.id }, query },
              signal,
            }),
      );
    },
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });
  const deliveries =
    readable(history)?.pages.flatMap((page) => page.deliveries) ?? [];
  return (
    <Dialog open close={close} title="Delivery history">
      <p className="collab-name">
        <code>{entry.url}</code>
      </p>
      <Button
        disabled={history.isFetching}
        onClick={() => void history.refetch()}
      >
        Refresh history
      </Button>
      <ErrorState error={history.error} />
      {history.isPending ? (
        <Skeleton label="Loading deliveries" />
      ) : !deliveries.length ? (
        <p className="muted">No deliveries recorded.</p>
      ) : (
        <ul className="collab-list">
          {deliveries.map((row) => (
            <li key={row.id} className="collab-item">
              <div className="row spread collab-wrap">
                <strong>{row.event_type}</strong>
                <Pill>{titleCase(row.state)}</Pill>
              </div>
              <div className="meta">
                {new Date(row.created_at).toLocaleString()} ·{" "}
                {row.attempt_count} attempts
                {row.last_http_status != null &&
                  ` · HTTP ${row.last_http_status}`}
                {row.outcome_code && ` · ${titleCase(row.outcome_code)}`}
              </div>
            </li>
          ))}
        </ul>
      )}
      {history.hasNextPage && (
        <Button
          disabled={history.isFetchingNextPage}
          onClick={() => void history.fetchNextPage()}
        >
          Load more deliveries
        </Button>
      )}
    </Dialog>
  );
}

function WorkspaceInheritance({
  scope,
  writable,
}: {
  scope: Scope;
  writable: boolean;
}) {
  const action = useAction();
  const queryKey = workspaceKey(scope, "webhooks", "inheritance");
  const query = useQuery({
    queryKey,
    queryFn: async ({ signal }) =>
      required(await api.GET(inheritApi, { params: { path: scope }, signal })),
  });
  const inheritance = readable(query);
  return (
    <section className="section">
      <h2>Organization defaults</h2>
      <p className="muted">
        Inherit the Organization subscriptions in addition to the webhooks
        registered below.
      </p>
      {inheritance && (
        <label className="row">
          <input
            type="checkbox"
            checked={inheritance.inherit_org_webhooks}
            disabled={!writable || action.pending}
            onChange={({ target }) => {
              const inherit_org_webhooks = target.checked;
              void action.run(async () => {
                const result = await api.PUT(inheritApi, {
                  params: { path: scope },
                  body: {
                    expected: inheritance.inherit_org_webhooks,
                    inherit_org_webhooks,
                  },
                });
                if (result.response.status === 409) await query.refetch();
                queryClient.setQueryData(queryKey, required(result));
              });
            }}
          />{" "}
          Inherit Organization webhooks
        </label>
      )}
      <ErrorState error={query.error ?? action.error} />
    </section>
  );
}

function Registration({
  scope,
  defaults,
  entry,
  catalog,
  writable,
  canDelete,
}: {
  scope: Scope;
  defaults: boolean;
  entry: Webhook;
  catalog: string[];
  writable: boolean;
  canDelete: boolean;
}) {
  const [mode, setMode] = useState<"edit" | "deliveries" | "delete">();
  return (
    <li className="collab-item">
      <div className="row spread collab-wrap">
        <strong className="collab-name">{entry.url}</strong>
        <Pill>{entry.enabled ? "Enabled" : "Disabled"}</Pill>
      </div>
      <div className="row collab-wrap" aria-label="Subscribed events">
        {entry.event_types.map((value) => (
          <Pill key={value}>{value}</Pill>
        ))}
      </div>
      <div className="row collab-wrap">
        <Button onClick={() => setMode("deliveries")}>Delivery history</Button>
        {writable && (
          <Button onClick={() => setMode("edit")}>Edit webhook</Button>
        )}
        {canDelete && (
          <Button variant="quiet" onClick={() => setMode("delete")}>
            Delete webhook
          </Button>
        )}
      </div>
      {mode === "deliveries" && (
        <Deliveries
          scope={scope}
          defaults={defaults}
          entry={entry}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "edit" && (
        <RegistrationForm
          scope={scope}
          defaults={defaults}
          entry={entry}
          catalog={catalog}
          close={() => setMode(undefined)}
        />
      )}
      {mode === "delete" && (
        <RevisionDelete
          revision={entry.revision}
          close={() => setMode(undefined)}
          title="Delete webhook"
          label="Delete webhook"
          refresh={() => refreshHooks(scope, defaults)}
          remove={async (revision) => {
            const query = { expected_revision: revision };
            const result = defaults
              ? await api.DELETE(orgRegistration, {
                  params: {
                    path: { org: scope.org, webhook: entry.id },
                    query,
                  },
                })
              : await api.DELETE(wsRegistration, {
                  params: { path: { ...scope, webhook: entry.id }, query },
                });
            ensureOk(result.response);
          }}
        >
          <p>
            Delete <strong>{entry.url}</strong> and its delivery history?
          </p>
        </RevisionDelete>
      )}
    </li>
  );
}

export function Webhooks({ org, workspace }: WorkspaceProps) {
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const orgAdmin = isOrgAdmin(org);
  const workspaceAdmin = workspace.effective_role === "admin";
  const [search, setSearch] = useSearchParams();
  const [create, setCreate] = useState(false);
  const defaults =
    orgAdmin && (search.get("scope") === "organization" || !workspaceAdmin);
  const canDelete = defaults ? orgAdmin : workspaceAdmin;
  const writable =
    canDelete && (defaults ? !org.suspended : !isReadOnly(org, workspace));
  const hooks = useQuery({
    queryKey: hookKey(scope, defaults),
    enabled: canDelete,
    queryFn: async ({ signal }) =>
      required(
        defaults
          ? await api.GET(orgApi, {
              params: { path: { org: scope.org } },
              signal,
            })
          : await api.GET(wsApi, { params: { path: scope }, signal }),
      ),
  });
  const result = readable(hooks);
  return (
    <div className="collab-surface">
      <WorkspaceHeading
        title="Outbound webhooks"
        detail="Send selected Card events to a verified HTTPS receiver."
      >
        {writable && result && (
          <Button variant="primary" onClick={() => setCreate(true)}>
            Create webhook
          </Button>
        )}
      </WorkspaceHeading>
      {!canDelete ? (
        <EmptyState
          title="Admin access required"
          detail="Workspace and Organization administrators manage webhook subscriptions."
        />
      ) : (
        <>
          {orgAdmin && workspaceAdmin && (
            <nav className="collab-tabs row" aria-label="Webhook scope">
              <Button
                variant="quiet"
                aria-pressed={!defaults}
                onClick={() => setSearch({})}
              >
                Workspace
              </Button>
              <Button
                variant="quiet"
                aria-pressed={defaults}
                onClick={() => setSearch({ scope: "organization" })}
              >
                Organization defaults
              </Button>
            </nav>
          )}
          {!defaults && (
            <WorkspaceInheritance scope={scope} writable={writable} />
          )}
          <p className="muted">
            {defaults
              ? `Default subscriptions for ${org.name}. Workspaces can opt out of inheritance.`
              : `Additional subscriptions for ${workspace.name}.`}
          </p>
          <ErrorState error={hooks.error} />
          {hooks.isPending && (
            <Skeleton label="Loading webhook registrations" />
          )}
          {result &&
            (result.webhooks.length ? (
              <ul className="collab-list">
                {result.webhooks.map((entry) => (
                  <Registration
                    scope={scope}
                    defaults={defaults}
                    key={entry.id}
                    entry={entry}
                    catalog={result.event_types}
                    writable={writable}
                    canDelete={canDelete}
                  />
                ))}
              </ul>
            ) : (
              <EmptyState
                title="No webhooks registered"
                detail="Choose a destination and the events it should receive."
              />
            ))}
          {create && result && (
            <RegistrationForm
              scope={scope}
              defaults={defaults}
              catalog={result.event_types}
              close={() => setCreate(false)}
            />
          )}
        </>
      )}
    </div>
  );
}
