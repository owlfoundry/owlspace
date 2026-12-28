import { useQuery } from "@tanstack/react-query";
import { useMemo, useRef, useState } from "react";
import { droppedFiles, pickedFiles, type PickedFile } from "../api/file-paths";
import { useSearchParams } from "react-router";
import { personalFileUsageOptions } from "../api/files";
import { hostedPagesPath } from "../api/pages";
import { useCapabilities } from "../api/session";
import {
  resolveSpaceScope,
  spaceDriveCapabilities,
  spaceDriveTarget,
  visibleSpaceScopes,
  type SpaceDriveAccess,
  type SpaceDriveTarget,
  type SpaceFileScope,
} from "../api/space-files-model";
import { readable } from "../api/workspace";
import { ListPage } from "../components/layout/PageLayout";
import { EmptyState, ErrorState, FilePickButton } from "../components/ui";
import { useLocale } from "../i18n/provider";
import { workspacePath, type Org, type Workspace } from "../routes";
import { WorkBar } from "../shell/WorkBar";
import { type WorkspaceProps } from "./Workspace";
import { ChatFilesTab } from "./files/ChatFilesTab";
import { SpaceFilesTab } from "./files/SpaceFilesTab";
import { UploadQueue } from "./files/UploadQueue";
import { StagingCleanup } from "./files/StagingCleanup";

export function Files({
  org,
  workspace,
  tenancy,
  account,
}: WorkspaceProps & { account: string }) {
  const { t } = useLocale();
  const scope = { org: org.organization_id, workspace: workspace.workspace_id };
  const capabilities = useCapabilities(true).data;
  const enabled = capabilities?.space_files_enabled === true;
  const [params, setParams] = useSearchParams();
  const chat = params.get("show") === "chat";
  const driveScope = resolveSpaceScope(params.get("scope"), org);
  const drives = spaceDriveCapabilities(org, workspace);
  const access = drives[driveScope];
  const orgId = org.organization_id;
  const workspaceId = workspace.workspace_id;
  const drive = useMemo(
    () => spaceDriveTarget(orgId, workspaceId, driveScope),
    [orgId, workspaceId, driveScope],
  );
  const driveKey = `${drive.org}:${drive.scope}:${drive.scope === "workspace" ? drive.workspace : ""}`;

  const scopeLabels: Record<SpaceFileScope, string> = {
    workspace: t("files.scopeWorkspace"),
    organization: t("files.scopeOrganization"),
    personal: t("files.scopePersonal"),
  };
  const driveName =
    driveScope === "workspace"
      ? workspace.name
      : driveScope === "organization"
        ? org.name
        : t("files.scopePersonal");
  const scopes = visibleSpaceScopes(org);

  return (
    <ListPage className="files-page">
      {(chat || !enabled) && <WorkBar />}
      <div
        className="surface-tabs"
        role="tablist"
        aria-label={t("files.driveScope")}
      >
        {scopes.map((value) => (
          <button
            key={value}
            type="button"
            role="tab"
            aria-selected={!chat && driveScope === value}
            className="surface-tab"
            onClick={() =>
              setParams(value === "workspace" ? {} : { scope: value })
            }
          >
            {scopeLabels[value]}
          </button>
        ))}
        <button
          type="button"
          role="tab"
          aria-selected={chat}
          className="surface-tab surface-tab--trailing"
          onClick={() => setParams({ show: "chat" })}
        >
          {t("files.chat")}
        </button>
      </div>
      {chat ? (
        <ChatFilesTab
          scope={scope}
          org={org}
          root={workspacePath(tenancy, org, workspace)}
          workspace={workspace.name}
          account={account}
          transfers={enabled}
        />
      ) : enabled ? (
        <SpaceDriveSurface
          key={driveKey}
          drive={drive}
          driveName={driveName}
          pagesPath={
            capabilities && hostedPagesPath(capabilities.api_capabilities)
          }
          access={access}
          org={org}
          workspace={workspace}
          account={account}
        />
      ) : (
        <EmptyState icon="folder" title={t("files.notConfigured")} />
      )}
    </ListPage>
  );
}

