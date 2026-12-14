import { useLocale } from "../i18n/provider";
import { useEffect, useState } from "react";
import { useLocation } from "react-router";
import { api, ApiError, required, type Schema } from "../api/session";
import {
  Avatar,
  Button,
  ErrorState,
  Field,
  Pill,
  Skeleton,
  Combobox,
  Option,
} from "../components/ui";
import {
  authorizedData,
  localOnly,
  ScopeFields,
  selectedScopes,
  VerifiedForm,
  type ScopeSelection,
} from "../components/ui/Operations";
import { useAction } from "../components/ui/action";
import type { operations } from "../generated/browser-api";
import { AuthFrame, LocalLogin, OwlAuthButton, signOut } from "./Auth";

class ExpiredRequest extends Error {}
type Inspection = Schema<"OAuthConsentResponse">;
type ConsentQuery = operations["prepare_oauth_consent"]["parameters"]["query"];

function authorizationQuery(search: string): ConsentQuery {
  const params = new URLSearchParams(search);
  const read = (key: keyof ConsentQuery) => {
    if (params.getAll(key).length > 1) throw new ExpiredRequest();
    return params.get(key) ?? undefined;
  };
  const scope = read("scope");
  const state = read("state");
  return {
    client_id: read("client_id") ?? "",
    redirect_uri: read("redirect_uri") ?? "",
    response_type: read("response_type") ?? "",
    code_challenge: read("code_challenge") ?? "",
    code_challenge_method: read("code_challenge_method") ?? "",
    resource: read("resource") ?? "",
    ...(scope !== undefined && { scope }),
    ...(state !== undefined && { state }),
  };
}

async function decide(body: Schema<"OAuthConsentDecision">) {
  try {
    const { redirect_url } = authorizedData(
      await api.POST("/api/browser/oauth/consent", { body }),
    );
    window.location.assign(redirect_url);
  } catch (error) {
    if (error instanceof ApiError && [400, 404, 409].includes(error.status))
      throw new ExpiredRequest(undefined, { cause: error });
    throw error;
  }
}

