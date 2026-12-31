import { isSeatQuota } from "../components/ui/Surface";
import { accountKey } from "../api/query-keys.ts";
import { ValidationError } from "../i18n/validation-error.ts";
import { ThemePicker } from "../theme";
import { languageTag } from "../i18n/locale";
import {
  owlAuthChoices,
  owlAuthLoginBody,
  providerBrand,
} from "../api/sign-in";
import { LanguagePicker } from "../i18n/LanguagePicker";
import { roleLabels } from "../i18n/labels";
import { useLocale } from "../i18n/provider";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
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
  checkApiResult,
  ensureOk,
  logoutSession,
  markSetupComplete,
  reloadSession,
  required,
  useOwlAuthConfig,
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
  Icon,
  Pill,
  Skeleton,
} from "../components/ui";
import {
  OrganizationNameFields,
  organizationNames,
} from "../components/OrganizationNameFields";
import { field, useAction } from "../components/ui/action";
import {
  isInvitation,
  safeReturn,
  rememberReturn,
  surfaceOpenId,
} from "../routes";

const hasLandingPage = new URL(appUrl("")).pathname !== "/";

export function AuthFrame({
  title,
  detail,
  children,
  kicker,
  wide = false,
  bareSignIn = false,
}: {
  title: string;
  detail?: string | undefined;
  children: ReactNode;
  kicker?: string;
  wide?: boolean;
  bareSignIn?: boolean;
}) {
  const { t, locale } = useLocale();
  return (
    <main className="entry">
      <div className="entry-bar compact-controls">
        {hasLandingPage && (
          <a className="entry-back" href={locale === "zh" ? "/zh/" : "/"}>
            <span aria-hidden="true">←</span> {t("auth.backToSite")}
          </a>
        )}
        <div className="entry-controls">
          <LanguagePicker />
          <ThemePicker compact />
        </div>
      </div>
      <div
        className={bareSignIn ? "entry-center entry-sign-in" : "entry-center"}
      >
        <header className="entry-brand">
          <img
            src={appUrl("favicon.svg")}
            alt=""
            width={bareSignIn ? 44 : 40}
            height={bareSignIn ? 44 : 40}
          />
          {kicker && <p className="eyebrow">{kicker}</p>}
          <h1>{title}</h1>
          {detail && <p className="lead">{detail}</p>}
        </header>
        {bareSignIn ? (
          children
        ) : (
          <section
            className={wide ? "entry-card entry-card--wide" : "entry-card"}
          >
            {children}
          </section>
        )}
      </div>
    </main>
  );
}

function IdentityFields({ registration = false }: { registration?: boolean }) {
  const { t } = useLocale();
  const [visible, setVisible] = useState(false);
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
        <div className="auth-password-input">
          <Input
            name="password"
            type={visible ? "text" : "password"}
            autoComplete={registration ? "new-password" : "current-password"}
            required
          />
          <Button
            variant="quiet"
            size="sm"
            icon={<Icon name={visible ? "eyeOff" : "eye"} />}
            aria-label={t(visible ? "auth.hidePassword" : "auth.showPassword")}
            aria-pressed={visible}
            onClick={() => setVisible(!visible)}
          />
        </div>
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
  await logoutSession();
  rememberReturn(null);
}

type SignInModes = Pick<
  Schema<"CapabilitiesResponse">,
  "auth_owlauth" | "auth_local_password"
>;

function ProviderMark({ brand }: { brand: ReturnType<typeof providerBrand> }) {
  if (brand === "github")
    return (
      <svg viewBox="0 0 24 24" aria-hidden="true" fill="currentColor">
        <path d="M12 2a10 10 0 0 0-3.16 19.49c.5.09.68-.22.68-.48v-1.85c-2.78.61-3.37-1.18-3.37-1.18-.45-1.15-1.11-1.45-1.11-1.45-.91-.62.07-.61.07-.61 1 .07 1.53 1.03 1.53 1.03.89 1.52 2.34 1.08 2.91.83.09-.65.35-1.08.63-1.33-2.22-.25-4.56-1.11-4.56-4.94 0-1.09.39-1.98 1.03-2.68-.1-.25-.45-1.27.1-2.64 0 0 .84-.27 2.75 1.02a9.6 9.6 0 0 1 5 0c1.91-1.29 2.75-1.02 2.75-1.02.55 1.37.2 2.39.1 2.64.64.7 1.03 1.59 1.03 2.68 0 3.84-2.34 4.69-4.57 4.94.36.31.68.92.68 1.85v2.7c0 .27.18.58.69.48A10 10 0 0 0 12 2Z" />
      </svg>
    );
  if (brand === "google")
    return (
      <svg viewBox="0 0 48 48" aria-hidden="true">
        <path
          fill="#EA4335"
          d="M24 9.5c3.54 0 6.71 1.22 9.2 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z"
        />
        <path
          fill="#4285F4"
          d="M46.98 24.55c0-1.57-.15-3.08-.38-4.55H24v9.02h12.94c-.58 2.96-2.23 5.47-4.74 7.15l7.73 6C44.44 38 46.98 31.84 46.98 24.55z"
        />
        <path
          fill="#FBBC05"
          d="M10.53 28.59a14.4 14.4 0 0 1 0-9.18l-7.97-6.19a24 24 0 0 0 0 21.56z"
        />
        <path
          fill="#34A853"
          d="M24 48c6.48 0 11.93-2.13 15.93-5.83l-7.73-6c-2.15 1.45-4.92 2.3-8.2 2.3-6.26 0-11.57-4.22-13.47-9.88l-7.97 6.19C6.51 42.62 14.62 48 24 48z"
        />
      </svg>
    );
  if (brand === "feishu" || brand === "lark")
    return (
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path fill="#3370FF" d="M3 10.5 10 21l7-8H8z" />
        <path fill="#00D6B9" d="M3 10.5 21 4l-4 9H8z" />
        <path fill="#14AFFF" d="m8 13 9 0-5 6z" />
      </svg>
    );
  return <Icon name="lock" />;
}