function SpaceDriveSurface({
  drive,
  driveName,
  pagesPath,
  access,
  org,
  workspace,
  account,
}: {
  drive: SpaceDriveTarget;
  driveName: string;
  pagesPath: string | undefined;
  access: SpaceDriveAccess;
  org: Org;
  workspace: Workspace;
  account: string;
}) {
  const { t } = useLocale();
  const [upload, setUpload] = useState<PickedFile[]>();
  const [dropError, setDropError] = useState<unknown>();
  const [dragging, setDragging] = useState(false);
  const dragDepth = useRef(0);
  const personalUsageQuery = useQuery({
    ...personalFileUsageOptions(org.organization_id),
    enabled: drive.scope === "personal" && access.visible,
  });
  const personalUsage = readable(personalUsageQuery);
  const personalUploadsBlocked =
    drive.scope === "personal" && (!personalUsage || personalUsage.limit === 0);
  const canOpenUpload = access.canWrite && !personalUploadsBlocked;
  const choose = (files: FileList) => setUpload(pickedFiles(files));

  const surface = (
    <>
      <WorkBar />
      <div
        className="space-file-drop-area"
        data-dragging={dragging || undefined}
        onDragEnter={(event) => {
          if (!canOpenUpload || !event.dataTransfer.types.includes("Files"))
            return;
          event.preventDefault();
          dragDepth.current++;
          setDragging(true);
        }}
        onDragOver={(event) => {
          if (canOpenUpload && event.dataTransfer.types.includes("Files"))
            event.preventDefault();
        }}
        onDragLeave={() => {
          dragDepth.current = Math.max(0, dragDepth.current - 1);
          if (!dragDepth.current) setDragging(false);
        }}
        onDrop={(event) => {
          if (
            !canOpenUpload ||
            event.defaultPrevented ||
            !event.dataTransfer.types.includes("Files")
          )
            return;
          event.preventDefault();
          dragDepth.current = 0;
          setDragging(false);
          setDropError(undefined);
          void droppedFiles(event.dataTransfer)
            .then((files) => {
              if (files.length) setUpload(files);
            })
            .catch(setDropError);
        }}
      >
        <ErrorState error={dropError} />
        <SpaceFilesTab
          drive={drive}
          driveName={driveName}
          org={org}
          workspace={workspace}
          account={account}
          pagesPath={pagesPath}
          writable={canOpenUpload}
          uploadTools={
            access.canWrite && (
              <div className="row collab-wrap files-transfer-actions">
                <FilePickButton
                  variant="primary"
                  disabled={!canOpenUpload}
                  multiple
                  onFiles={choose}
                >
                  {t("fileQueue.chooseFiles")}
                </FilePickButton>
                <FilePickButton
                  disabled={!canOpenUpload}
                  directory
                  onFiles={choose}
                >
                  {t("fileQueue.chooseFolder")}
                </FilePickButton>
              </div>
            )
          }
          canDelete={access.canDelete}
          personalUsage={drive.scope === "personal" ? personalUsage : undefined}
          personalUsageError={
            drive.scope === "personal" ? personalUsageQuery.error : undefined
          }
          retryPersonalUsage={
            drive.scope === "personal"
              ? () => void personalUsageQuery.refetch({ cancelRefetch: false })
              : undefined
          }
        />
      </div>
      {canOpenUpload && upload && (
        <UploadQueue
          drive={drive}
          account={account}
          picked={upload}
          close={() => setUpload(undefined)}
        />
      )}
    </>
  );
  return pagesPath && drive.scope === "workspace" && canOpenUpload ? (
    <StagingCleanup
      scope={{
        org: drive.org,
        workspace: drive.workspace,
        account,
        basePath: pagesPath,
      }}
    >
      {surface}
    </StagingCleanup>
  ) : (
    surface
  );
}
