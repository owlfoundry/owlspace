import { useEffect, useState } from "react";
import { Link, useSearchParams } from "react-router";
import { connectorScope } from "../../api/connector-model";
import type { ConnectorLocation } from "../../api/connectors";
import { useLocale } from "../../i18n/provider";
import {
  connectorsPath,
  defaultWorkspace,
  type Org,
  type Tenancy,
} from "../../routes";

const returnKey = "owlspace.connector-oauth-return";

export function rememberConnectorReturn(
  account: string,
  location: ConnectorLocation,
) {
  try {
    sessionStorage.setItem(returnKey, JSON.stringify({ account, ...location }));
  } catch {
    // The account page can link to the default workspace without session storage.
  }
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
  const [notice] = useState(() => {
    if (oauth !== "connected" && oauth !== "error") return null;
    let target: string | undefined;
    try {
      const saved = JSON.parse(sessionStorage.getItem(returnKey) ?? "null");
      if (saved?.account === account) {
        const org = organizations.find(
          (org) => org.organization_id === saved.org,
        );
        const workspace = org?.workspaces.find(
          (workspace) => workspace.workspace_id === saved.workspace,
        );
        if (org && workspace)
          target = connectorsPath(
            tenancy,
            org,
            workspace,
            connectorScope(saved.scope),
          );
      }
    } catch {
      // Use an authorized workspace as the fallback.
    }
    const fallback = defaultWorkspace(organizations);
    return {
      oauth,
      target:
        target ??
        (fallback
          ? connectorsPath(tenancy, fallback.org, fallback.workspace)
          : undefined),
    };
  });
  useEffect(() => {
    if (oauth === null) return;
    const clean = new URLSearchParams(params);
    clean.delete("oauth");
    setParams(clean, { replace: true });
    try {
      sessionStorage.removeItem(returnKey);
    } catch {
      // Storage can be unavailable in private browsing contexts.
    }
  }, [oauth, params, setParams]);
  return (
    notice && (
      <div className="connector-notice" role="status">
        <span>
          {t(
            notice.oauth === "connected"
              ? "connectors.oauthConnected"
              : "connectors.oauthError",
          )}
        </span>
        {notice.target && (
          <Link to={notice.target}>{t("connectors.open")}</Link>
        )}
      </div>
    )
  );
}