const lastProviderKey = "owlspace.last_auth_provider";

function readLastProvider() {
  try {
    return localStorage.getItem(lastProviderKey);
  } catch {
    return null;
  }
}

export function SignInMethods({
  modes,
  returnTo,
  consent = false,
  onLocalSuccess,
  localForm,
}: {
  modes: SignInModes;
  returnTo: string | null;
  consent?: boolean;
  onLocalSuccess: () => void;
  localForm?: ReactNode;
}) {
  const { t, locale } = useLocale();
  const action = useAction();
  const discovery = useOwlAuthConfig(modes.auth_owlauth);
  const [lastProvider] = useState(readLastProvider);
  const [continuing, setContinuing] = useState<string | undefined | null>(null);
  useEffect(() => {
    function restore(event: PageTransitionEvent) {
      if (event.persisted) setContinuing(null);
    }
    window.addEventListener("pageshow", restore);
    return () => window.removeEventListener("pageshow", restore);
  }, []);
  const choices = owlAuthChoices(
    discovery.isError ? undefined : discovery.data,
  );
  const primary =
    choices.providers.find(({ key }) => key === lastProvider)?.key ??
    choices.providers[0]?.key;
  const direct = (key?: string) => {
    if (continuing !== null) return;
    void action.run(async () => {
      setContinuing(key);
      if (key !== undefined) {
        try {
          localStorage.setItem(lastProviderKey, key);
        } catch {
          // Sign-in works without remembering a provider.
        }
      }
      try {
        const sealedReturn =
          returnTo &&
          (isInvitation(returnTo) || consent || surfaceOpenId(returnTo));
        const target = sealedReturn ? new URL(appUrl(returnTo)) : null;
        const result = required(
          await api.POST("/api/browser/auth/owlauth/login", {
            body: owlAuthLoginBody(target, key, languageTag(locale)),
          }),
        );
        rememberReturn(sealedReturn ? null : returnTo);
        const hosted = new URL(result.hosted_url);
        if (hosted.protocol !== "https:" && hosted.protocol !== "http:")
          throw new ValidationError("validation.loginAddress");
        location.assign(hosted.href);
      } catch (error) {
        setContinuing(null);
        throw error;
      }
    });
  };
  function method(label: string, icon: ReactNode, key?: string, name?: string) {
    const pending = continuing === key;
    return (
      <Button
        className="auth-provider"
        key={key === undefined ? "hosted" : `provider:${key}`}
        variant={key === primary ? "primary" : "secondary"}
        disabled={continuing !== null}
        pending={pending}
        icon={icon}
        onClick={() => direct(key)}
      >
        <span className="auth-provider-label">
          {pending
            ? name
              ? t("auth.continuingToProvider", { provider: name })
              : t("auth.continuing")
            : label}
        </span>
        {!pending && key === lastProvider && (
          <small className="auth-provider-last-used">
            {t("auth.lastUsed")}
          </small>
        )}
      </Button>
    );
  }
  return (
    <div className="sign-in-methods">
      {modes.auth_owlauth && (
        <div className="auth-provider-list">
          {discovery.isPending ? (
            <Skeleton />
          ) : (
            <>
              {choices.providers.map(({ key, brand, name }) => {
                const provider =
                  brand === "feishu" && name.toLowerCase() === "feishu"
                    ? t("auth.feishu")
                    : name;
                return method(
                  t("auth.providerSignIn", { provider }),
                  <ProviderMark brand={brand} />,
                  key,
                  provider,
                );
              })}
              {choices.hasEmail &&
                method(
                  modes.auth_local_password
                    ? `${t("auth.continueEmail")} · ${t("auth.passwordless")}`
                    : t("auth.continueEmail"),
                  <Icon name="mail" />,
                )}
              {choices.useHostedFallback &&
                method(t("auth.continueOwlAuth"), <Icon name="lock" />)}
            </>
          )}
          <ErrorState error={action.error} />
        </div>
      )}
      {modes.auth_owlauth && modes.auth_local_password && (
        <div className="auth-or">{t("auth.or")}</div>
      )}
      {modes.auth_local_password &&
        (localForm ?? <LocalLogin onSuccess={onLocalSuccess} />)}
    </div>
  );
}

