import { ValidationError } from "../i18n/validation-error.ts";
import { LanguagePicker } from "../i18n/LanguagePicker";
import { roleLabels } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { useState, type FormEvent, type ReactNode } from "react";
import {
  Link,
  Navigate,
  useLocation,
  useNavigate,
  useParams,
} from "react-router";
import { useQuery } from "@tanstack/react-query";

import {
  api,
  ApiError,
  appUrl,
  clearIdentity,
  ensureOk,
  reloadSession,
  required,
  useSetup,
  type Schema,
} from "../api/session";
import {
  Button,
  EmptyState,
  ErrorState,
  Field,
  Checkbox,
  Dialog,
  Input,
  Pill,
  Skeleton,
} from "../components/ui";
import { field, useAction } from "../components/ui/action";
import { isInvitation, safeReturn, rememberReturn } from "../routes";

export function AuthFrame({
  title,
  detail,
  children,
  kicker,
  wide = false,
}: {
  title: string;
  detail?: string | undefined;
  children: ReactNode;
  kicker?: string;
  wide?: boolean;
}) {
  return (
    <main className="entry">
      <div className="entry-brand">
        <img src={appUrl("favicon.svg")} alt="" width="30" height="30" />
        <span>OwlSpace</span>
        <LanguagePicker />
      </div>
      <section className={wide ? "entry-card entry-card--wide" : "entry-card"}>
        <header>
          {kicker && <p className="eyebrow">{kicker}</p>}
          <h1>{title}</h1>
          {detail && <p className="lead">{detail}</p>}
        </header>
        {children}
      </section>
    </main>
  );
}

function IdentityFields({ registration = false }: { registration?: boolean }) {
  const { t } = useLocale();
  return (
    <>
      {registration && (
        <Field label={t("auth.name")}>
          <Input name="display_name" autoComplete="name" required />
        </Field>
      )}
      <Field label={t("auth.email")}>
        <Input
          name="email"
          type="email"
          autoComplete={registration ? "email" : "username"}
          required
        />
      </Field>
      <Field label={t("auth.password")}>
        <Input
          name="password"
          type="password"
          autoComplete={registration ? "new-password" : "current-password"}
          required
        />
      </Field>
    </>
  );
}
function registration(data: FormData): Schema<"LocalRegistration"> {
  return {
    email: field(data, "email"),
    display_name: field(data, "display_name"),
    password: field(data, "password"),
  };
}

export async function signOut() {
  const { response } = await api.DELETE("/api/browser/auth/session");
  ensureOk(response);
  rememberReturn(null);
  clearIdentity();
}

export function OwlAuthButton({
  returnTo,
  primary = false,
  consent = false,
}: {
  returnTo: string | null;
  primary?: boolean;
  consent?: boolean;
}) {
  const { t } = useLocale();
  const action = useAction();
  return (
    <>
      <Button
        variant={primary ? "primary" : "secondary"}
        disabled={action.pending}
        onClick={() =>
          void action.run(async () => {
            const invite = returnTo && isInvitation(returnTo);
            const target =
              returnTo && (invite || consent)
                ? new URL(appUrl(returnTo))
                : null;
            const result = required(
              await api.POST("/api/browser/auth/owlauth/login", {
                body: {
                  return_to: target ? target.pathname + target.search : null,
                },
              }),
            );
            rememberReturn(invite || consent ? null : returnTo);
            const hosted = new URL(result.hosted_url);
            if (hosted.protocol !== "https:" && hosted.protocol !== "http:")
              throw new ValidationError("validation.loginAddress");
            location.assign(hosted.href);
          })
        }
      >
        {t("auth.continueOwlAuth")}
      </Button>
      <ErrorState error={action.error} />
    </>
  );
}

export function LocalLogin({ onSuccess }: { onSuccess: () => void }) {
  const { t } = useLocale();
  const action = useAction();
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    void action.run(async () => {
      required(
        await api.POST("/api/browser/auth/login", {
          body: {
            email: field(data, "email"),
            password: field(data, "password"),
          },
        }),
      );
      clearIdentity();
      onSuccess();
    });
  }
  return (
    <form className="stack" onSubmit={submit}>
      <IdentityFields />
      <ErrorState error={action.error} />
      <Button variant="primary" type="submit" disabled={action.pending}>
        {t(action.pending ? "auth.signingIn" : "auth.signIn")}
      </Button>
    </form>
  );
}

