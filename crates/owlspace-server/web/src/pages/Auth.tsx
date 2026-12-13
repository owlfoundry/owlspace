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
  FormActions,
  Input,
  Pill,
  SettingRow,
  Skeleton,
} from "../components/ui";
import { field, useAction } from "../components/ui/action";
import { isInvitation, safeReturn, rememberReturn } from "../routes";

export function AuthFrame({
  title,
  detail,
  children,
  kicker = "OwlSpace",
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
        OwlSpace
      </div>
      <section className={wide ? "entry-card entry-card--wide" : "entry-card"}>
        <header>
          <p className="eyebrow">{kicker}</p>
          <h1>{title}</h1>
          {detail && <p className="lead">{detail}</p>}
        </header>
        {children}
      </section>
    </main>
  );
}

function IdentityFields({ registration = false }: { registration?: boolean }) {
  return (
    <>
      {registration && (
        <Field label="Display name">
          <Input name="display_name" autoComplete="name" required />
        </Field>
      )}
      <Field label="Email">
        <Input
          name="email"
          type="email"
          autoComplete={registration ? "email" : "username"}
          required
        />
      </Field>
      <Field label="Password">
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
              throw new Error("OwlAuth returned an invalid sign-in address.");
            location.assign(hosted.href);
          })
        }
      >
        Continue with OwlAuth
      </Button>
      <ErrorState error={action.error} />
    </>
  );
}

export function LocalLogin({ onSuccess }: { onSuccess: () => void }) {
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
        {action.pending ? "Signing in…" : "Sign in"}
      </Button>
    </form>
  );
}

export function Login({
  capabilities,
}: {
  capabilities: Schema<"CapabilitiesResponse">;
}) {
  const location = useLocation();
  const navigate = useNavigate();
  const setup = useSetup();
  const returnTo = safeReturn(location.state?.returnTo);
  return (
    <AuthFrame
      kicker="Welcome"
      title="Sign in to OwlSpace"
      detail="Access your Workspaces and the people and agents working with you."
    >
      {location.state?.confirmation && (
        <p className="confirmation" role="status">
          {String(location.state.confirmation)}
        </p>
      )}
      {setup.data && (
        <div className="callout">
          <strong>First time here?</strong>
          <p>Set up the owner account and default Workspace.</p>
          <Link to="/setup">Start setup →</Link>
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
          New to OwlSpace? <Link to="/signup">Create account</Link>
        </p>
      )}
    </AuthFrame>
  );
}

export function Setup() {
  const navigate = useNavigate();
  const setup = useSetup();
  const action = useAction();
  if (setup.data === false) return <Navigate to="/login" replace />;
  return (
    <AuthFrame
      kicker="First-run setup"
      title="Set up OwlSpace"
      detail="Create the owner account. OwlSpace will provision your default Workspace."
    >
      {setup.isPending ? (
        <Skeleton label="Checking setup availability" />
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
                  confirmation:
                    "Setup complete. Sign in with your new owner account.",
                },
              });
            });
          }}
        >
          <IdentityFields registration />
          <ErrorState error={action.error} />
          <Button variant="primary" type="submit" disabled={action.pending}>
            {action.pending ? "Setting up…" : "Create owner account"}
          </Button>
        </form>
      )}
    </AuthFrame>
  );
}

export function Signup({ enabled }: { enabled: boolean }) {
  const navigate = useNavigate();
  const action = useAction();
  if (!enabled) return <Navigate to="/login" replace />;
  return (
    <AuthFrame
      kicker="New account"
      title="Create your account"
      detail="Join this OwlSpace deployment with your email address."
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
          Create account
        </Button>
      </form>
      <p className="entry-foot">
        Already have an account? <Link to="/login">Sign in</Link>
      </p>
    </AuthFrame>
  );
}

