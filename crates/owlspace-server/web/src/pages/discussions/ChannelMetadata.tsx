import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { checkRevision, type People } from "../../api/boards";
import {
  channelApi,
  channelOptions,
  refreshDiscussions,
  type DiscussionPath,
} from "../../api/discussions";
import type { TagChoice } from "../../api/channel-tags";
import { api, type Schema } from "../../api/session";
import { accessLost } from "../../api/workspace";
import { Button, Dialog, ErrorState, Field, Input } from "../../components/ui";
import {
  isRevisionConflict,
  useAction,
  useRevisionDraft,
} from "../../components/ui/action";
import { useLocale } from "../../i18n/provider";
import { ChannelSettings } from "./Settings";
import { TagField } from "./ChannelTags";

type Mode = "rename" | "tags" | "settings";
export function ChannelMetadata({
  path,
  mode,
  people,
  suggestions,
  close,
  account,
  admin,
}: {
  path: DiscussionPath;
  mode: Mode;
  people: People;
  suggestions: TagChoice[];
  close: () => void;
  account: string;
  admin: boolean;
}) {
  const { t } = useLocale();
  const detail = useQuery({
    ...channelOptions(path),
    refetchOnMount: "always",
  });
  const channel =
    detail.isFetchedAfterMount && !accessLost(detail.error)
      ? detail.data
      : undefined;
  const permitted =
    channel &&
    !channel.archived_at &&
    (admin ||
      channel.members.some(
        (member) => member.account_id === account && member.role === "manager",
      ));
  const title = t(
    mode === "rename"
      ? "chat.renameChannel"
      : mode === "tags"
        ? "chat.manageTags"
        : "chat.settings",
  );
  if (!channel || !permitted)
    return (
      <Dialog open close={close} title={title}>
        {detail.error ? (
          <ErrorState
            error={detail.error}
            again={() => void detail.refetch()}
          />
        ) : channel ? (
          <p>{t("chat.unavailable")}</p>
        ) : (
          <p role="status">{t("common.loading")}</p>
        )}
      </Dialog>
    );
  if (mode === "settings")
    return (
      <ChannelSettings
        path={path}
        channel={channel}
        people={people}
        canManageProjects
        close={close}
        onError={(error) => {
          if (accessLost(error)) void detail.refetch();
        }}
      />
    );
  return (
    <MetadataForm
      path={path}
      mode={mode}
      title={title}
      channel={channel}
      close={close}
      suggestions={suggestions}
    />
  );
}

function MetadataForm({
  path,
  mode,
  title,
  channel,
  close,
  suggestions,
}: {
  path: DiscussionPath;
  mode: Exclude<Mode, "settings">;
  title: string;
  channel: Schema<"Channel">;
  close: () => void;
  suggestions: TagChoice[];
}) {
  const { t } = useLocale();
  const action = useAction();
  const draft = useRevisionDraft(channel);
  const [name, setName] = useState(channel.name ?? "");
  const [tags, setTags] = useState(channel.tags ?? []);
  return (
    <Dialog open close={close} title={title} dismissible={!action.pending}>
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          if (draft.revision == null || draft.conflicted) return;
          const revision = draft.revision;
          void action.run(async () => {
            try {
              checkRevision(
                await api.PATCH(channelApi, {
                  params: { path },
                  body: {
                    action: "set_metadata",
                    expected_revision: revision,
                    ...(mode === "rename" ? { name } : { tags }),
                  },
                }),
              );
            } catch (error) {
              if (isRevisionConflict(error)) draft.reject();
              await refreshDiscussions(path);
              throw error;
            }
            await refreshDiscussions(path);
            close();
          });
        }}
      >
        {mode === "rename" ? (
          <Field label={t("chat.channelName")}>
            <Input
              autoFocus
              required
              value={name}
              onChange={(event) => setName(event.currentTarget.value)}
            />
          </Field>
        ) : (
          <TagField
            tags={tags}
            setTags={setTags}
            suggestions={suggestions}
            disabled={action.pending}
          />
        )}
        <ErrorState error={action.error} />
        {draft.conflicted && (
          <Button onClick={draft.acceptLatest}>
            {t("revisionDialogs.useLatestRevision")}
          </Button>
        )}
        <Button
          type="submit"
          variant="primary"
          disabled={action.pending || draft.conflicted}
        >
          {t("common.save")}
        </Button>
      </form>
    </Dialog>
  );
}
