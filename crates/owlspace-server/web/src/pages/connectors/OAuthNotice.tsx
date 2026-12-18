import { useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router";
import { connectorScopes } from "../../api/connector-model";
import type { ConnectorLocation } from "../../api/connectors";
import { onIdentityCleared } from "../../api/session";
import { useLocale } from "../../i18n/provider";
import { connectorsPath, type Org, type Tenancy } from "../../routes";

const returnKey = "owlspace.connector-oauth-return";
type Source = {
  scope: ConnectorLocation["scope"];
  org: string;
  workspace?: string;
  account: string;
  expires_at: number;
};

export function forgetConnectorReturn() {
  try {
    sessionStorage.removeItem(returnKey);
  } catch {
    // Storage can be unavailable; the callback can still show generic status.
  }
}

onIdentityCleared(forgetConnectorReturn);

export function rememberConnectorReturn(
  account: string,
  { org, workspace, scope }: ConnectorLocation,
  expiresAt: string,
) {
  try {
    const expires_at = Date.parse(expiresAt);
    sessionStorage.setItem(
      returnKey,
      JSON.stringify({ account, org, workspace, scope, expires_at }),
    );
  } catch {
    // The callback works without a remembered source.
  }
}

export function readConnectorNotice(
  oauth: string | null,
  account: string,
  now = Date.now(),
) {
  if (oauth !== "connected" && oauth !== "error") return null;
  let raw: string | null = null;
  try {
    raw = sessionStorage.getItem(returnKey);
  } catch {
    // Storage access is optional.
  }
  if (raw === null) return { oauth, source: null };
  try {
    const source: Source | null = JSON.parse(raw);
    if (
      source?.account === account &&
      typeof source.org === "string" &&
      (source.workspace === undefined ||
        typeof source.workspace === "string") &&
      (source.scope !== "workspace" || typeof source.workspace === "string") &&
      connectorScopes.some((scope) => scope === source.scope) &&
      Number.isFinite(source.expires_at)
    ) {
      return source.expires_at > now
        ? { oauth, source }
        : { oauth, source: null };
    }
  } catch {
    // A malformed source is not an account-bound callback.
  }
  return { oauth, source: null };
}

export function connectorNoticeTarget(
  source: Source | null,
  organizations: Org[],
  tenancy: Tenancy,
) {
  if (!source) return undefined;
  const org = organizations.find(
    ({ organization_id }) => organization_id === source.org,
  );
  if (!org) return undefined;
  const workspace = org.workspaces.find(
    ({ workspace_id, lifecycle }) =>
      workspace_id === source.workspace && lifecycle !== "deleted",
  );
  if (source.workspace !== undefined && !workspace) return undefined;
  return connectorsPath(tenancy, org, workspace, source.scope);
}

export function ConnectorOAuthNotice({
  account,
  organizations,
  tenancy,
}: {
  account: string;
  organizations: Org[];
  tenancy: Tenancy;
}) {
  const { t } = useLocale();
  const [params, setParams] = useSearchParams();
  const oauth = params.get("oauth");
  const [notice, setNotice] = useState(() =>
    readConnectorNotice(oauth, account),
  );
  useEffect(() => {
    if (oauth === null) return;
    const clean = new URLSearchParams(params);
    clean.delete("oauth");
    setParams(clean, { replace: true });
    forgetConnectorReturn();
  }, [oauth, params, setParams]);
  const expires = notice?.source?.expires_at;
  useEffect(() => {
    if (expires === undefined) return;
    const timeout = setTimeout(
      () =>
        setNotice((current) =>
          current ? { oauth: current.oauth, source: null } : null,
        ),
      Math.max(0, expires - Date.now()),
    );
    return () => clearTimeout(timeout);
  }, [expires]);
  if (!notice || (notice.source && notice.source.account !== account))
    return null;
  const target = connectorNoticeTarget(notice.source, organizations, tenancy);
  return (
    <div className="connector-notice" role="status">
      <span>
        {t(
          notice.oauth === "connected"
            ? "connectors.oauthConnected"
            : "connectors.oauthError",
        )}
      </span>
      {target && <Link to={target}>{t("connectors.open")}</Link>}
    </div>
  );
}
