import { useLocale } from "../i18n/provider";
import { useState } from "react";
import { useSearchParams } from "react-router";
import { Button, SegmentedControl } from "../components/ui";
import { workspacePath } from "../routes";
import { isReadOnly, WorkspaceHeading, type WorkspaceProps } from "./Workspace";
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
  const [params, setParams] = useSearchParams();
  const chat = params.get("show") === "chat";
  const [upload, setUpload] = useState(false);
  return (
    <div className="collab-surface">
      <WorkspaceHeading title={t("nav.files")}>
        {!chat && writable && (
          <Button variant="primary" onClick={() => setUpload(true)}>
            {t("files.upload")}
          </Button>
        )}
      </WorkspaceHeading>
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
        />
      ) : (
        <SpaceFilesTab scope={scope} account={account} writable={writable} />
      )}
      {!chat && upload && (
        <Upload
          scope={scope}
          account={account}
          close={() => setUpload(false)}
        />
      )}
    </div>
  );
}