export function Login({
  capabilities,
}: {
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const { t } = useLocale();
  const location = useLocation();
  const navigate = useNavigate();
  const setup = useSetup();
  const returnTo = safeReturn(location.state?.returnTo);
  return (
    <AuthFrame title={t("auth.signIn")}>
      {location.state?.confirmation && (
        <p className="confirmation" role="status">
          {String(location.state.confirmation)}
        </p>
      )}
      {setup.data && (
        <div className="callout">
          <strong>{t("auth.setupFirst")}</strong>
          <p>{t("auth.setUpTheOwnerAccountAndDefault")}</p>
          <Link to="/setup">{t("auth.startSetup")}</Link>
        </div>
      )}
      {setup.isError && (
        <ErrorState error={setup.error} again={() => void setup.refetch()} />
      )}
      {capabilities.auth_local_password && (
        <LocalLogin
          onSuccess={() => navigate(returnTo ?? "/", { replace: true })}
        />
      )}
      {capabilities.auth_owlauth && (
        <div className="stack">
          <OwlAuthButton
            returnTo={returnTo}
            primary={!capabilities.auth_local_password}
          />
        </div>
      )}
      {capabilities.auth_local_signup && (
        <p className="entry-foot">
          {t("auth.noAccount")}{" "}
          <Link to="/signup">{t("auth.createAccount")}</Link>
        </p>
      )}
    </AuthFrame>
  );
}

export function Setup() {
  const { t } = useLocale();
  const navigate = useNavigate();
  const setup = useSetup();
  const action = useAction();
  if (setup.data === false) return <Navigate to="/login" replace />;
  return (
    <AuthFrame title={t("auth.owner")}>
      {setup.isPending ? (
        <Skeleton label={t("auth.checkingSetup")} />
      ) : setup.isError ? (
        <ErrorState error={setup.error} again={() => void setup.refetch()} />
      ) : (
        <form
          className="stack"
          onSubmit={(event) => {
            event.preventDefault();
            const body = registration(new FormData(event.currentTarget));
            void action.run(async () => {
              const { response } = await api.POST("/api/browser/setup", {
                body,
              });
              if (response.status === 404) {
                navigate("/login", { replace: true });
                return;
              }
              ensureOk(response);
              navigate("/login", {
                replace: true,
                state: {
                  confirmation: t("auth.setupDone"),
                },
              });
            });
          }}
        >
          <IdentityFields registration />
          <ErrorState error={action.error} />
          <Button variant="primary" type="submit" disabled={action.pending}>
            {action.pending
              ? t("auth.settingUp")
              : t("auth.createOwnerAccount")}
          </Button>
        </form>
      )}
    </AuthFrame>
  );
}

export function Signup({ enabled }: { enabled: boolean }) {
  const { t } = useLocale();
  const navigate = useNavigate();
  const action = useAction();
  if (!enabled) return <Navigate to="/login" replace />;
  return (
    <AuthFrame
      kicker={t("auth.newAccount")}
      title={t("auth.createYourAccount")}
      detail={t("auth.joinThisOwlspaceDeploymentWithYourEmail")}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const body = registration(new FormData(event.currentTarget));
          void action.run(async () => {
            required(await api.POST("/api/browser/auth/signup", { body }));
            clearIdentity();
            navigate("/", { replace: true });
          });
        }}
      >
        <IdentityFields registration />
        <ErrorState error={action.error} />
        <Button variant="primary" type="submit" disabled={action.pending}>
          {t("auth.createAccount")}
        </Button>
      </form>
      <p className="entry-foot">
        {t("auth.existingAccount")} <Link to="/login">{t("auth.signIn")}</Link>
      </p>
    </AuthFrame>
  );
}

