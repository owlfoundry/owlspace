import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { attachmentApi } from "../../api/attachments";
import {
  fileRevision,
  personalFileUsageOptions,
  promoteSpaceFile,
} from "../../api/files";
import { ApiError, api, required, sessionProof } from "../../api/session";
import {
  buildPromoteBody,
  spaceDriveAuthorityScope,
  spaceDriveTarget,
  writablePromoteTargets,
  type PromoteOrg,
  type SpaceDriveTarget,
  type SpaceFileScope,
} from "../../api/space-files-model";
import { readable, type Scope } from "../../api/workspace";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  Input,
  Option,
  SegmentedControl,
  Select,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { type Attachment, refreshSpaceDrive } from "./model";

export type PromoteSource =
  | {
      kind: "attachment";
      scope: Scope;
      file: Attachment;
      privateSource: boolean;
    }
  | {
      kind: "space";
      drive: SpaceDriveTarget;
      path: string;
      pathId: string;
      versionId: string;
    };

function initialTargetScope(
  source: PromoteSource,
  scopes: readonly SpaceFileScope[],
): SpaceFileScope | undefined {
  if (!scopes.length) return undefined;
  if (source.kind === "attachment") {
    return scopes.includes("workspace") ? "workspace" : scopes[0];
  }
  if (source.drive.scope === "personal") {
    return scopes.includes("workspace")
      ? "workspace"
      : scopes.includes("organization")
        ? "organization"
        : scopes[0];
  }
  if (source.drive.scope === "workspace") {
    return scopes.includes("organization")
      ? "organization"
      : scopes.includes("workspace")
        ? "workspace"
        : scopes[0];
  }
  return scopes.includes("workspace") ? "workspace" : scopes[0];
}

