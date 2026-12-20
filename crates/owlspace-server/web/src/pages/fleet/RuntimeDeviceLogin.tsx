import { useEffect, useRef, useState } from "react";
import {
  api,
  ApiError,
  required,
  sessionProof,
  type Schema,
} from "../../api/session";
import { Button, ErrorState } from "../../components/ui";
import { useLocale } from "../../i18n/provider";
import { useNavigationDraft } from "../../components/ui/navigation-lock";
import type { BindingPath } from "./Runtime";
import {
  DeviceLoginSession,
  loginActive,
  type DeviceLoginState,
  type LoginProvider,
} from "./device-login";

const loginRoute =
  "/api/browser/organizations/{org}/workspaces/{workspace}/machines/{machine}/runtime-logins/{operation}";

// A time-bound request ID keeps an old operation from becoming a new login
// after Core has pruned its idempotency record.
function deviceOperationId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  const time = Date.now();
  const data = new DataView(bytes.buffer);
  data.setUint32(0, Math.floor(time / 0x10000));
  data.setUint16(4, time % 0x10000);
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x70;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join(
    "",
  );
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function devicePage(challenge: Schema<"RuntimeDeviceChallenge">) {
  switch (challenge.page) {
    case "codex":
      return "https://auth.openai.com/codex/device";
    case "kimi_china":
      return `https://www.kimi.com/code/authorize_device?${new URLSearchParams({ user_code: challenge.user_code })}`;
    case "kimi_global":
      return `https://www.kimi.ai/code/authorize_device?${new URLSearchParams({ user_code: challenge.user_code })}`;
  }
}

export function RuntimeDeviceLogin({
  binding,
  account,
  provider,
  onActiveChange,
  refresh,
}: {
  binding: BindingPath;
  account: string;
  provider: LoginProvider | undefined;
  onActiveChange: (_active: boolean) => void;
  refresh: () => void;
}) {
  const { t } = useLocale();
  const { org, workspace, machine } = binding;
  const [state, setState] = useState<DeviceLoginState>({});
  const session = useRef<DeviceLoginSession>(null);
  useEffect(() => {
    const proof = sessionProof(account, { org, workspace });
    const controller = new DeviceLoginSession(
      async (action, operation, signal, provider = "codex") => {
        const options = {
          params: { path: { org, workspace, machine, operation } },
          headers: proof(),
          signal,
        };
        const result =
          action === "start"
            ? await api.POST(loginRoute, { ...options, body: { provider } })
            : action === "cancel"
              ? await api.DELETE(loginRoute, options)
              : await api.PUT(loginRoute, options);
        proof();
        return required(result);
      },
      (failure) =>
        failure instanceof ApiError
          ? failure.status >= 400 && failure.status < 500
          : failure instanceof DOMException && failure.name === "AbortError",
      setState,
      refresh,
    );
    session.current = controller;
    return () => {
      controller.dispose();
      session.current = null;
    };
  }, [account, org, workspace, machine, refresh]);

  const { error, verifying, action } = state;
  const active = loginActive(state);
  const record =
    active || state.record?.provider === provider ? state.record : undefined;
  useNavigationDraft(active, "machine", "runtimeAccounts.leaveLogin");
  useEffect(() => onActiveChange(active), [active, onActiveChange]);
  const link =
    provider && record?.provider === provider && active && !action && !verifying
      ? record.challenge
      : undefined;
  if (!provider && !active && !record && !error) return null;
  return (
    <div className="runtime-account-login">
      {link && (
        <div className="runtime-device-challenge stack">
          <p>{t("runtimeAccounts.deviceInstructions")}</p>
          <code dir="ltr">{link.user_code}</code>
          <a
            className="button button--primary button--md"
            href={devicePage(link)}
            target="_blank"
            rel="noreferrer"
          >
            {t("runtimeAccounts.openDevice")}
          </a>
        </div>
      )}
      {(active || record) && (
        <p className="muted" role="status">
          {t(
            verifying
              ? "runtimeAccounts.login.verifying"
              : `runtimeAccounts.login.${record?.status ?? "pending"}`,
          )}
        </p>
      )}
      <ErrorState error={error} />
      <div className="row operation-wrap">
        {active ? (
          <Button
            pending={action === "cancel"}
            disabled={action === "start"}
            onClick={() => void session.current?.cancel()}
          >
            {t("runtimeAccounts.cancel")}
          </Button>
        ) : (
          provider && (
            <Button
              size="sm"
              onClick={() =>
                void session.current?.start(deviceOperationId(), provider)
              }
            >
              {t("runtimeAccounts.webAdd")}
            </Button>
          )
        )}
      </div>
    </div>
  );
}
