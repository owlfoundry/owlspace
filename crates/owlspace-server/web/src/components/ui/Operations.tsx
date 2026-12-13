import {
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import { api, ApiError, type Schema } from "../../api/session";
import {
  Button,
  CodeBlock,
  Dialog,
  ErrorState,
  Field,
  Input,
  Select,
} from "./Primitives";
import { field, useAction } from "./action";

export type AuthModes = Pick<
  Schema<"CapabilitiesResponse">,
  "auth_local_password" | "auth_owlauth"
>;
export const localOnly = (modes: AuthModes) =>
  modes.auth_local_password && !modes.auth_owlauth;

class PasswordNeeded extends Error {}

export function authorized<T>(result: {
  response: Response;
  data?: T;
  error?: unknown;
}) {
  const { response, error } = result;
  if (
    response.status === 403 &&
    typeof error === "object" &&
    error &&
    "code" in error &&
    error.code === "step_up_required"
  )
    throw new PasswordNeeded();
  if (!response.ok) throw new ApiError(response.status);
  return result.data;
}

export function authorizedData<T>(result: {
  response: Response;
  data?: T;
  error?: unknown;
}): T {
  const data = authorized(result);
  if (data === undefined)
    throw new Error("The server returned an empty response.");
  return data;
}

export function VerifiedForm({
  local = false,
  label,
  onSubmit,
  onPendingChange,
  children,
  disabled = false,
  alternative,
}: {
  local?: boolean;
  label: string;
  onSubmit: (_data: FormData) => Promise<void>;
  onPendingChange?: (_pending: boolean) => void;
  children?: ReactNode | ((_pending: boolean) => ReactNode);
  disabled?: boolean;
  alternative?: (_pending: boolean) => ReactNode;
}) {
  const action = useAction();
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [requestedPassword, setRequestedPassword] = useState(false);
  const needsPassword = local || requestedPassword;
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (disabled || action.pending) return;
    const form = event.currentTarget;
    const data = new FormData(form);
    const input = form.elements.namedItem("step_up_password");
    if (input instanceof HTMLInputElement) input.value = "";
    void action.run(async () => {
      onPendingChange?.(true);
      try {
        if (needsPassword) {
          const { response } = await api.POST(
            "/api/browser/auth/confirm-password",
            { body: { password: field(data, "step_up_password") } },
          );
          data.delete("step_up_password");
          if (!mounted.current) return;
          if (response.status === 401)
            throw new Error("That password is incorrect. Try again.");
          authorized({ response });
        }
        await onSubmit(data);
      } catch (error) {
        if (mounted.current && error instanceof PasswordNeeded)
          setRequestedPassword(true);
        throw error;
      } finally {
        if (mounted.current) onPendingChange?.(false);
      }
    });
  }
  const submitButton = (
    <Button
      type="submit"
      variant="primary"
      disabled={action.pending || disabled}
    >
      {action.pending ? "Working…" : label}
    </Button>
  );
  return (
    <form className="stack" onSubmit={submit}>
      {typeof children === "function" ? children(action.pending) : children}
      {needsPassword && (
        <Field label="Confirm your password">
          <Input
            name="step_up_password"
            type="password"
            autoComplete="current-password"
            required
          />
        </Field>
      )}
      {action.error instanceof PasswordNeeded ? (
        <p className="muted" role="status">
          Confirm your password to continue.
        </p>
      ) : (
        <ErrorState error={action.error} />
      )}
      {alternative ? (
        <div className="row verified-actions">
          {alternative(action.pending)}
          {submitButton}
        </div>
      ) : (
        submitButton
      )}
    </form>
  );
}

export type Reveal = {
  label: string;
  value: string;
  command?: string;
  detail?: string;
  setupId?: string;
};
export function SecretReveal({
  reveal,
  close,
}: {
  reveal: Reveal;
  close: () => void;
}) {
  return (
    <Dialog title={reveal.label} open close={close}>
      <p className="callout">Copy this secret now. It won’t be shown again.</p>
      <div className="stack" aria-label="One-time secret">
        <CodeBlock code={reveal.value} />
      </div>
      {reveal.setupId && (
        <p className="muted">
          Setup ID <code dir="ltr">{reveal.setupId}</code>
        </p>
      )}
      {reveal.command && (
        <div className="stack" aria-label="Terminal command">
          <CodeBlock code={reveal.command} prompt />
          {reveal.detail && <p className="muted">{reveal.detail}</p>}
        </div>
      )}
      <Button onClick={close}>Done</Button>
    </Dialog>
  );
}

export function ConfirmAction({
  title,
  detail,
  label,
  close,
  perform,
}: {
  title: string;
  detail: string;
  label: string;
  close: () => void;
  perform: () => Promise<void>;
}) {
  const action = useAction();
  return (
    <Dialog
      open
      title={title}
      close={() => {
        if (!action.pending) close();
      }}
    >
      <p>{detail}</p>
      <ErrorState error={action.error} />
      <div className="row operation-actions">
        <Button disabled={action.pending} onClick={close}>
          Cancel
        </Button>
        <Button
          variant="danger"
          disabled={action.pending}
          onClick={() =>
            void action.run(async () => {
              await perform();
              close();
            })
          }
        >
          {action.pending ? "Working…" : label}
        </Button>
      </div>
    </Dialog>
  );
}

type Scope = Schema<"PatScope">;
type ScopeChoice = { id: string; name: string; canWrite: boolean };
export type ScopeSelection = Record<string, Scope | undefined>;
export function selectedScopes(
  choices: ScopeChoice[],
  selected: ScopeSelection,
) {
  return choices.flatMap(({ id, canWrite }) => {
    const scope = selected[id];
    return scope
      ? [{ workspace_id: id, scope: canWrite ? scope : ("read" as const) }]
      : [];
  });
}
export function ScopeFields({
  choices,
  selected,
  update,
}: {
  choices: ScopeChoice[];
  selected: ScopeSelection;
  update: (_next: ScopeSelection) => void;
}) {
  return (
    <fieldset className="scope-choices">
      <legend>Workspace access</legend>
      {choices.length ? (
        choices.map(({ id, name, canWrite }) => (
          <div className="scope-choice" key={id}>
            <label className="row">
              <input
                type="checkbox"
                checked={!!selected[id]}
                onChange={(event) =>
                  update({
                    ...selected,
                    [id]: event.target.checked ? "read" : undefined,
                  })
                }
              />
              <span>{name}</span>
            </label>
            {canWrite && selected[id] ? (
              <Select
                aria-label={`Access for ${name}`}
                value={selected[id]}
                onChange={(event) =>
                  update({
                    ...selected,
                    [id]: event.target.value === "write" ? "write" : "read",
                  })
                }
              >
                <option value="read">Read</option>
                <option value="write">Read and write</option>
              </Select>
            ) : (
              <span className="muted">
                {canWrite ? "Read or write" : "Read only"}
              </span>
            )}
          </div>
        ))
      ) : (
        <p className="muted">No Workspaces are available.</p>
      )}
    </fieldset>
  );
}

export function Time({
  value,
  fallback = "—",
}: {
  value?: string | null | undefined;
  fallback?: string;
}) {
  return value ? (
    <time dateTime={value} title={value}>
      {new Date(value).toLocaleString(undefined, {
        dateStyle: "medium",
        timeStyle: "short",
      })}
    </time>
  ) : (
    <>{fallback}</>
  );
}
