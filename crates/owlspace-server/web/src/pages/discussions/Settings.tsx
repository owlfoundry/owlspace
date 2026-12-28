import { tagGroups } from "../../api/channel-tags";
import { TagField } from "./ChannelTags";
import { useLocale } from "../../i18n/provider";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { checkRevision, type People } from "../../api/boards";
import {
  channelApi,
  channelsOptions,
  channelPolicyOptions,
  creationApi,
  refreshDiscussions,
  type DiscussionPath,
} from "../../api/discussions";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
import { readable, type Scope } from "../../api/workspace";
import {
  GuardThreshold,
  guardDraftValue,
  parseGuardDraft,
} from "../../components/LoopGuard";
import { ProjectPicker } from "../../components/ProjectPicker";
import {
  Button,
  Dialog,
  ErrorState,
  Field,
  FormActions,
  Input,
  SettingRow,
  SettingsCard,
  Select,
  Textarea,
  Option,
  Combobox,
} from "../../components/ui";
import { SettingsForm } from "../../components/ui/SettingsForm";
import { field, useAction } from "../../components/ui/action";

const postingOptions = [
  "all_members",
  "writers_only",
  "managers_only",
] as const;
const creationOptions = ["members_and_admins", "admins_only"] as const;
export function ChannelCreationPolicy({
  scope,
  editable,
}: {
  scope: Scope;
  editable: boolean;
}) {
  const { t } = useLocale();
  const action = useAction();
  const options = channelPolicyOptions(scope);
  const query = useQuery(options);
  const policy = readable(query);
  return (
    <SettingsCard
      title={t("settings.channelCreation")}
      detail={t("settings.chooseWhoCanCreatePublicAndPrivate")}
    >
      <ErrorState error={query.error} />
      {policy && (
        <form
          className="settings-card-form"
          key={`${policy.public}:${policy.private}`}
          onSubmit={(event) => {
            event.preventDefault();
            const data = new FormData(event.currentTarget);
            const publicPolicy = creationOptions.find(
              (value) => value === field(data, "public"),
            );
            const privatePolicy = creationOptions.find(
              (value) => value === field(data, "private"),
            );
            if (publicPolicy && privatePolicy)
              void action.run(async () => {
                required(
                  await api.PATCH(creationApi, {
                    params: { path: scope },
                    body: { public: publicPolicy, private: privatePolicy },
                  }),
                );
                await queryClient.invalidateQueries({
                  queryKey: options.queryKey,
                });
              });
          }}
        >
          {(["public", "private"] as const).map((kind) => (
            <SettingRow
              key={kind}
              label={t(
                kind === "public"
                  ? "chat.publicCreation"
                  : "chat.privateCreation",
              )}
            >
              <Select
                name={kind}
                defaultValue={policy[kind]}
                disabled={!editable || action.pending}
              >
                <Option value="members_and_admins">
                  {t("settings.membersAndAdmins")}
                </Option>
                <Option value="admins_only">{t("settings.adminsOnly")}</Option>
              </Select>
            </SettingRow>
          ))}
          <ErrorState error={action.error} />
          {editable && (
            <FormActions>
              <Button disabled={action.pending} type="submit">
                {t("settings.saveCreationPolicy")}
              </Button>
            </FormActions>
          )}
        </form>
      )}
    </SettingsCard>
  );
}