export function Invite({
  session,
}: {
  session: Schema<"SessionContext"> | null;
}) {
  const { t } = useLocale();
  const { token = "" } = useParams();
  const navigate = useNavigate();
  const action = useAction();
  const [existingAccount, setExistingAccount] = useState(false);
  const path = `/invite/${token}`;
  const preview = useQuery({
    queryKey: ["invite", token],
    retry: false,
    gcTime: 0,
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/invites/{token}", {
          params: { path: { token } },
          signal,
        }),
      ),
    enabled: isInvitation(path),
  });
  const join = () =>
    void action.run(async () => {
      ensureOk(
        (await api.POST("/api/browser/auth/invite", { body: { token } }))
          .response,
      );
      await reloadSession();
      navigate("/", { replace: true });
    });
  if (
    !isInvitation(path) ||
    (preview.error instanceof ApiError &&
      [400, 404, 409, 410].includes(preview.error.status))
  ) {
    return (
      <AuthFrame kicker={t("auth.invitation")} title={t("auth.invalidInvite")}>
        <EmptyState
          title={t("auth.askInvite")}
          detail={t("auth.invalidInviteDetail")}
        >
          <Link to="/login">{t("auth.back")}</Link>
        </EmptyState>
      </AuthFrame>
    );
  }
  const invite = preview.data;
  return (
    <AuthFrame
      kicker={t("auth.invitation")}
      title={
        invite
          ? t("auth.joinNamed", { organization: invite.organization_name })
          : t("auth.openInvitation")
      }
      detail={
        invite?.workspace_name
          ? t("auth.invitedTo", { workspace: invite.workspace_name })
          : undefined
      }
    >
      {preview.isPending && <Skeleton label={t("auth.checkingInvite")} />}
      {preview.isError && (
        <ErrorState
          error={preview.error}
          again={() => void preview.refetch()}
        />
      )}
      {invite && (
        <>
          <div className="row spread">
            <span>{t("auth.inviteRole")}</span>
            <Pill>{t(roleLabels[invite.role])}</Pill>
          </div>
          {session ? (
            <div className="stack">
              <p>
                {t("auth.acceptAccount", {
                  account: session.email ?? session.display_name,
                })}
              </p>
              <ErrorState error={action.error} />
              <Button
                variant="primary"
                disabled={action.pending}
                onClick={join}
              >
                {t("auth.acceptInvite")}
              </Button>
              <Button
                variant="quiet"
                disabled={action.pending}
                onClick={() => void action.run(signOut)}
              >
                {t("auth.switch")}
              </Button>
            </div>
          ) : (
            <>
              {invite.auth_providers.includes("local_password") &&
                (existingAccount ? (
                  <LocalLogin onSuccess={() => {}} />
                ) : (
                  <form
                    className="stack"
                    onSubmit={(event) => {
                      event.preventDefault();
                      const body = {
                        token,
                        registration: registration(
                          new FormData(event.currentTarget),
                        ),
                      };
                      void action.run(async () => {
                        required(
                          await api.POST(
                            "/api/browser/auth/invite-registration",
                            { body },
                          ),
                        );
                        clearIdentity();
                        navigate("/", { replace: true });
                      });
                    }}
                  >
                    <IdentityFields registration />
                    <ErrorState error={action.error} />
                    <Button
                      variant="primary"
                      type="submit"
                      disabled={action.pending}
                    >
                      {t("auth.createAndJoin")}
                    </Button>
                  </form>
                ))}
              {invite.auth_providers.includes("owlauth") && (
                <div className="stack">
                  <OwlAuthButton
                    returnTo={path}
                    primary={!invite.auth_providers.includes("local_password")}
                  />
                </div>
              )}
              {invite.auth_providers.includes("local_password") && (
                <p className="entry-foot">
                  <Button
                    variant="quiet"
                    onClick={() => setExistingAccount(!existingAccount)}
                  >
                    {existingAccount
                      ? t("auth.createANewAccountInstead")
                      : t("auth.alreadyRegisteredSignInToAccept")}
                  </Button>
                </p>
              )}
            </>
          )}
        </>
      )}
    </AuthFrame>
  );
}

