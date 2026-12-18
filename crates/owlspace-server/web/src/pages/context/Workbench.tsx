import type { Workspace } from "../../routes";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { SafeMarkdown } from "../../components/SafeMarkdown";
import { Button, ErrorState, Skeleton, Textarea } from "../../components/ui";
import { ConfirmAction } from "../../components/ui/Operations";
import { useLocale } from "../../i18n/provider";
import { ValidationError } from "../../i18n/validation-error";
import {
  inheritedLayers,
  type ContextLayer,
  type ContextTab,
  type ContextTarget,
} from "../../api/agent-context-model";
import { sessionProof } from "../../api/session";
import { ContextError, type ContextProof } from "../../api/agent-context";

export type Lock = ReturnType<typeof useWorkbenchLock>;
export function useWorkbenchLock(
  account: string,
  scope: import("../../api/runtime-authority").AuthorityScope,
) {
  const lock = useRef(false);
  const [pending, setPending] = useState(false);
  const [editing, setEditing] = useState(false);
  const [drafts, setDrafts] = useState<Partial<Record<ContextTab, boolean>>>(
    {},
  );
  const setDirty = useCallback((tab: ContextTab, dirty: boolean) => {
    setDrafts((previous) =>
      !!previous[tab] === dirty ? previous : { ...previous, [tab]: dirty },
    );
  }, []);
  return {
    pending,
    editing,
    setEditing,
    dirty: Object.values(drafts).some(Boolean),
    setDirty,
    locked: () => lock.current || editing,
    async run(job: (_proof: ContextProof) => Promise<void>) {
      if (lock.current) return;
      lock.current = true;
      setPending(true);
      try {
        await job(sessionProof(account, scope));
      } finally {
        lock.current = false;
        setPending(false);
      }
    },
  };
}

export type ModuleProps = {
  target: ContextTarget;
  canWrite: boolean;
  inheritanceWorkspace?: Workspace | undefined;
  lock: Lock;
};

export function useWorkbenchAction(lock: Lock) {
  const [error, setError] = useState<unknown>(null);
  return {
    error,
    clear: () => setError(null),
    run: (job: (_proof: ContextProof) => Promise<void>) =>
      lock.run(async (proof) => {
        setError(null);
        try {
          await job(proof);
        } catch (error) {
          setError(feedback(error));
        }
      }),
  };
}

function feedback(error: unknown) {
  if (!(error instanceof ContextError)) return error;
  if (error.status === 422 && error.code === "instruction_full")
    return new ValidationError("context.instructionQuotaFull");
  if (error.code === "memory_exists")
    return new ValidationError("context.memoryExists");
  if (error.code === "memory_full")
    return new ValidationError("context.memoryTotal");
  if (error.code === "skill_scope_full")
    return new ValidationError("context.skillCount");
  if (error.code === "skill_slug_exists")
    return new ValidationError("context.skillDuplicateSlug");
  if (error.code === "invalid_skill")
    return new ValidationError("context.skillInvalid");
  return error;
}

export const visibleInherited = (layer: ContextLayer, workspaceRead: boolean) =>
  inheritedLayers(layer).filter(
    (value) => value !== "workspace" || workspaceRead,
  );

export function Badge({
  children,
  title,
}: {
  children: ReactNode;
  title?: string;
}) {
  return (
    <span className="context-badge" title={title}>
      {children}
    </span>
  );
}

export function QueryState({
  error,
  retry,
}: {
  error: unknown;
  retry: () => void;
}) {
  const { t } = useLocale();
  return error ? (
    <ErrorState error={error} again={retry} />
  ) : (
    <Skeleton label={t("context.loading")} />
  );
}

export function MarkdownWorkbench({
  body,
  onChange,
  label,
  pending,
  plain = false,
}: {
  body: string;
  onChange?: (_value: string) => void;
  label: string;
  pending: boolean;
  plain?: boolean;
}) {
  const { t } = useLocale();
  const [preview, setPreview] = useState(!onChange);
  return (
    <div className="context-editor">
      {onChange && (
        <div
          className="context-mode"
          role="group"
          aria-label={t("context.editorMode")}
        >
          <Button
            size="sm"
            variant="quiet"
            aria-pressed={!preview}
            disabled={pending}
            onClick={() => setPreview(false)}
          >
            {t("context.edit")}
          </Button>
          <Button
            size="sm"
            variant="quiet"
            aria-pressed={preview}
            disabled={pending}
            onClick={() => setPreview(true)}
          >
            {t("context.preview")}
          </Button>
        </div>
      )}
      {!onChange || preview ? (
        <div className="context-preview">
          {body ? (
            plain ? (
              <pre>{body}</pre>
            ) : (
              <SafeMarkdown body={body} />
            )
          ) : (
            <p className="context-muted">{t("context.nothingToPreview")}</p>
          )}
        </div>
      ) : (
        <Textarea
          className="context-source"
          aria-label={label}
          value={body}
          disabled={pending}
          onChange={({ currentTarget }) => onChange(currentTarget.value)}
          spellCheck={false}
        />
      )}
    </div>
  );
}

export function Conflict({
  kind,
  message,
  pending,
  reload,
  overwrite,
}: {
  kind: "save" | "delete";
  message?: string;
  pending: boolean;
  reload: () => void;
  overwrite?: () => void;
}) {
  const { t } = useLocale();
  return (
    <div className="context-conflict">
      <p role="alert">{message ?? t("context.conflict")}</p>
      <div className="context-actions">
        <Button size="sm" disabled={pending} onClick={reload}>
          {t("context.reloadLatest")}
        </Button>
        {kind === "save" && overwrite && (
          <Button size="sm" disabled={pending} onClick={overwrite}>
            {t("context.overwrite")}
          </Button>
        )}
      </div>
    </div>
  );
}

export function useSelectionGuard(dirty: boolean, pending: boolean) {
  const [confirm, setConfirm] = useState<{ next: () => void } | null>(null);
  const { t } = useLocale();
  return {
    select(next: () => void) {
      if (pending) return;
      if (dirty) setConfirm({ next });
      else next();
    },
    dialog: confirm && (
      <ConfirmAction
        title={t("context.discard")}
        detail={t("context.discardDetail")}
        label={t("context.discard")}
        close={() => setConfirm(null)}
        perform={async () => confirm.next()}
      />
    ),
  };
}

export function contextLayerTarget(
  target: ContextTarget,
  layer: ContextLayer,
  workspace: Workspace | undefined,
): ContextTarget | null {
  if (target.layer === layer) return target;
  const { org, account } = target;
  return layer === "workspace"
    ? workspace
      ? { org, account, layer, workspace: workspace.workspace_id }
      : null
    : { org, account, layer };
}

export function inheritedTargets({
  target,
  inheritanceWorkspace,
}: ModuleProps) {
  return visibleInherited(target.layer, !!inheritanceWorkspace).flatMap(
    (layer) => {
      const scope = contextLayerTarget(target, layer, inheritanceWorkspace);
      return scope ? [scope] : [];
    },
  );
}