export function Invite({
  session,
}: {
  session: Schema<"SessionContext"> | null;
}) {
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
      <AuthFrame kicker="Invitation" title="Invitation unavailable">
        <EmptyState
          title="Ask for a new invitation"
          detail="This link may have expired, been revoked, or already been used."
        >
          <Link to="/login">Back to sign in</Link>
        </EmptyState>
      </AuthFrame>
    );
  }
  const invite = preview.data;
  return (
    <AuthFrame
      kicker="Invitation"
      title={invite ? `Join ${invite.organization_name}` : "Open invitation"}
      detail={
        invite?.workspace_name
          ? `You’ve been invited to the ${invite.workspace_name} Workspace.`
          : undefined
      }
    >
      {preview.isPending && <Skeleton label="Checking invitation" />}
      {preview.isError && (
        <ErrorState
          error={preview.error}
          again={() => void preview.refetch()}
        />
      )}
      {invite && (
        <>
          <div className="row spread">
            <span>Invitation role</span>
            <Pill>{invite.role}</Pill>
          </div>
          {session ? (
            <div className="stack">
              <p>
                Accept as{" "}
                <strong>{session.email ?? session.display_name}</strong>, or
                switch to another account.
              </p>
              <ErrorState error={action.error} />
              <Button
                variant="primary"
                disabled={action.pending}
                onClick={join}
              >
                Accept invitation
              </Button>
              <Button
                variant="quiet"
                disabled={action.pending}
                onClick={() => void action.run(signOut)}
              >
                Sign out and switch account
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
                      Create account and join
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
                      ? "Create a new account instead"
                      : "Already registered? Sign in to accept"}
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
  const { token = "" } = useParams();
  const navigate = useNavigate();
  const action = useAction();
  return (
    <AuthFrame
      kicker="Account recovery"
      title="Reset your password"
      detail="This is a one-time link issued by the instance owner. Choose a new password for your account."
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
        <Field label="New password">
          <Input
            type="password"
            name="new_password"
            autoComplete="new-password"
            required
          />
        </Field>
        <ErrorState error={action.error} />
        <Button type="submit" variant="primary" disabled={action.pending}>
          Reset password
        </Button>
      </form>
      <p className="entry-foot">
        <Link to="/login">Back to sign in</Link>
      </p>
    </AuthFrame>
  );
}

export function ResetComplete() {
  const here = useLocation();
  if (here.state?.resetComplete !== true)
    return <Navigate replace to="/login" />;
  return (
    <AuthFrame
      kicker="Account recovery"
      title="Password reset complete"
      detail="You can sign in using the new password."
    >
      <Link className="button button--primary" to="/login" replace>
        Back to sign in
      </Link>
    </AuthFrame>
  );
}

export function PasswordForm({ forced = false }: { forced?: boolean }) {
  const navigate = useNavigate();
  const location = useLocation();
  const action = useAction();
  const PasswordField = forced ? Field : SettingRow;
  const submit = (
    <Button
      type="submit"
      variant={forced ? "primary" : "secondary"}
      disabled={action.pending}
    >
      Change password
    </Button>
  );
  return (
    <form
      className={forced ? "stack settings-form" : "settings-card-form"}
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const body = {
          current_password: field(data, "current_password"),
          new_password: field(data, "new_password"),
        };
        void action.run(async () => {
          ensureOk(
            (await api.POST("/api/browser/auth/change-password", { body }))
              .response,
          );
          clearIdentity();
          if (location.pathname === "/oauth/consent") return;
          navigate("/login", {
            replace: true,
            state: {
              returnTo: safeReturn(location.pathname),
              confirmation:
                "Password changed. Sign in again with your new password.",
            },
          });
        });
      }}
    >
      <PasswordField label="Current password">
        <Input
          type="password"
          name="current_password"
          autoComplete="current-password"
          required
        />
      </PasswordField>
      <PasswordField label="New password">
        <Input
          type="password"
          name="new_password"
          autoComplete="new-password"
          required
        />
      </PasswordField>
      <ErrorState error={action.error} />
      {forced ? submit : <FormActions>{submit}</FormActions>}
    </form>
  );
}

export function PasswordGate() {
  const action = useAction();
  return (
    <AuthFrame
      kicker="Account security"
      title="Change your temporary password"
      detail="Set a new password before continuing to your Workspaces."
    >
      <PasswordForm forced />
      <ErrorState error={action.error} />
      <Button
        variant="quiet"
        disabled={action.pending}
        onClick={() => void action.run(signOut)}
      >
        Sign out
      </Button>
    </AuthFrame>
  );
}