export function ResetPassword() {
  const { t } = useLocale();
  const { token = "" } = useParams();
  const navigate = useNavigate();
  const action = useAction();
  return (
    <AuthFrame
      kicker={t("auth.recovery")}
      title={t("auth.resetTitle")}
      detail={t("auth.resetDetail")}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const body = {
            token,
            new_password: field(
              new FormData(event.currentTarget),
              "new_password",
            ),
          };
          void action.run(async () => {
            const { response } = await api.POST(
              "/api/browser/auth/reset-password",
              { body },
            );
            ensureOk(response);
            // Drop the one-time token from the current address without leaving the confirmation view.
            clearIdentity();
            navigate("/reset-password", {
              replace: true,
              state: { resetComplete: true },
            });
          });
        }}
      >
        <Field label={t("auth.newPassword")}>
          <Input
            type="password"
            name="new_password"
            autoComplete="new-password"
            required
          />
        </Field>
        <ErrorState error={action.error} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          {t("auth.resetPassword")}
        </Button>
      </form>
      <p className="entry-foot">
        <Link to="/login">{t("auth.back")}</Link>
      </p>
    </AuthFrame>
  );
}

export function ResetComplete() {
  const { t } = useLocale();
  const here = useLocation();
  if (here.state?.resetComplete !== true)
    return <Navigate replace to="/login" />;
  return (
    <AuthFrame
      kicker={t("auth.recovery")}
      title={t("auth.resetDone")}
      detail={t("auth.resetDoneDetail")}
    >
      <Link className="button button--primary" to="/login" replace>
        {t("auth.back")}
      </Link>
    </AuthFrame>
  );
}

function PasswordForm({
  forced,
  onPendingChange,
  cancel,
}: {
  forced?: boolean;
  onPendingChange?: (_pending: boolean) => void;
  cancel?: () => void;
}) {
  const { t } = useLocale();
  const navigate = useNavigate();
  const location = useLocation();
  const action = useAction();
  const [show, setShow] = useState(false);
  return (
    <form
      className="stack password-form"
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const body = {
          current_password: field(data, "current_password"),
          new_password: field(data, "new_password"),
        };
        void action.run(async () => {
          onPendingChange?.(true);
          try {
            ensureOk(
              (await api.POST("/api/browser/auth/change-password", { body }))
                .response,
            );
          } finally {
            onPendingChange?.(false);
          }
          clearIdentity();
          if (location.pathname === "/oauth/consent") return;
          navigate("/login", {
            replace: true,
            state: {
              returnTo: safeReturn(location.pathname + location.search),
              confirmation: t("auth.passwordChanged"),
            },
          });
        });
      }}
    >
      {!forced && <p className="muted">{t("account.passwordHelp")}</p>}
      <fieldset className="operation-fieldset stack" disabled={action.pending}>
        <Field label={t("auth.currentPassword")}>
          <Input
            type={show ? "text" : "password"}
            name="current_password"
            autoComplete="current-password"
            required
          />
        </Field>
        <Field label={t("auth.newPassword")}>
          <Input
            type={show ? "text" : "password"}
            name="new_password"
            autoComplete="new-password"
            required
          />
        </Field>
        <label className="row scope-choice">
          <Checkbox
            checked={show}
            onChange={(event) => setShow(event.currentTarget.checked)}
          />
          {t("auth.showPasswords")}
        </label>
      </fieldset>
      <ErrorState error={action.error} />
      <div className="row form-actions">
        {cancel && (
          <Button disabled={action.pending} onClick={cancel}>
            {t("common.cancel")}
          </Button>
        )}
        <Button type="submit" variant="primary" disabled={action.pending}>
          {t(action.pending ? "auth.saving" : "auth.changePassword")}
        </Button>
      </div>
    </form>
  );
}

export function ChangePasswordDialog({ close }: { close: () => void }) {
  const { t } = useLocale();
  const [pending, setPending] = useState(false);
  return (
    <Dialog
      title={t("auth.changePassword")}
      open
      close={close}
      dismissible={!pending}
      kind="compact"
    >
      <PasswordForm onPendingChange={setPending} cancel={close} />
    </Dialog>
  );
}

export function PasswordGate() {
  const { t } = useLocale();
  const action = useAction();
  return (
    <AuthFrame
      kicker={t("auth.security")}
      title={t("auth.changeTemporary")}
      detail={t("auth.changeTemporaryDetail")}
    >
      <PasswordForm forced />
      <ErrorState error={action.error} />
      <Button
        variant="quiet"
        disabled={action.pending}
        onClick={() => void action.run(signOut)}
      >
        {t("nav.signOut")}
      </Button>
    </AuthFrame>
  );
}