function ConsentDecision({
  inspection,
  capabilities,
}: {
  inspection: Inspection;
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const { t } = useLocale();
  const [orgId, setOrgId] = useState(
    inspection.organizations[0]?.organization_id ?? "",
  );
  const [selection, setSelection] = useState<ScopeSelection>({});
  const deny = useAction();
  const org = inspection.organizations.find(
    (entry) => entry.organization_id === orgId,
  );
  const choices = (org?.workspaces ?? []).map((ws) => ({
    id: ws.workspace_id,
    name: ws.workspace_name,
    canWrite: ws.scopes.includes("write"),
  }));
  const workspaces = selectedScopes(choices, selection);
  const { client, request_token } = inspection;
  return (
    <>
      <div className="operation-card consent-client">
        <div className="row spread operation-wrap">
          <Pill>{t("oauth.only")}</Pill>
        </div>
        <span className="muted">
          {t("oauth.identity")} {client.identity_host}
        </span>
        <dl className="operation-facts">
          <div>
            <dt>{t("oauth.destination")}</dt>
            <dd>
              <code dir="ltr">{client.redirect_uri}</code>
            </dd>
          </div>
          <div>
            <dt>{t("oauth.scope")}</dt>
            <dd>
              <code>mcp</code> {t("oauth.access")}
            </dd>
          </div>
        </dl>
      </div>
      <VerifiedForm
        label={t("oauth.approve")}
        local={localOnly(capabilities)}
        disabled={
          deny.pending ||
          !org ||
          workspaces.length === 0 ||
          workspaces.length > 100
        }
        alternative={(pending) => (
          <Button
            disabled={pending || deny.pending}
            onClick={() =>
              void deny.run(() => decide({ decision: "deny", request_token }))
            }
          >
            {deny.pending ? t("oauth.denying") : t("oauth.deny")}
          </Button>
        )}
        onSubmit={async () => {
          if (org)
            await decide({
              decision: "approve",
              request_token,
              organization_id: org.organization_id,
              workspaces,
            });
        }}
      >
        {(pending) => (
          <>
            {capabilities.tenancy_mode === "multi_organization" &&
            inspection.organizations.length > 0 ? (
              <Field label={t("organization")}>
                <Combobox
                  value={orgId}
                  disabled={pending || deny.pending}
                  onValueChange={(nextValue) => {
                    setOrgId(nextValue);
                    setSelection({});
                  }}
                >
                  {inspection.organizations.map((entry) => (
                    <Option
                      key={entry.organization_id}
                      value={entry.organization_id}
                    >
                      {entry.organization_name}
                    </Option>
                  ))}
                </Combobox>
              </Field>
            ) : (
              org && (
                <p className="muted">
                  {t("oauth.orgLabel")} <strong>{org.organization_name}</strong>
                </p>
              )
            )}
            <fieldset
              className="operation-fieldset"
              disabled={pending || deny.pending}
            >
              <ScopeFields
                choices={choices}
                selected={selection}
                update={setSelection}
              />
            </fieldset>
            {workspaces.length > 100 && <p role="alert">{t("oauth.limit")}</p>}
            <p className="muted">{t("oauth.expires")}</p>
            <ErrorState
              error={
                deny.error instanceof ExpiredRequest
                  ? new Error(t("oauth.expired"))
                  : deny.error
              }
            />
          </>
        )}
      </VerifiedForm>
    </>
  );
}

function SignedConsent({
  search,
  session,
  capabilities,
}: {
  search: string;
  session: Schema<"SessionContext">;
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const { t } = useLocale();
  const [state, setState] = useState<
    { inspection: Inspection } | { error: unknown }
  >();
  const logout = useAction();
  useEffect(() => {
    const controller = new AbortController();
    async function inspect() {
      try {
        const query = authorizationQuery(search);
        if (
          !query.client_id ||
          !query.redirect_uri ||
          !query.resource ||
          !query.code_challenge ||
          query.response_type !== "code" ||
          query.code_challenge_method !== "S256"
        )
          throw new ExpiredRequest();
        const inspection = required(
          await api.GET("/api/browser/oauth/consent", {
            params: { query },
            signal: controller.signal,
          }),
        );
        if (!controller.signal.aborted) setState({ inspection });
      } catch (error) {
        if (!controller.signal.aborted)
          setState({
            error:
              error instanceof ApiError && error.status === 400
                ? new ExpiredRequest()
                : error,
          });
      }
    }
    void inspect();
    return () => controller.abort();
  }, [search]);
  return (
    <AuthFrame
      kicker={t("oauth.remoteMcp")}
      title={
        state && "inspection" in state
          ? t("oauth.clientRequests", {
              name: state.inspection.client.client_name,
            })
          : t("oauth.title")
      }
      detail={t("oauth.review")}
      wide
    >
      <div className="row spread operation-wrap consent-account">
        <div className="row">
          <Avatar name={session.display_name} />
          <div>
            <strong>{session.display_name}</strong>
            {session.email && <p className="muted">{session.email}</p>}
          </div>
        </div>
        <Button
          variant="quiet"
          disabled={logout.pending}
          onClick={() => void logout.run(signOut)}
        >
          {t("oauth.switch")}
        </Button>
      </div>
      <ErrorState error={logout.error} />
      {state === undefined ? (
        <Skeleton label={t("oauth.checking")} />
      ) : "inspection" in state ? (
        <ConsentDecision
          inspection={state.inspection}
          capabilities={capabilities}
        />
      ) : (
        <ErrorState
          error={
            state.error instanceof ExpiredRequest
              ? new Error(t("oauth.expired"))
              : state.error
          }
        />
      )}
    </AuthFrame>
  );
}

export function OAuthConsent({
  session,
  capabilities,
}: {
  session: Schema<"SessionContext"> | null;
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const { t } = useLocale();
  const { pathname, search } = useLocation();
  if (session)
    return (
      <SignedConsent
        search={search}
        session={session}
        capabilities={capabilities}
      />
    );
  return (
    <AuthFrame
      kicker={t("oauth.remoteMcp")}
      title={t("oauth.signIn")}
      detail={t("oauth.waiting")}
    >
      {capabilities.auth_local_password && <LocalLogin onSuccess={() => {}} />}
      {capabilities.auth_owlauth && (
        <OwlAuthButton
          returnTo={pathname + search}
          consent
          primary={!capabilities.auth_local_password}
        />
      )}
    </AuthFrame>
  );
}
