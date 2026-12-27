import { Tooltip } from "./Tooltip";
import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from "react";
import { ensureOk, required, type Schema } from "../../api/session";
import {
  Button,
  CodeBlock,
  Dialog,
  ErrorState,
  FormActions,
  Select,
  Checkbox,
  Option,
} from "./index";
import { useAction } from "./action";
import { useNavigationDraft } from "./navigation-lock";

export function authorized<T>({
  response,
}: {
  response: Response;
  data?: T;
  error?: unknown;
}) {
  ensureOk(response);
}

export function authorizedData<T>(result: {
  response: Response;
  data?: T;
  error?: unknown;
}): T {
  return required(result);
}

export function OperationForm({
  label,
  onSubmit,
  onPendingChange,
  onErrorChange,
  children,
  disabled = false,
  alternative,
  actionNote,
  formId,
  hideActions = false,
  hideError = false,
  resetKey,
}: {
  label: string;
  onSubmit: (_data: FormData) => Promise<void>;
  onPendingChange?: (_pending: boolean) => void;
  onErrorChange?: ((_error: unknown) => void) | undefined;
  children?: ReactNode | ((_pending: boolean) => ReactNode);
  disabled?: boolean;
  actionNote?: ReactNode;
  alternative?: (_pending: boolean) => ReactNode;
  formId?: string | undefined;
  hideActions?: boolean;
  hideError?: boolean;
  resetKey?: string | number | undefined;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [lastResetKey, setLastResetKey] = useState(resetKey);
  if (lastResetKey !== resetKey) {
    setLastResetKey(resetKey);
    action.clear();
  }
  useEffect(() => {
    onErrorChange?.(action.error);
  }, [action.error, onErrorChange]);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (disabled || action.pending) return;
    const data = new FormData(event.currentTarget);
    void action.run(async () => {
      onPendingChange?.(true);
      try {
        await onSubmit(data);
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
      {action.pending ? t("auth.saving") : label}
    </Button>
  );
  return (
    <form id={formId} className="stack" onSubmit={submit}>
      {typeof children === "function" ? children(action.pending) : children}
      {!hideError && <ErrorState error={action.error} />}
      {!hideActions && (
        <div className="form-actions verified-actions">
          {actionNote}
          {alternative?.(action.pending)}
          {submitButton}
        </div>
      )}
    </form>
  );
}

export type Reveal = { label: string } & (
  { value: string } | { command: string }
);
export function SecretReveal({
  reveal,
  close,
  guard = true,
  children,
}: {
  reveal: Reveal;
  close: () => void;
  guard?: boolean;
  children?: ReactNode;
}) {
  const { t } = useLocale();
  const [warn, setWarn] = useState(false);
  useNavigationDraft(guard, undefined, "runtime.tokenCloseWarning");
  const requestClose = () => {
    if (guard) setWarn(true);
    else close();
  };
  const alert = warn ? (
    <p className="callout" role="alert">
      {t("runtime.tokenCloseWarning")}
    </p>
  ) : undefined;
  const footer = warn ? (
    <>
      <Button onClick={() => setWarn(false)}>{t("common.cancel")}</Button>
      <Button variant="danger" onClick={close}>
        {t("common.close")}
      </Button>
    </>
  ) : (
    <Button variant="primary" onClick={close}>
      {t("common.done")}
    </Button>
  );
  return (
    <Dialog
      title={reveal.label}
      open
      close={requestClose}
      alert={alert}
      footer={footer}
    >
      <SecretContent reveal={reveal}>{children}</SecretContent>
    </Dialog>
  );
}

export function SecretContent({
  reveal,
  close,
  children,
}: {
  reveal: Reveal;
  close?: () => void;
  children?: ReactNode;
}) {
  const { t } = useLocale();
  return (
    <div className="stack">
      <p className="callout">{t("secrets.copyNow")}</p>
      {"command" in reveal ? (
        <div className="stack" aria-label={t("secrets.command")}>
          <CodeBlock
            code={reveal.command}
            language={t("secrets.command")}
            wrap
          />
        </div>
      ) : (
        <div className="stack" aria-label={t("secrets.oneTime")}>
          <CodeBlock code={reveal.value} language={t("secrets.oneTime")} wrap />
        </div>
      )}
      {children}
      {close && (
        <FormActions>
          <Button onClick={close}>{t("common.done")}</Button>
        </FormActions>
      )}
    </div>
  );
}

export function ConfirmAction({
  title,
  detail,
  label,
  close,
  perform,
  variant = "danger",
}: {
  title: string;
  detail: ReactNode;
  label: string;
  close: () => void;
  perform: () => Promise<void>;
  variant?: "danger" | "primary";
}) {
  const { t } = useLocale();
  const action = useAction();
  return (
    <Dialog open title={title} close={close} dismissible={!action.pending}>
      <p>{detail}</p>
      <ErrorState error={action.error} />
      <div className="row operation-actions">
        <Button disabled={action.pending} onClick={close}>
          {t("common.cancel")}
        </Button>
        <Button
          variant={variant}
          disabled={action.pending}
          onClick={() =>
            void action.run(async () => {
              await perform();
              close();
            })
          }
        >
          {action.pending ? t("auth.saving") : label}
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
  const { t } = useLocale();
  return (
    <fieldset className="scope-choices">
      <legend>{t("oauth.workspaceAccess")}</legend>
      {choices.length ? (
        choices.map(({ id, name, canWrite }) => (
          <div className="scope-choice" key={id}>
            <label className="row">
              <Checkbox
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
                aria-label={t("oauth.accessNamed", { name })}
                value={selected[id]}
                onValueChange={(nextValue) =>
                  update({
                    ...selected,
                    [id]: nextValue === "write" ? "write" : "read",
                  })
                }
              >
                <Option value="read">{t("oauth.read")}</Option>
                <Option value="write">{t("oauth.write")}</Option>
              </Select>
            ) : (
              <span className="muted">
                {canWrite ? t("operations.readOrWrite") : t("common.readOnly")}
              </span>
            )}
          </div>
        ))
      ) : (
        <p className="muted">{t("oauth.noWorkspaces")}</p>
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
  const { locale } = useLocale();
  return value ? (
    <Tooltip text={value} describe>
      <time dateTime={value} tabIndex={0}>
        {formatDate(locale, value, {
          dateStyle: "medium",
          timeStyle: "short",
        })}
      </time>
    </Tooltip>
  ) : (
    <>{fallback}</>
  );
}
