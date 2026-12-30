import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useRef, useState } from "react";
import {
  schedulingInstructionsOptions,
  updateSchedulingInstructions,
  type AgentPath,
  type BindingPath,
} from "../../api/fleet";
import { readable, accessLost } from "../../api/workspace";
import {
  useNavigationDraft,
  useNavigationLock,
} from "../../components/ui/navigation-lock";
import {
  Button,
  Dialog,
  ErrorState,
  Skeleton,
  Textarea,
} from "../../components/ui";
import { useLocale } from "../../i18n/provider";
export function SchedulingInstructions({
  path,
  edit,
  floatingSaveBar = false,
  rows = 5,
  onSaved,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  floatingSaveBar?: boolean;
  rows?: number;
  onSaved?: (() => void) | undefined;
}) {
  return (
    <InstructionsEditor
      key={JSON.stringify([
        path.org,
        path.workspace,
        path.machine,
        "agent" in path ? path.agent : null,
      ])}
      path={path}
      edit={edit}
      floatingSaveBar={floatingSaveBar}
      rows={rows}
      onSaved={onSaved}
    />
  );
}

function useInstructionsController({
  path,
  edit,
  editSessionId,
  saveInstructions = updateSchedulingInstructions,
  onSaved,
  onSavedSession,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  editSessionId?: number | undefined;
  saveInstructions?: (
    _path: BindingPath | AgentPath,
    _instructions: string,
  ) => Promise<void>;
  onSaved?: (() => void) | undefined;
  onSavedSession?: ((_sessionId: number) => void) | undefined;
}) {
  const instruction = useQuery(schedulingInstructionsOptions(path));
  const data = readable(instruction);
  const [draftState, setDraftState] = useState<{
    sessionId: number | undefined;
    value: string | undefined;
  }>({ sessionId: editSessionId, value: undefined });
  const draft =
    draftState.sessionId === editSessionId ? draftState.value : undefined;
  const setDraft = (value: string | undefined) =>
    setDraftState({ sessionId: editSessionId, value });

  const mountedRef = useRef(true);
  const sessionRef = useRef(editSessionId);
  sessionRef.current = editSessionId;
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const [saveState, setSaveState] = useState<{
    sessionId: number | undefined;
    pending: boolean;
    error: unknown;
  }>({ sessionId: editSessionId, pending: false, error: null });
  const pending = saveState.pending && saveState.sessionId === editSessionId;
  const error = saveState.sessionId === editSessionId ? saveState.error : null;

  const denied = accessLost(instruction.error);
  useEffect(() => {
    if (denied || !edit)
      setDraftState({ sessionId: editSessionId, value: undefined });
  }, [denied, edit, editSessionId]);

  const dirty =
    edit &&
    data !== undefined &&
    draft !== undefined &&
    draft !== data.instructions;
  useNavigationDraft(dirty, "machine");
  useNavigationLock(pending);

  function submit(instructions: string) {
    if (!dirty || pending) return;
    const submittedSessionId = editSessionId;
    setSaveState({
      sessionId: submittedSessionId,
      pending: true,
      error: null,
    });
    const isCurrent = () =>
      mountedRef.current && sessionRef.current === submittedSessionId;
    void (async () => {
      try {
        await saveInstructions(path, instructions);
        await instruction.refetch().catch(() => undefined);
        if (!isCurrent()) return;
        setDraftState({ sessionId: submittedSessionId, value: undefined });
        setSaveState({
          sessionId: submittedSessionId,
          pending: false,
          error: null,
        });
        if (submittedSessionId !== undefined)
          onSavedSession?.(submittedSessionId);
        onSaved?.();
      } catch (err) {
        if (!isCurrent()) return;
        setSaveState({
          sessionId: submittedSessionId,
          pending: false,
          error: err,
        });
      }
    })();
  }

  return {
    instruction,
    data,
    draft,
    setDraft,
    dirty,
    pending,
    error,
    submit,
  };
}

function InstructionsSectionBody({
  path,
  edit,
  floatingSaveBar = false,
  rows = 5,
  controller,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  floatingSaveBar?: boolean;
  rows?: number;
  controller: ReturnType<typeof useInstructionsController>;
}) {
  const { t } = useLocale();
  const heading = useId();
  const { instruction, data, draft, setDraft, dirty, pending, error, submit } =
    controller;
  return (
    <section className="scheduling-instructions">
      <h2 id={heading}>
        {t(
          "agent" in path
            ? "settings.agentInstructions"
            : "fleet.machineInstructions",
        )}
      </h2>
      <p id={`${heading}-hint`} className="muted">
        {t(
          "agent" in path
            ? "fleet.agentInstructionScope"
            : "fleet.machineInstructionScope",
        )}
      </p>
      {instruction.isPending && (
        <Skeleton label={t("agents.loadingInstructions")} />
      )}
      <ErrorState
        error={instruction.error}
        again={() => void instruction.refetch()}
      />
      {data &&
        (edit ? (
          <form
            className="stack instructions-form"
            onSubmit={(event) => {
              event.preventDefault();
              if (!dirty || pending) return;
              submit(draft ?? data.instructions);
            }}
          >
            <Textarea
              aria-labelledby={heading}
              aria-describedby={`${heading}-hint`}
              name="instructions"
              rows={rows}
              placeholder={t(
                "agent" in path ? "fleet.agentExample" : "fleet.machineExample",
              )}
              maxLength={16000}
              disabled={pending}
              value={draft ?? data.instructions}
              onChange={(event) => setDraft(event.currentTarget.value)}
            />
            <ErrorState error={error} />
            {floatingSaveBar ? (
              (dirty || pending) && (
                <div className="drawer-save-bar" role="region">
                  <span className="muted">{t("agents.unsavedChanges")}</span>
                  <div className="row">
                    <Button
                      variant="quiet"
                      size="sm"
                      disabled={pending}
                      onClick={() => setDraft(undefined)}
                    >
                      {t("agents.discardChanges")}
                    </Button>
                    <Button
                      type="submit"
                      variant="primary"
                      size="sm"
                      disabled={!dirty || pending}
                    >
                      {pending
                        ? t("auth.saving")
                        : t("agents.saveInstructions")}
                    </Button>
                  </div>
                </div>
              )
            ) : (
              <Button
                type="submit"
                variant={dirty ? "primary" : "secondary"}
                disabled={!dirty || pending}
              >
                {pending ? t("auth.saving") : t("agents.saveInstructions")}
              </Button>
            )}
          </form>
        ) : (
          <p className="instructions-read">
            {data.instructions || t("agents.noInstructionsConfigured")}
          </p>
        ))}
    </section>
  );
}