type Channel = Schema<"ChannelSnapshot">;
export function ResponderField({
  people,
  privateRoom,
  channel,
  managersOnly = false,
  value,
  change,
  disabled,
}: {
  people: People;
  privateRoom: boolean;
  channel?: Channel;
  managersOnly?: boolean;
  value: string;
  change: (_id: string) => void;
  disabled: boolean;
}) {
  const { t } = useLocale();
  const Control = channel ? SettingRow : Field;
  const candidates = people.agents.filter(
    (agent) =>
      agent.response_eligible &&
      (!managersOnly ||
        channel?.members.some(
          (member) =>
            member.agent_id === agent.agent_id && member.role === "manager",
        )),
  );
  const missing =
    value && !candidates.some((agent) => agent.agent_id === value);
  const addsMember =
    privateRoom &&
    value &&
    !channel?.members.some((member) => member.agent_id === value);
  return (
    <Control
      label={t("chat.defaultResponder")}
      hint={
        addsMember
          ? t("chat.responderJoins")
          : managersOnly
            ? t("chat.responderManager")
            : t("chat.responderHint")
      }
    >
      <Combobox value={value} onValueChange={change} disabled={disabled}>
        <Option value="">{t("chat.noResponder")}</Option>
        {missing && (
          <Option disabled value={value}>
            {people.agents.find((a) => a.agent_id === value)?.name ??
              t("discussions.agent")}{" "}
            · {t("chat.responderUnavailable")}
          </Option>
        )}
        {candidates.map((agent) => (
          <Option
            key={agent.agent_id}
            value={agent.agent_id}
            description={
              people.fleet.find(
                ({ machine }) => machine.machine_id === agent.machine_id,
              )?.machine.name
            }
          >
            {agent.name}
          </Option>
        ))}
      </Combobox>
    </Control>
  );
}

function Memberships({
  path,
  channel,
  people,
}: {
  path: DiscussionPath;
  channel: Channel;
  people: People;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [kind, setKind] = useState<"human" | "agent">("human");
  const change = (
    kind: Schema<"ChannelMemberKind">,
    id: string,
    role: Schema<"ChannelRole"> | null,
  ) =>
    action.run(async () => {
      const route = `${channelApi}/members/{kind}/{id}` as const;
      const params = { path: { ...path, kind, id } };
      if (role === null)
        ensureOk((await api.DELETE(route, { params })).response);
      else
        ensureOk((await api.PUT(route, { params, body: { role } })).response);
      await refreshDiscussions(path);
    });
  return (
    <section className="stack">
      <h3>{t("settings.membersAmpManagers")}</h3>
      <p className="muted">
        {channel.kind === "private"
          ? t("settings.inviteEachAgentExplicitlyBeforeItCan")
          : t("settings.assignExplicitManagersAndCollaborators")}
      </p>
      <ul className="collab-list">
        {channel.members.map((entry) => {
          const id = entry.account_id ?? entry.agent_id;
          if (!id) return null;
          const kind = entry.account_id ? "human" : "agent";
          const label =
            kind === "human"
              ? (people.roster.find((member) => member.account_id === id)
                  ?.display_name ?? t("chat.authorMember"))
              : (people.agents.find((agent) => agent.agent_id === id)?.name ??
                "Agent");
          return (
            <li className="collab-item" key={id}>
              <div className="row spread collab-wrap">
                <strong>{label}</strong>
                <div className="row collab-wrap">
                  <Select
                    aria-label={t("chat.roleNamed", { name: label })}
                    disabled={action.pending}
                    value={entry.role}
                    onValueChange={(nextValue) =>
                      void change(
                        kind,
                        id,
                        nextValue === "manager" ? "manager" : "member",
                      )
                    }
                  >
                    <Option value="member">{t("settings.member")}</Option>
                    <Option value="manager">{t("settings.manager")}</Option>
                  </Select>
                  <Button
                    variant="quiet-danger"
                    disabled={action.pending}
                    onClick={() => void change(kind, id, null)}
                    aria-label={t("common.removeNamed", { name: label })}
                  >
                    {t("common.remove")}
                  </Button>
                </div>
              </div>
            </li>
          );
        })}
      </ul>
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          const data = new FormData(event.currentTarget);
          void change(
            kind,
            field(data, "identity"),
            field(data, "role") === "manager" ? "manager" : "member",
          );
        }}
      >
        <fieldset
          className="operation-fieldset collab-form-grid"
          disabled={action.pending}
        >
          <Field label={t("settings.inviteType")}>
            <Select
              disabled={action.pending}
              value={kind}
              onValueChange={(nextValue) =>
                setKind(nextValue === "agent" ? "agent" : "human")
              }
            >
              <Option value="human">{t("settings.human")}</Option>
              <Option value="agent">{t("discussions.agent")}</Option>
            </Select>
          </Field>
          <Field
            label={
              kind === "human"
                ? t("discussions.workspaceMember")
                : t("discussions.agent")
            }
          >
            <Combobox
              key={kind}
              name="identity"
              required
              disabled={action.pending}
            >
              <Option value="">
                {t(
                  kind === "human"
                    ? "members.chooseAMember"
                    : "targetOrder.selectAnAgent",
                )}
              </Option>
              {(kind === "human"
                ? people.roster.map((p) => ({
                    id: p.account_id,
                    name: p.display_name,
                  }))
                : people.agents
                    .filter((a) => a.credential_active)
                    .map((a) => ({ id: a.agent_id, name: a.name }))
              )
                .filter(
                  ({ id }) =>
                    !channel.members.some(
                      (m) => (m.account_id ?? m.agent_id) === id,
                    ),
                )
                .map(({ id, name }) => (
                  <Option value={id} key={id}>
                    {name}
                  </Option>
                ))}
            </Combobox>
          </Field>
          <Field label={t("settings.role")}>
            <Select name="role" disabled={action.pending}>
              <Option value="member">{t("settings.member")}</Option>
              <Option value="manager">{t("settings.manager")}</Option>
            </Select>
          </Field>
        </fieldset>
        <ErrorState error={action.error} />
        <Button type="submit" disabled={action.pending}>
          {t("settings.invite")}{" "}
          {kind === "human" ? t("settings.member2") : t("discussions.agent")}
        </Button>
      </form>
    </section>
  );
}

