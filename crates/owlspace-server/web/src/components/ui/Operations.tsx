import { formatDate } from "../../i18n/locale";
import { useLocale } from "../../i18n/provider";
import { useLayoutEffect, useRef, type FormEvent, type ReactNode } from "react";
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
  children,
  disabled = false,
  alternative,
  actionNote,
}: {
  label: string;
  onSubmit: (_data: FormData) => Promise<void>;
  onPendingChange?: (_pending: boolean) => void;
  children?: ReactNode | ((_pending: boolean) => ReactNode);
  disabled?: boolean;
  actionNote?: ReactNode;
  alternative?: (_pending: boolean) => ReactNode;
}) {
  const { t } = useLocale();
  const action = useAction();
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
    <form className="stack" onSubmit={submit}>
      {typeof children === "function" ? children(action.pending) : children}
      <ErrorState error={action.error} />
      <div className="form-actions verified-actions">
        {actionNote}
        {alternative?.(action.pending)}
        {submitButton}
      </div>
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
      <SecretContent reveal={reveal} close={close} />
    </Dialog>
  );
}

export function SecretContent({
  reveal,
  close,
}: {
  reveal: Reveal;
  close: () => void;
}) {
  const { t } = useLocale();
  return (
    <>
      <p className="callout">{t("secrets.copyNow")}</p>
      <div className="stack" aria-label={t("secrets.oneTime")}>
        <CodeBlock code={reveal.value} />
      </div>
      {reveal.setupId && (
        <p className="muted">
          {t("secrets.setupId")} <code dir="ltr">{reveal.setupId}</code>
        </p>
      )}
      {reveal.command && (
        <div className="stack" aria-label={t("secrets.command")}>
          <CodeBlock code={reveal.command} prompt />
          {reveal.detail && <p className="muted">{reveal.detail}</p>}
        </div>
      )}
      <FormActions>
        <Button onClick={close}>{t("common.done")}</Button>
      </FormActions>
    </>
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
  const { t } = useLocale();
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
          {t("common.cancel")}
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
    <time dateTime={value} title={value}>
      {formatDate(locale, value, {
        dateStyle: "medium",
        timeStyle: "short",
      })}
    </time>
  ) : (
    <>{fallback}</>
  );
}
