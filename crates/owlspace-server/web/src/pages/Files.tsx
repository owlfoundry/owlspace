import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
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
import { Button, EmptyState, SegmentedControl } from "../components/ui";
import { useLocale } from "../i18n/provider";
import { workspacePath, type Org, type Workspace } from "../routes";
import { WorkBar } from "../shell/WorkBar";
import { type WorkspaceProps } from "./Workspace";
import { ChatFilesTab } from "./files/ChatFilesTab";
import { SpaceFilesTab } from "./files/SpaceFilesTab";
import { Upload } from "./files/UploadDialog";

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
  const drive = spaceDriveTarget(
    org.organization_id,
    workspace.workspace_id,
    driveScope,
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

  return (
    <ListPage className="files-page">
      {(chat || !enabled) && <WorkBar />}
      <div className="files-toolbar">
        <SegmentedControl
          label={t("files.type")}
          value={chat ? "chat" : "space"}
          options={[
            { value: "space", label: t("files.space") },
            { value: "chat", label: t("files.chat") },
          ]}
          onChange={(next) =>
            setParams(
              next === "chat"
                ? { show: "chat" }
                : driveScope === "workspace"
                  ? {}
                  : { scope: driveScope },
            )
          }
        />
        {!chat && (
          <SegmentedControl
            label={t("files.driveScope")}
            value={driveScope}
            options={visibleSpaceScopes(org).map((value) => ({
              value,
              label: scopeLabels[value],
            }))}
            onChange={(next) =>
              setParams(next === "workspace" ? {} : { scope: next })
            }
          />
        )}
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
  const [upload, setUpload] = useState(false);
  const personalUsageQuery = useQuery({
    ...personalFileUsageOptions(org.organization_id),
    enabled: drive.scope === "personal" && access.visible,
  });
  const personalUsage = readable(personalUsageQuery);
  const personalUploadsBlocked =
    drive.scope === "personal" && (!personalUsage || personalUsage.limit === 0);
  const canOpenUpload = access.canWrite && !personalUploadsBlocked;

  return (
    <>
      <WorkBar>
        {access.canWrite && (
          <Button
            variant="primary"
            disabled={personalUploadsBlocked}
            onClick={() => setUpload(true)}
          >
            {t("files.upload")}
          </Button>
        )}
      </WorkBar>
      <SpaceFilesTab
        drive={drive}
        driveName={driveName}
        org={org}
        workspace={workspace}
        account={account}
        pagesPath={pagesPath}
        writable={canOpenUpload}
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
      {canOpenUpload && upload && (
        <Upload
          drive={drive}
          driveName={driveName}
          account={account}
          close={() => setUpload(false)}
        />
      )}
    </>
  );
}