export function ChannelSettings({
  path,
  channel,
  people,
  canManageProjects,
  close,
  onError,
}: {
  path: DiscussionPath;
  channel: Channel;
  people: People;
  canManageProjects: boolean;
  close: () => void;
  onError: (_error: unknown) => void;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [confirm, setConfirm] = useState<"private" | "archive" | null>(null);
  const authorizedList = useQuery(channelsOptions(path));
  const suggestions = tagGroups(readable(authorizedList) ?? []).map(
    ({ tag }) => tag,
  );
  async function request(body: Schema<"UpdateChannel">) {
    try {
      checkRevision(await api.PATCH(channelApi, { params: { path }, body }));
    } catch (error) {
      onError(error);
      throw error;
    }
  }
  async function update(body: Schema<"UpdateChannel">) {
    await request(body);
    await refreshDiscussions(path);
  }
  return (
    <Dialog
      open
      title={t("chat.settings")}
      close={close}
      dismissible={!action.pending}
    >
      {confirm ? (
        <div className="stack">
          <h3>
            {confirm === "archive"
              ? t("chat.archiveChannel")
              : t("chat.makePrivateNamed", { name: channel.name ?? "" })}
          </h3>
          <p>
            {t(
              confirm === "archive"
                ? "chat.archiveChannelDetail"
                : "settings.onlyAuthorizedMembersAndAdminsWillRetain",
            )}
          </p>
          <ErrorState error={action.error} />
          <div className="row">
            <Button onClick={() => setConfirm(null)} disabled={action.pending}>
              {t("settings.back")}
            </Button>
            <Button
              disabled={action.pending}
              variant={confirm === "archive" ? "danger" : "primary"}
              onClick={() =>
                void action.run(async () => {
                  await update({
                    action: confirm === "archive" ? "archive" : "make_private",
                    expected_revision: channel.revision,
                  });
                  setConfirm(null);
                  if (confirm === "archive") close();
                })
              }
            >
              {t(
                confirm === "archive"
                  ? "chat.archiveChannel"
                  : "settings.makePrivate",
              )}
            </Button>
          </div>
        </div>
      ) : (
        <div className="stack collab-settings">
          <SettingsForm
            fields={{
              name: channel.name ?? "",
              tags: JSON.stringify(channel.tags ?? []),
              topic: channel.topic ?? "",
              instructions: channel.instructions ?? "",
              responder: channel.default_response_agent_id ?? "",
              posting_policy: channel.posting_policy ?? "writers_only",
              warning: guardDraftValue(channel.loop_guard_warning_override),
              hard_stop: guardDraftValue(channel.loop_guard_hard_stop_override),
            }}
            fence={channel.revision}
            action={action}
            className="stack channel-settings-fields"
            label={t("settings.saveChannelSettings")}
            refresh={() => refreshDiscussions(path)}
            commit={(values) =>
              request({
                action: "update",
                expected_revision: channel.revision,
                name: values.name,
                tags: JSON.parse(values.tags) as string[],
                topic: values.topic,
                instructions: values.instructions,
                default_response_agent_id: values.responder || null,
                posting_policy:
                  postingOptions.find(
                    (value) => value === values.posting_policy,
                  ) ?? "writers_only",
                project_id: channel.project_id ?? null,
                loop_guard_warning_override: parseGuardDraft(values.warning),
                loop_guard_hard_stop_override: parseGuardDraft(
                  values.hard_stop,
                ),
              })
            }
          >
            {(values, set, locked) => (
              <>
                <SettingsCard title={t("settings.channelDetails")}>
                  <SettingRow label={t("chat.channelName")}>
                    <Input
                      value={values.name}
                      onChange={(event) =>
                        set("name", event.currentTarget.value)
                      }
                      required
                      readOnly={channel.is_default}
                    />
                  </SettingRow>
                  <SettingRow label={t("chat.topic")}>
                    <Input
                      value={values.topic}
                      onChange={(event) =>
                        set("topic", event.currentTarget.value)
                      }
                    />
                  </SettingRow>
                  <TagField
                    tags={JSON.parse(values.tags) as string[]}
                    setTags={(tags) => set("tags", JSON.stringify(tags))}
                    suggestions={suggestions}
                    disabled={locked}
                  />
                  <SettingRow label={t("settings.agentInstructions")}>
                    <Textarea
                      value={values.instructions}
                      onChange={(event) =>
                        set("instructions", event.currentTarget.value)
                      }
                    />
                  </SettingRow>
                  <SettingRow label={t("settings.postingPolicy")}>
                    <Select
                      value={values.posting_policy}
                      onValueChange={(value) => set("posting_policy", value)}
                      disabled={locked}
                    >
                      <Option value="all_members">
                        {t("settings.allMembers")}
                      </Option>
                      <Option value="writers_only">
                        {t("settings.writersOnly")}
                      </Option>
                      <Option value="managers_only">
                        {t("settings.managersOnly")}
                      </Option>
                    </Select>
                  </SettingRow>
                  <ResponderField
                    people={people}
                    privateRoom={channel.kind === "private"}
                    channel={channel}
                    managersOnly={values.posting_policy === "managers_only"}
                    value={values.responder}
                    change={(value) => set("responder", value)}
                    disabled={locked}
                  />
                </SettingsCard>
                <SettingsCard
                  title={t("limits.automatic")}
                  detail={t("settings.controlHowManyAutomaticAgentWakesThis")}
                >
                  <GuardThreshold
                    name="warning"
                    label={t("limits.warning")}
                    effective={channel.effective_loop_guard?.warning}
                    draft={{
                      value: values.warning,
                      change: (value) => set("warning", value),
                    }}
                    disabled={locked}
                  />
                  <GuardThreshold
                    name="hard_stop"
                    label={t("limits.hardStop")}
                    effective={channel.effective_loop_guard?.hard_stop}
                    draft={{
                      value: values.hard_stop,
                      change: (value) => set("hard_stop", value),
                    }}
                    disabled={locked}
                  />
                </SettingsCard>
              </>
            )}
          </SettingsForm>
          <ProjectPicker
            scope={path}
            label={t("settings.channelProject")}
            selection={channel.project_id ?? null}
            canSelect={!action.pending}
            canManageProjects={canManageProjects}
            onSelect={async (project_id) => {
              try {
                await request({
                  action: "set_project",
                  expected_revision: channel.revision,
                  project_id,
                });
              } finally {
                await refreshDiscussions(path);
              }
            }}
          />
          <Memberships path={path} channel={channel} people={people} />
          {!channel.is_default && (
            <Button
              variant="quiet-danger"
              disabled={action.pending}
              onClick={() => setConfirm("archive")}
            >
              {t("chat.archiveChannel")}
            </Button>
          )}
          {channel.kind === "public" && !channel.is_default && (
            <Button
              disabled={action.pending}
              onClick={() => setConfirm("private")}
            >
              {t("settings.changeVisibility")}
            </Button>
          )}
        </div>
      )}
    </Dialog>
  );
}
