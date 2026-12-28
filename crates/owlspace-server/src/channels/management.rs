use std::collections::HashSet;

use sqlx::{PgConnection, Postgres, Transaction};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::authority::{AuthorityError, WorkspaceAction, WorkspaceScope};

use super::{
    Caller, Channel, ChannelError, ChannelFields, Channels, Command, CreationPolicy, Kind,
    Membership, Operation, Participant, Reader, Result, Role, human,
};

impl Channels<'_> {
    /// Set independent public and private Channel creation policies.
    ///
    /// # Errors
    /// Returns errors for denied Workspace management or database failures.
    pub async fn set_creation_policies(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        public: CreationPolicy,
        private: CreationPolicy,
    ) -> Result<Option<Uuid>> {
        let mut tx = self.auth.begin().await?;
        self.lock_actor(
            &mut tx,
            scope,
            caller,
            WorkspaceAction::ManagePolicy,
            (&[], &[]),
            true,
        )
        .await?;
        sqlx::query("UPDATE workspaces SET public_channel_creation_policy = $3, private_channel_creation_policy = $4
            WHERE (organization_id, id) = ($1, $2)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(public).bind(private).execute(&mut *tx).await?;
        let general = sqlx::query_scalar("SELECT id FROM channels WHERE (organization_id, workspace_id) = ($1, $2) AND is_default")
            .bind(scope.organization_id).bind(scope.workspace_id).fetch_optional(&mut *tx).await?;
        tx.commit().await?;
        Ok(general)
    }
}

