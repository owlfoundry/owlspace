import { ListPage } from "../components/layout/PageLayout";
import { useCapabilities } from "../api/session";
import { WorkBar } from "../shell/WorkBar";
import { useLocale } from "../i18n/provider";
import { useState } from "react";
import { useSearchParams } from "react-router";
import { Button, EmptyState, SegmentedControl } from "../components/ui";
import { workspacePath } from "../routes";
import { isReadOnly, type WorkspaceProps } from "./Workspace";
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
  const writable =
    !isReadOnly(org, workspace) && workspace.effective_role !== "viewer";
  const enabled = useCapabilities(true).data?.space_files_enabled === true;
  const canDelete =
    workspace.lifecycle === "active" && workspace.effective_role !== "viewer";
  const [params, setParams] = useSearchParams();
  const chat = params.get("show") === "chat";
  const [upload, setUpload] = useState(false);
  return (
    <ListPage className="files-page">
      <WorkBar>
        {enabled && !chat && writable && (
          <Button variant="primary" onClick={() => setUpload(true)}>
            {t("files.upload")}
          </Button>
        )}
      </WorkBar>
      <div className="collab-tabs">
        <SegmentedControl
          label={t("files.type")}
          value={chat ? "chat" : "space"}
          options={[
            { value: "space", label: t("files.space") },
            { value: "chat", label: t("files.chat") },
          ]}
          onChange={(next) =>
            setParams(next === "chat" ? { show: "chat" } : {})
          }
        />
      </div>
      {chat ? (
        <ChatFilesTab
          scope={scope}
          root={workspacePath(tenancy, org, workspace)}
          workspace={workspace.name}
          account={account}
          writable={writable}
          transfers={enabled}
        />
      ) : enabled ? (
        <SpaceFilesTab
          scope={scope}
          account={account}
          writable={writable}
          canDelete={canDelete}
        />
      ) : (
        <EmptyState icon="folder" title={t("files.notConfigured")} />
      )}
      {enabled && !chat && writable && upload && (
        <Upload
          scope={scope}
          account={account}
          close={() => setUpload(false)}
        />
      )}
    </ListPage>
  );
}