function LocalLogin({ onSuccess }: { onSuccess: () => void }) {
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

function callbackNotice(code: string | null) {
  switch (code) {
    case "cancelled":
      return "auth.callbackCancelled";
    case "expired":
      return "auth.callbackExpired";
    case "unavailable":
      return "auth.callbackUnavailable";
    case "failed":
      return "auth.callbackFailed";
    default:
      return null;
  }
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
  const [callbackError] = useState(() =>
    new URLSearchParams(location.search).get("auth_error"),
  );
  const notice = callbackNotice(callbackError);
  useEffect(() => {
    if (callbackError === null) return;
    const url = new URL(window.location.href);
    if (!url.searchParams.has("auth_error")) return;
    url.searchParams.delete("auth_error");
    window.history.replaceState(window.history.state, "", url);
  }, [callbackError]);
  const returnTo = safeReturn(location.state?.returnTo);
  const bareSignIn =
    capabilities.auth_owlauth &&
    !capabilities.auth_local_password &&
    !setup.data;
  return (
    <AuthFrame
      title={t("auth.signInToOwlSpace")}
      detail={bareSignIn ? t("auth.signInDetail") : undefined}
      bareSignIn={bareSignIn}
    >
      {notice && (
        <p className="auth-callback-notice" role="status">
          {t(notice)}
        </p>
      )}
      {location.state?.confirmation && (
        <p className="confirmation" role="status">
          {String(location.state.confirmation)}
        </p>
      )}
      {setup.data && (
        <div className="callout">
          <strong>{t("auth.setupFirst")}</strong>
          <p>{t("auth.setUpTheOwnerAccountAndDefault")}</p>
          <Link className="button button--primary button--md" to="/setup">
            {t("auth.startSetup")}
          </Link>
        </div>
      )}
      {setup.isError && (
        <ErrorState error={setup.error} again={() => void setup.refetch()} />
      )}
      {!setup.data && (
        <SignInMethods
          modes={capabilities}
          returnTo={returnTo}
          onLocalSuccess={() => navigate(returnTo ?? "/", { replace: true })}
        />
      )}
      {capabilities.auth_local_signup && (
        <p className="entry-foot">
          {t("auth.noAccount")}{" "}
          <Link to="/signup">{t("auth.createAccount")}</Link>
        </p>
      )}
      {bareSignIn && (
        <footer className="entry-trust">
          <p>{t("auth.trust")}</p>
          {hasLandingPage && (
            <div className="entry-legal">
              <a href="/terms/">{t("auth.terms")}</a>
              <a href="/privacy/">{t("auth.privacy")}</a>
            </div>
          )}
        </footer>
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
            const data = new FormData(event.currentTarget);
            const body = { ...registration(data), ...organizationNames(data) };
            void action.run(async () => {
              const { response } = await api.POST("/api/browser/setup", {
                body,
              });
              if (response.status !== 404) ensureOk(response);
              await markSetupComplete(response.status);
              navigate("/login", {
                replace: true,
                state:
                  response.status === 201
                    ? { confirmation: t("auth.setupDone") }
                    : undefined,
              });
            });
          }}
        >
          <IdentityFields registration />
          <OrganizationNameFields fallbackName="OwlSpace" />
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
  const location = useLocation();
  const changedPassword = location.state?.passwordChanged === true;
  const [existingAccount, setExistingAccount] = useState(changedPassword);
  const path = `/invite/${token}`;
  const preview = useQuery({
    queryKey: accountKey("invite", "preview", { token }),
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
      checkApiResult(
        await api.POST("/api/browser/auth/invite", { body: { token } }),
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
          variant="section"
          title={t("auth.askInvite")}
          detail={t("auth.invalidInviteDetail")}
        >
          <Link to="/login">{t("auth.back")}</Link>
        </EmptyState>
      </AuthFrame>
    );
  }
  const invite = preview.data;
  const inviteError = isSeatQuota(action.error) ? (
    <div className="error" role="alert">
      {t("limits.inviteSeatUnavailable")}
    </div>
  ) : (
    <ErrorState error={action.error} />
  );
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
      {changedPassword && !session && (
        <p className="confirmation" role="status">
          {t("auth.passwordChanged")}
        </p>
      )}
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
              {inviteError}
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
              <SignInMethods
                modes={{
                  auth_local_password:
                    invite.auth_providers.includes("local_password"),
                  auth_owlauth: invite.auth_providers.includes("owlauth"),
                }}
                returnTo={path}
                onLocalSuccess={() => {}}
                localForm={
                  existingAccount ? undefined : (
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
                      {inviteError}
                      <Button
                        variant="primary"
                        type="submit"
                        disabled={action.pending}
                      >
                        {t("auth.createAndJoin")}
                      </Button>
                    </form>
                  )
                }
              />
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
          if (isInvitation(location.pathname)) {
            navigate(location.pathname, {
              replace: true,
              state: { passwordChanged: true },
            });
            return;
          }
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