pub(crate) async fn creation_policies(
    db: &mut PgConnection,
    scope: WorkspaceScope,
) -> Result<(CreationPolicy, CreationPolicy)> {
    Ok(sqlx::query_as(
        "SELECT public_channel_creation_policy, private_channel_creation_policy FROM workspaces
         WHERE (organization_id, id) = ($1, $2)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_one(db)
    .await?)
}

pub(super) async fn create(
    tx: &mut PgConnection,
    scope: WorkspaceScope,
    actor: Reader,
    kind: Kind,
    fields: ChannelFields,
    tags: Vec<String>,
) -> Result<Channel> {
    let account = actor.account().ok_or(AuthorityError::Denied)?;
    let policies = creation_policies(tx, scope).await?;
    let policy = match kind {
        Kind::Public => policies.0,
        Kind::Private => policies.1,
        Kind::Dm | Kind::HumanDm => {
            return Err(ChannelError::Invalid(
                "open DMs through their dedicated route",
            ));
        }
    };
    if policy == CreationPolicy::AdminsOnly && !actor.is_admin() {
        return Err(AuthorityError::Denied.into());
    }
    validate_fields(tx, scope, &fields).await?;
    let tags = validate_tags(tags)?;
    let channel: Channel = sqlx::query_as("INSERT INTO channels
        (organization_id, workspace_id, id, kind, name, topic, instructions, project_id, posting_policy,
         loop_guard_warning_override, loop_guard_hard_stop_override, default_response_agent_id, default_response_revision, tags)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, CASE WHEN $12::uuid IS NOT NULL THEN 1 END, $13) RETURNING *")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(kind)
        .bind(fields.name.trim()).bind(fields.topic).bind(fields.instructions).bind(fields.project_id)
        .bind(fields.posting_policy).bind(fields.loop_guard_warning_override).bind(fields.loop_guard_hard_stop_override)
        .bind(fields.default_response_agent_id.flatten()).bind(tags).fetch_one(&mut *tx).await?;
    put_member(
        tx,
        scope,
        channel.id,
        Participant::Human(account),
        Role::Manager,
    )
    .await?;
    Ok(channel)
}

pub(super) async fn find_dm(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
    agent: Uuid,
) -> Result<Option<Channel>> {
    Ok(sqlx::query_as("SELECT * FROM channels WHERE (organization_id, workspace_id, dm_user_account_id, dm_agent_id) = ($1, $2, $3, $4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(account).bind(agent).fetch_optional(db).await?)
}

pub(super) async fn create_dm(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
    agent: Uuid,
) -> Result<Channel> {
    Ok(sqlx::query_as("INSERT INTO channels (organization_id, workspace_id, id, kind, dm_user_account_id, dm_agent_id)
        VALUES ($1, $2, $3, 'dm', $4, $5) RETURNING *")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(account).bind(agent).fetch_one(db).await?)
}

pub(super) async fn find_human_dm(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    low: Uuid,
    high: Uuid,
) -> Result<Option<Channel>> {
    Ok(sqlx::query_as(
        "SELECT * FROM channels WHERE (organization_id, workspace_id) = ($1, $2)
        AND (human_low_account_id, human_high_account_id) = ($3, $4) AND kind = 'human_dm'",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(low)
    .bind(high)
    .fetch_optional(db)
    .await?)
}

pub(super) async fn create_human_dm(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    low: Uuid,
    high: Uuid,
) -> Result<Channel> {
    Ok(sqlx::query_as("INSERT INTO channels (organization_id, workspace_id, id, kind, human_low_account_id, human_high_account_id)
        VALUES ($1, $2, $3, 'human_dm', $4, $5)
        ON CONFLICT (organization_id, workspace_id, human_low_account_id, human_high_account_id) WHERE kind = 'human_dm'
        DO UPDATE SET human_low_account_id = EXCLUDED.human_low_account_id RETURNING *")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(Uuid::new_v4()).bind(low).bind(high).fetch_one(db).await?)
}

pub(super) async fn responder(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT default_response_agent_id FROM channels
        WHERE (organization_id,workspace_id,id)=($1,$2,$3) AND default_response_agent_id IS NOT NULL")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).fetch_optional(db).await?)
}

pub(super) async fn dm_participants(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
) -> Result<(Vec<Uuid>, Vec<Uuid>)> {
    let pair: Option<(Uuid, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT COALESCE(dm_user_account_id, human_low_account_id), human_high_account_id, dm_agent_id
         FROM channels WHERE (organization_id, workspace_id, id) = ($1, $2, $3) AND kind IN ('dm', 'human_dm')",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .fetch_optional(db)
    .await?;
    Ok(pair.map_or_else(
        || (Vec::new(), Vec::new()),
        |(low, high, agent)| {
            (
                [Some(low), high].into_iter().flatten().collect(),
                agent.into_iter().collect(),
            )
        },
    ))
}

impl Operation<'_, '_> {
    pub(super) async fn manage(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        command: Command,
    ) -> Result<Channel> {
        if matches!(channel.kind, Kind::Dm | Kind::HumanDm) {
            if let Command::SetProject {
                expected_revision,
                project_id,
            } = command
            {
                if self.actor.account() != channel.dm_user_account_id {
                    return Err(AuthorityError::Denied.into());
                }
                self.require_exchange(tx, &channel).await?;
                return self
                    .set_project(tx, &channel, expected_revision, project_id)
                    .await;
            }
            return Err(AuthorityError::Denied.into());
        }
        let self_leave = matches!(&command, Command::RemoveMember(participant) if *participant == self.actor.participant());
        if !self_leave && !self.manager(tx, &channel).await? {
            return Err(AuthorityError::Denied.into());
        }
        let scope = self.scope;
        match command {
            Command::Settings {
                expected_revision,
                fields,
            } => {
                self.settings(tx, &channel, expected_revision, fields, None)
                    .await
            }
            Command::SettingsWithTags {
                expected_revision,
                fields,
                tags,
            } => {
                self.settings(tx, &channel, expected_revision, fields, Some(tags))
                    .await
            }
            Command::SetMetadata {
                expected_revision,
                name,
                tags,
            } => {
                self.metadata(tx, &channel, expected_revision, name, tags)
                    .await
            }
            Command::SetProject {
                expected_revision,
                project_id,
            } => {
                self.set_project(tx, &channel, expected_revision, project_id)
                    .await
            }
            Command::MakePrivate { expected_revision } => {
                check_revision(expected_revision, channel.revision)?;
                if channel.is_default || channel.kind != Kind::Public {
                    return Err(ChannelError::Invalid(
                        "only a non-default public Channel can become private",
                    ));
                }
                // A visibility change cannot grant access to a new private member.
                let keep = if let Some(agent) = channel.default_response_agent_id {
                    member_role(tx, scope, channel.id, None, Some(agent))
                        .await?
                        .is_some()
                } else {
                    false
                };
                Ok(sqlx::query_as(
                    "UPDATE channels SET kind = 'private',
                    default_response_agent_id = CASE WHEN $4 THEN default_response_agent_id END,
                    default_response_revision = CASE WHEN $4 THEN default_response_revision END,
                    revision = revision + 1, updated_at = clock_timestamp()
                    WHERE (organization_id, workspace_id, id) = ($1, $2, $3) RETURNING *",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(channel.id)
                .bind(keep)
                .fetch_one(&mut **tx)
                .await?)
            }
            Command::Archive { expected_revision } => {
                self.archive(tx, &channel, expected_revision).await
            }
            Command::SetMember { participant, role } => {
                self.set_member(tx, channel, participant, role).await
            }
            Command::RemoveMember(participant) => {
                let (account, agent) = participant_ids(participant);
                sqlx::query("DELETE FROM channel_members WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3)
                    AND (account_id = $4 OR agent_id = $5)")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(channel.id).bind(account).bind(agent).execute(&mut **tx).await?;
                if agent.is_some() && agent == channel.default_response_agent_id {
                    return self.clear_responder(tx, channel.id).await;
                }
                Ok(channel)
            }
            _ => unreachable!("timeline command dispatched separately"),
        }
    }

    async fn archive(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
        expected_revision: i64,
    ) -> Result<Channel> {
        check_revision(expected_revision, channel.revision)?;
        if channel.is_default {
            return Err(ChannelError::Invalid("cannot archive #general"));
        }
        Ok(sqlx::query_as(
            "UPDATE channels SET archived_at = COALESCE(archived_at, clock_timestamp()),
            revision = revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id, workspace_id, id) = ($1, $2, $3) RETURNING *",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(channel.id)
        .fetch_one(&mut **tx)
        .await?)
    }

    async fn set_member(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        participant: Participant,
        role: Role,
    ) -> Result<Channel> {
        let scope = self.scope;
        match participant {
            Participant::Human(account) => {
                self.auth
                    .auth
                    .authority()
                    .authorizer()
                    .workspace(tx, human(account), scope, WorkspaceAction::Read)
                    .await?;
            }
            Participant::Agent(agent) => {
                // A private nonmember cannot reach this branch, including through its owner.
                self.auth
                    .check_target(tx, scope, self.caller, self.actor, agent)
                    .await?;
            }
        }
        put_member(tx, scope, channel.id, participant, role).await?;
        if channel.posting_policy == Some(super::PostingPolicy::ManagersOnly)
            && role != Role::Manager
            && let Participant::Agent(agent) = participant
            && Some(agent) == channel.default_response_agent_id
        {
            return self.clear_responder(tx, channel.id).await;
        }
        Ok(channel)
    }

    async fn clear_responder(&self, tx: &mut PgConnection, channel: Uuid) -> Result<Channel> {
        Ok(sqlx::query_as("UPDATE channels SET default_response_agent_id=NULL, default_response_revision=NULL,
            revision=revision+1, updated_at=clock_timestamp() WHERE (organization_id,workspace_id,id)=($1,$2,$3) RETURNING *")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel).fetch_one(tx).await?)
    }

    pub(super) async fn select_responder(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
        agent: Uuid,
    ) -> Result<()> {
        let role = member_role(tx, self.scope, channel.id, None, Some(agent)).await?;
        if channel.kind == Kind::Private && role.is_none() {
            put_member(
                tx,
                self.scope,
                channel.id,
                Participant::Agent(agent),
                Role::Member,
            )
            .await?;
        }
        if !can_respond(tx, self.scope, channel.id).await? {
            return Err(ChannelError::Invalid(
                "responder needs attention and permission to post",
            ));
        }
        Ok(())
    }

    async fn settings(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
        expected_revision: i64,
        fields: ChannelFields,
        tags: Option<Vec<String>>,
    ) -> Result<Channel> {
        let scope = self.scope;
        check_metadata_edit(channel, expected_revision, Some(&fields.name))?;
        validate_fields(tx, scope, &fields).await?;
        let tags = tags.map(validate_tags).transpose()?;
        let responder = fields
            .default_response_agent_id
            .unwrap_or(channel.default_response_agent_id);
        let selection = responder.filter(|_| {
            responder != channel.default_response_agent_id
                || Some(fields.posting_policy) != channel.posting_policy
        });
        if let Some(agent) = selection {
            self.auth
                .check_target(tx, scope, self.caller, self.actor, agent)
                .await?;
        }
        let updated: Channel = sqlx::query_as("UPDATE channels SET name = $4, topic = $5, instructions = $6, project_id = $7,
                    default_response_agent_id = $11,
                    default_response_revision = CASE WHEN $11::uuid IS NULL THEN NULL
                        WHEN default_response_agent_id = $11 THEN default_response_revision ELSE revision+1 END,
                    posting_policy = $8, loop_guard_warning_override = $9, loop_guard_hard_stop_override = $10,
                    tags = COALESCE($12, tags), revision = revision + 1, updated_at = clock_timestamp()
                    WHERE (organization_id, workspace_id, id) = ($1, $2, $3) RETURNING *")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(channel.id).bind(fields.name.trim())
                    .bind(fields.topic).bind(fields.instructions).bind(fields.project_id).bind(fields.posting_policy)
                    .bind(fields.loop_guard_warning_override).bind(fields.loop_guard_hard_stop_override).bind(responder).bind(tags).fetch_one(&mut **tx).await?;
        if let Some(agent) = selection {
            self.select_responder(tx, &updated, agent).await?;
        }
        Ok(updated)
    }

    async fn metadata(
        &self,
        tx: &mut PgConnection,
        channel: &Channel,
        expected_revision: i64,
        name: Option<String>,
        tags: Option<Vec<String>>,
    ) -> Result<Channel> {
        check_metadata_edit(channel, expected_revision, name.as_deref())?;
        if name.is_none() && tags.is_none() {
            return Err(ChannelError::Invalid("name or tags required"));
        }
        let tags = tags.map(validate_tags).transpose()?;
        Ok(sqlx::query_as(
            "UPDATE channels SET name = COALESCE($4, name), tags = COALESCE($5, tags),
             revision = revision + 1, updated_at = clock_timestamp()
             WHERE (organization_id, workspace_id, id) = ($1, $2, $3) RETURNING *",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(channel.id)
        .bind(name.as_deref().map(str::trim))
        .bind(tags)
        .fetch_one(tx)
        .await?)
    }

    async fn set_project(
        &self,
        tx: &mut PgConnection,
        channel: &Channel,
        expected_revision: i64,
        project: Option<Uuid>,
    ) -> Result<Channel> {
        check_revision(expected_revision, channel.revision)?;
        validate_project(tx, self.scope, project).await?;
        Ok(sqlx::query_as("UPDATE channels SET project_id = $4, revision = revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id, workspace_id, id) = ($1, $2, $3) RETURNING *")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel.id).bind(project).fetch_one(tx).await?)
    }
}

pub(super) fn check_revision(expected: i64, current: i64) -> Result<()> {
    if expected != current {
        return Err(ChannelError::Revision { current });
    }
    Ok(())
}

fn check_metadata_edit(channel: &Channel, expected: i64, name: Option<&str>) -> Result<()> {
    if channel.archived_at.is_some() {
        return Err(AuthorityError::Denied.into());
    }
    check_revision(expected, channel.revision)?;
    if let Some(name) = name {
        validate_name(name)?;
        if channel.is_default && name.trim() != "general" {
            return Err(ChannelError::Invalid("cannot rename #general"));
        }
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 128 || name.contains('\0') {
        return Err(ChannelError::Invalid("invalid Channel name"));
    }
    Ok(())
}

pub(crate) fn tag_key(tag: &str) -> String {
    let decomposed = tag.nfd().collect::<String>();
    unicase::UniCase::new(decomposed)
        .to_folded_case()
        .nfc()
        .collect()
}

fn validate_tags(tags: Vec<String>) -> Result<Vec<String>> {
    if tags.len() > 5 {
        return Err(ChannelError::Invalid("at most five Channel tags"));
    }
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(tags.len());
    for tag in tags {
        if tag.chars().any(char::is_control) {
            return Err(ChannelError::Invalid(
                "Channel tags cannot contain control characters",
            ));
        }
        let tag: String = tag.trim().nfc().collect();
        if tag.is_empty() || tag.chars().count() > 32 {
            return Err(ChannelError::Invalid(
                "Channel tags require 1 to 32 characters",
            ));
        }
        if seen.insert(tag_key(&tag)) {
            normalized.push(tag);
        }
    }
    Ok(normalized)
}

async fn validate_fields(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    fields: &ChannelFields,
) -> Result<()> {
    if fields.instructions.chars().count() > owlspace_types::fleet::MAX_INSTRUCTION_CHARS
        || fields.instructions.contains('\0')
    {
        return Err(ChannelError::Invalid("invalid Channel instructions"));
    }
    validate_name(&fields.name)?;
    if fields.topic.chars().count() > 4096
        || fields.loop_guard_warning_override.is_some_and(|n| n < 0)
        || fields.loop_guard_hard_stop_override.is_some_and(|n| n < 0)
    {
        return Err(ChannelError::Invalid("invalid Channel settings"));
    }
    validate_project(db, scope, fields.project_id).await
}

async fn validate_project(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    project: Option<Uuid>,
) -> Result<()> {
    if let Some(project) = project {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM workspace_projects
            WHERE (organization_id, workspace_id, id) = ($1, $2, $3))",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(project)
        .fetch_one(db)
        .await?;
        if !exists {
            return Err(ChannelError::Invalid("project outside this Workspace"));
        }
    }
    Ok(())
}

const fn participant_ids(participant: Participant) -> (Option<Uuid>, Option<Uuid>) {
    match participant {
        Participant::Human(id) => (Some(id), None),
        Participant::Agent(id) => (None, Some(id)),
    }
}

async fn put_member(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    participant: Participant,
    role: Role,
) -> Result<()> {
    let (account, agent) = participant_ids(participant);
    // Keep the two partial unique indexes explicit in the upsert inference.
    let conflict = match participant {
        Participant::Human(_) => {
            "(organization_id, workspace_id, channel_id, account_id) WHERE account_id IS NOT NULL"
        }
        Participant::Agent(_) => {
            "(organization_id, workspace_id, channel_id, agent_id) WHERE agent_id IS NOT NULL"
        }
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO channel_members
        (organization_id, workspace_id, channel_id, account_id, agent_id, role)
        VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT {conflict}
        DO UPDATE SET role = EXCLUDED.role, updated_at = clock_timestamp()"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(account)
    .bind(agent)
    .bind(role)
    .execute(db)
    .await?;
    Ok(())
}

pub(super) async fn member_role(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    account: Option<Uuid>,
    agent: Option<Uuid>,
) -> Result<Option<Role>> {
    Ok(sqlx::query_scalar("SELECT role FROM channel_members WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3)
        AND (account_id = $4 OR agent_id = $5)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(account).bind(agent).fetch_optional(db).await?)
}

pub(super) async fn members(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
) -> Result<Vec<Membership>> {
    Ok(sqlx::query_as("SELECT account_id, agent_id, role FROM channel_members
        WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3) ORDER BY account_id, agent_id")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).fetch_all(db).await?)
}

// Reply eligibility narrows only the default route. An explicit mention still only
// needs a readable Channel and attention admission. `c` names the current Channel.
pub(crate) const RESPONDER_CAN_POST: &str = "EXISTS (
    SELECT 1 FROM agents a LEFT JOIN channel_members cm ON
        (cm.organization_id,cm.workspace_id,cm.channel_id,cm.agent_id)=(c.organization_id,c.workspace_id,c.id,a.id)
    WHERE (a.organization_id,a.workspace_id,a.id)=(c.organization_id,c.workspace_id,c.default_response_agent_id)
        AND a.removed_at IS NULL AND 'attention'=ANY(a.delivery_purposes) AND a.permissions @> ARRAY['read','write']
        AND (c.kind='public' OR cm.agent_id IS NOT NULL)
        AND (c.posting_policy<>'managers_only' OR cm.role='manager'))";

pub(super) async fn can_respond(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
) -> Result<bool> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT {RESPONDER_CAN_POST} FROM channels c
        WHERE (c.organization_id,c.workspace_id,c.id)=($1,$2,$3)"
    )))
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .fetch_one(db)
    .await?)
}