export function Promotion({
  org,
  currentWorkspaceId,
  account,
  source,
  close,
  visible = true,
}: {
  org: PromoteOrg;
  currentWorkspaceId: string;
  account: string;
  source: PromoteSource;
  close: () => void;
  visible?: boolean;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [lockedSource] = useState(source);
  const targets = writablePromoteTargets(org, currentWorkspaceId);
  const [targetScope, setTargetScope] = useState<SpaceFileScope>(
    () => initialTargetScope(lockedSource, targets.scopes) ?? "workspace",
  );
  const [targetWorkspaceId, setTargetWorkspaceId] = useState<string>(
    () => targets.defaultWorkspaceId ?? "",
  );
  const [path, setPath] = useState(
    lockedSource.kind === "space" ? lockedSource.path : "",
  );
  const [review, setReview] = useState<{
    path: string;
    targetScope: SpaceFileScope;
    targetWorkspaceId: string | undefined;
    targetDrive: SpaceDriveTarget;
    expected_revision: number;
    operation_id: string;
    proof: ReturnType<typeof sessionProof>;
  }>();

  const effectiveScope = targets.scopes.includes(targetScope)
    ? targetScope
    : (targets.scopes[0] ?? "workspace");
  const activeScope = review?.targetScope ?? effectiveScope;

  const personalUsageQuery = useQuery({
    ...personalFileUsageOptions(org.organization_id),
    enabled:
      visible &&
      targets.scopes.length > 0 &&
      org.role !== "viewer" &&
      activeScope === "personal",
  });
  const personalUsage = readable(personalUsageQuery);
  const personalUsageError =
    activeScope === "personal" ? personalUsageQuery.error : undefined;
  const personalPolicyDisabled =
    activeScope === "personal" && personalUsage?.limit === 0;
  const personalBlocked =
    activeScope === "personal" && (!personalUsage || personalUsage.limit === 0);

  if (!visible || !targets.scopes.length) return null;

  const effectiveWorkspace =
    targets.workspaces.find(
      (entry) => entry.workspace_id === targetWorkspaceId,
    ) ?? targets.workspaces[0];

  const scopeLabels: Record<SpaceFileScope, string> = {
    workspace: t("files.scopeWorkspace"),
    organization: t("files.scopeOrganization"),
    personal: t("files.scopePersonal"),
  };

  const privateSource =
    lockedSource.kind === "attachment"
      ? lockedSource.privateSource
      : lockedSource.drive.scope === "personal";

  const activeWorkspaceName =
    (review?.targetWorkspaceId
      ? targets.workspaces.find(
          (entry) => entry.workspace_id === review.targetWorkspaceId,
        )?.name
      : undefined) ??
    effectiveWorkspace?.name ??
    "";

  const visibilityText =
    activeScope === "organization"
      ? t("files.promoteOrganizationVisibility", { org: org.name })
      : activeScope === "personal"
        ? t("files.promotePersonalVisibility")
        : t("files.promoteVisibility", { workspace: activeWorkspaceName });

  const showPrivateWarning = privateSource && activeScope !== "personal";
  const privateWarningText =
    lockedSource.kind === "space"
      ? t("files.personalPromotion")
      : t("files.privatePromotion");

  const dialogTitle =
    lockedSource.kind === "space"
      ? t("files.promoteSpaceFile")
      : t("files.promote");

  return (
    <Dialog
      open
      close={close}
      title={dialogTitle}
      dismissible={!action.pending}
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (personalBlocked) return;
          void action.run(async () => {
            if (!review) {
              const destination = path.trim();
              if (!destination) return;
              const workspaceId =
                effectiveScope === "workspace"
                  ? effectiveWorkspace?.workspace_id
                  : undefined;
              if (effectiveScope === "workspace" && !workspaceId) return;
              const targetDrive = spaceDriveTarget(
                org.organization_id,
                workspaceId ?? currentWorkspaceId,
                effectiveScope,
              );
              const sourceAuthority =
                lockedSource.kind === "attachment"
                  ? lockedSource.scope
                  : spaceDriveAuthorityScope(lockedSource.drive);
              const proof = sessionProof(
                account,
                sourceAuthority,
                spaceDriveAuthorityScope(targetDrive),
              );
              const expected_revision = await fileRevision(
                targetDrive,
                destination,
              );
              proof();
              setReview({
                path: destination,
                targetScope: effectiveScope,
                targetWorkspaceId: workspaceId,
                targetDrive,
                expected_revision,
                operation_id: crypto.randomUUID(),
                proof,
              });
            } else {
              const { proof, targetDrive } = review;
              proof();
              const body = buildPromoteBody({
                path: review.path,
                expected_revision: review.expected_revision,
                operation_id: review.operation_id,
                target_scope: review.targetScope,
                target_workspace_id: review.targetWorkspaceId,
              });
              try {
                if (lockedSource.kind === "attachment") {
                  required(
                    await api.POST(`${attachmentApi}/promote`, {
                      params: {
                        path: {
                          ...lockedSource.scope,
                          id: lockedSource.file.id,
                        },
                      },
                      body,
                    }),
                  );
                } else {
                  await promoteSpaceFile(
                    lockedSource.drive,
                    lockedSource.pathId,
                    lockedSource.versionId,
                    body,
                  );
                }
                close();
                await refreshSpaceDrive(targetDrive);
              } catch (error) {
                if (
                  error instanceof ApiError &&
                  (error.status === 404 ||
                    (error.status === 409 &&
                      error.code === "revision_conflict"))
                ) {
                  setReview(undefined);
                }
                throw error;
              }
            }
          });
        }}
      >
        {lockedSource.kind === "space" && (
          <p className="meta">
            {t("promoteDialog.sourcePath")}{" "}
            <code dir="ltr">{lockedSource.path}</code>
          </p>
        )}
        {!review ? (
          <>
            {targets.scopes.length > 1 ? (
              <Field label={t("promoteDialog.destinationDrive")}>
                <SegmentedControl
                  value={effectiveScope}
                  options={targets.scopes.map((value) => ({
                    value,
                    label: scopeLabels[value],
                  }))}
                  disabled={action.pending}
                  onChange={setTargetScope}
                />
              </Field>
            ) : (
              <p>
                {t("promoteDialog.destinationDriveLabel")}{" "}
                <strong>{scopeLabels[effectiveScope]}</strong>
              </p>
            )}
            {effectiveScope === "workspace" &&
              (targets.workspaces.length > 1 ? (
                <Field label={t("promoteDialog.destinationWorkspaceLabel")}>
                  <Select
                    value={effectiveWorkspace?.workspace_id ?? ""}
                    disabled={action.pending}
                    onValueChange={setTargetWorkspaceId}
                  >
                    {targets.workspaces.map((entry) => (
                      <Option
                        key={entry.workspace_id}
                        value={entry.workspace_id}
                      >
                        {entry.name}
                      </Option>
                    ))}
                  </Select>
                </Field>
              ) : (
                effectiveWorkspace && (
                  <p>
                    {t("promoteDialog.destinationWorkspace")}{" "}
                    <strong>{effectiveWorkspace.name}</strong>
                  </p>
                )
              ))}
            <Field label={t("promoteDialog.destinationPath")}>
              <Input
                required
                value={path}
                disabled={action.pending || personalPolicyDisabled}
                onChange={(event) => setPath(event.target.value)}
              />
            </Field>
          </>
        ) : (
          <div className="stack">
            <p>
              {t("promoteDialog.destinationDriveLabel")}{" "}
              <strong>
                {review.targetScope === "workspace"
                  ? `${scopeLabels.workspace} · ${activeWorkspaceName}`
                  : review.targetScope === "organization"
                    ? `${scopeLabels.organization} · ${org.name}`
                    : scopeLabels.personal}
              </strong>
            </p>
            <p>
              {t("promoteDialog.destinationPath2")}{" "}
              <code dir="ltr">{review.path}</code>
              {review.expected_revision > 0 &&
                t("promoteDialog.publishesANewVersion")}
            </p>
          </div>
        )}
        {personalPolicyDisabled ? (
          <aside className="notice" role="status">
            {t("spaceFilesTab.personalEmptyDisabled")}
          </aside>
        ) : (
          <aside className="notice">
            {visibilityText}
            {showPrivateWarning && ` ${privateWarningText}`}
          </aside>
        )}
        <ErrorState error={action.error} />
        {personalUsageError != null && (
          <ErrorState
            error={personalUsageError}
            again={() =>
              void personalUsageQuery.refetch({ cancelRefetch: false })
            }
          />
        )}
        <div className="row">
          {review && (
            <Button
              disabled={action.pending}
              onClick={() => setReview(undefined)}
            >
              {t("promoteDialog.editDestination")}
            </Button>
          )}
          <Button
            type="submit"
            variant="primary"
            disabled={action.pending || personalBlocked}
          >
            {review
              ? lockedSource.kind === "space"
                ? t("promoteDialog.confirmCopy")
                : t("promoteDialog.confirmPromotion")
              : t("promoteDialog.reviewDestination")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