function InstructionsEditor({
  path,
  edit,
  floatingSaveBar = false,
  rows = 5,
  onSaved,
}: {
  path: BindingPath | AgentPath;
  edit: boolean;
  floatingSaveBar?: boolean;
  rows?: number;
  onSaved?: (() => void) | undefined;
}) {
  const controller = useInstructionsController({ path, edit, onSaved });
  return (
    <InstructionsSectionBody
      path={path}
      edit={edit}
      floatingSaveBar={floatingSaveBar}
      rows={rows}
      controller={controller}
    />
  );
}

export function MachineInstructionsDialog({
  editSessionId,
  path,
  title,
  rows = 6,
  closeSession,
  saveInstructions = updateSchedulingInstructions,
}: {
  editSessionId: number;
  path: BindingPath;
  title?: string | undefined;
  rows?: number;
  closeSession: (_sessionId: number) => void;
  saveInstructions?: (
    _path: BindingPath | AgentPath,
    _instructions: string,
  ) => Promise<void>;
}) {
  const { t } = useLocale();
  const [confirmSessionId, setConfirmSessionId] = useState<number | null>(null);
  const controller = useInstructionsController({
    path,
    edit: true,
    editSessionId,
    saveInstructions,
    onSavedSession: (savedSessionId) => {
      setConfirmSessionId(null);
      closeSession(savedSessionId);
    },
  });
  const confirmingDiscard =
    !controller.pending &&
    controller.dirty &&
    confirmSessionId === editSessionId;
  const requestClose = () => {
    if (controller.pending) return;
    if (controller.dirty) {
      setConfirmSessionId(editSessionId);
      return;
    }
    setConfirmSessionId(null);
    closeSession(editSessionId);
  };
  return (
    <>
      <Dialog
        open
        title={title ?? t("fleet.machineInstructions")}
        close={requestClose}
        dismissible={!controller.pending}
        dismissOnBackdrop={false}
      >
        <InstructionsSectionBody
          path={path}
          edit
          rows={rows}
          controller={controller}
        />
      </Dialog>
      {confirmingDiscard && (
        <Dialog
          open
          title={t("context.discard")}
          close={() => setConfirmSessionId(null)}
        >
          <p>{t("context.leaveDetail")}</p>
          <div className="row operation-actions">
            <Button onClick={() => setConfirmSessionId(null)}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                setConfirmSessionId(null);
                closeSession(editSessionId);
              }}
            >
              {t("context.discard")}
            </Button>
          </div>
        </Dialog>
      )}
    </>
  );
}

export function InheritedMachineInstructionsSummary({
  path,
  machineName,
  workspaceName,
  editable,
}: {
  path: BindingPath;
  machineName: string;
  workspaceName: string;
  editable: boolean;
}) {
  const { t } = useLocale();
  const nextEditSessionId = useRef(0);
  const [editSessionId, setEditSessionId] = useState<number | null>(null);
  const query = useQuery(schedulingInstructionsOptions(path));
  const data = readable(query);
  return (
    <section className="inherited-instructions-card">
      <div className="inherited-instructions-head">
        <div className="inherited-instructions-title">
          <h3>{t("agents.inheritedMachineInstructions")}</h3>
          <small className="muted">
            {t("agents.inheritedMachineInstructionsScope", {
              machine: machineName,
              workspace: workspaceName,
            })}
          </small>
        </div>
        {editable && (
          <Button
            variant="quiet"
            size="sm"
            onClick={() => setEditSessionId(++nextEditSessionId.current)}
          >
            {t("agents.editMachineInstructions")}
          </Button>
        )}
      </div>
      {query.isPending && <Skeleton label={t("agents.loadingInstructions")} />}
      <ErrorState error={query.error} again={() => void query.refetch()} />
      {data && (
        <p
          className={
            data.instructions
              ? "instructions-read inherited-instructions-body"
              : "muted inherited-instructions-empty"
          }
        >
          {data.instructions || t("agents.noMachineInstructions")}
        </p>
      )}
      {editable && editSessionId !== null && (
        <MachineInstructionsDialog
          key={editSessionId}
          editSessionId={editSessionId}
          path={path}
          rows={6}
          closeSession={(sessionId) =>
            setEditSessionId((current) =>
              current === sessionId ? null : current,
            )
          }
        />
      )}
    </section>
  );
}
