use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::authority::{AuthorityError, WorkspaceScope};

use crate::inbox::{NotificationCategory, NotificationInput};

use super::{
    Change, Channel, ChannelError, ChannelSummary, Content, EntryKind, HistoryWindow, Kind,
    Message, Mutation, Operation, Reader, Result, links, management, visible_humans,
};

use super::visibility::{DM_AGENT_COLUMNS, DM_AGENT_JOIN};

impl Content {
    pub(super) fn undirected(&self) -> bool {
        self.reply_to_message_id.is_none()
            && self.mentioned_agent_ids.is_empty()
            && self.mentioned_account_ids.is_empty()
    }

    // Like explicit mentions, potential recipients are included in the ordered account
    // lock set before Workspace admission. This lookup confers no read or dispatch grant.
    pub(super) async fn extend_reply_locks(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        channel: Uuid,
        accounts: &mut Vec<Uuid>,
        agents: &mut Vec<Uuid>,
    ) -> Result<()> {
        if let Some(id) = self.reply_to_message_id {
            if let Some((account, agent)) = sqlx::query_as::<_, (Option<Uuid>, Option<Uuid>)>(
                "SELECT author_account_id,author_principal_id FROM channel_messages WHERE
                (organization_id,workspace_id,channel_id,id)=($1,$2,$3,$4)",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(channel)
            .bind(id)
            .fetch_optional(db)
            .await?
            {
                accounts.extend(account);
                agents.extend(agent);
            }
        } else if self.undirected() {
            agents.extend(management::responder(db, scope, channel).await?);
        }
        Ok(())
    }
}

impl Operation<'_, '_> {
    async fn reply_author(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
        id: Uuid,
    ) -> Result<(Option<Uuid>, Option<Uuid>)> {
        if !matches!(channel.kind, Kind::Public | Kind::Private) {
            return Err(ChannelError::Invalid(
                "replies require a public or private Channel",
            ));
        }
        // A write-only Agent must not use the parent lookup as a history oracle.
        self.auth
            .resolve(
                tx,
                self.scope,
                self.caller,
                crate::authority::WorkspaceAction::Read,
            )
            .await?;
        sqlx::query_as(
            "SELECT author_account_id,author_principal_id FROM channel_messages WHERE
            (organization_id,workspace_id,channel_id,thread_epoch,id)=($1,$2,$3,$4,$5)
            AND entry_kind='message' AND deleted_at IS NULL",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(channel.id)
        .bind(channel.thread_epoch)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(ChannelError::NotFound)
    }

    pub(super) async fn append(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        expected_epoch: i64,
        mut content: Content,
    ) -> Result<Mutation> {
        self.require_post(tx, &channel).await?;
        check_epoch(expected_epoch, channel.thread_epoch)?;
        self.check_content(tx, &channel, &mut content).await?;
        let (reply_account, reply_agent) = if let Some(id) = content.reply_to_message_id {
            self.reply_author(tx, &channel, id).await?
        } else {
            (None, None)
        };
        let message = self
            .insert(tx, &channel, EntryKind::Message, &content)
            .await?;
        self.store_links(tx, &message, &content).await?;
        let dm_reply = channel.kind == Kind::Dm && self.actor.agent_id().is_some();
        let inbox = if dm_reply {
            channel.dm_user_account_id.into_iter().collect()
        } else if channel.kind == Kind::Dm {
            Vec::new()
        } else if channel.kind == Kind::HumanDm {
            [channel.human_low_account_id, channel.human_high_account_id]
                .into_iter()
                .flatten()
                .filter(|id| Some(*id) != self.actor.account())
                .collect()
        } else {
            let mut recipients = message.mentioned_account_ids.clone();
            if let Some(account) = reply_account
                && Some(account) != self.actor.account()
                && !recipients.contains(&account)
            {
                recipients.extend(
                    visible_humans(
                        tx,
                        self.auth.auth.authority().authorizer(),
                        self.scope,
                        channel.id,
                        &[account],
                    )
                    .await?,
                );
            }
            recipients
        };
        let new_agent_mentions = if matches!(channel.kind, Kind::Dm | Kind::HumanDm) {
            Vec::new()
        } else {
            let mut targets = self.new_agent_mentions(&message, &[]);
            if self.actor.account().is_some()
                && !self.actor.is_viewer()
                && let Some(agent) = reply_agent.or_else(|| message.default_responder(&channel))
                && !targets.contains(&agent)
            {
                targets.push(agent);
            }
            targets
        };
        Ok(Mutation {
            channel,
            message: Some(message),
            change: if dm_reply {
                Change::DmReply
            } else {
                Change::Appended
            },
            new_agent_mentions,
            inbox,
        })
    }

    pub(super) async fn edit(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        id: Uuid,
        expected_revision: i64,
        mut content: Content,
    ) -> Result<Mutation> {
        self.require_post(tx, &channel).await?;
        let prior = self.editable(tx, &channel, id).await?;
        if !self.is_author(&prior) {
            return Err(AuthorityError::Denied.into());
        }
        management::check_revision(expected_revision, prior.revision)?;
        self.check_content(tx, &channel, &mut content).await?;
        let previous_implicit =
            if prior.reply_to_message_id.is_some() && prior.author_account_id.is_some() {
                sqlx::query_scalar::<_, Option<Uuid>>(
                    "SELECT author_principal_id FROM channel_messages WHERE
                (organization_id,workspace_id,channel_id,id)=($1,$2,$3,$4) AND deleted_at IS NULL",
                )
                .bind(self.scope.organization_id)
                .bind(self.scope.workspace_id)
                .bind(channel.id)
                .bind(prior.reply_to_message_id)
                .fetch_optional(&mut **tx)
                .await?
                .flatten()
            } else {
                prior.default_responder(&channel)
            };
        let message = sqlx::query_as("UPDATE channel_messages SET body = $5, mentioned_account_ids = $6, mentioned_agent_ids = $7,
            default_response_revision = CASE WHEN cardinality($6::uuid[]) + cardinality($7::uuid[]) = 0 THEN default_response_revision END,
            edited_by_account_id = $8, edited_by_principal_id = $9, edited_at = clock_timestamp(), revision = revision + 1
            WHERE (organization_id, workspace_id, channel_id, id) = ($1, $2, $3, $4) RETURNING *")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel.id).bind(id).bind(&content.body)
            .bind(&content.mentioned_account_ids).bind(&content.mentioned_agent_ids).bind(self.actor.account()).bind(self.actor.agent_id())
            .fetch_one(&mut **tx).await?;
        self.store_links(tx, &message, &content).await?;
        let inbox = if matches!(channel.kind, Kind::Dm | Kind::HumanDm) {
            Vec::new()
        } else {
            added(&content.mentioned_account_ids, &prior.mentioned_account_ids).collect()
        };
        let new_agent_mentions = if matches!(channel.kind, Kind::Dm | Kind::HumanDm)
            || prior.thread_epoch != channel.thread_epoch
        {
            Vec::new()
        } else {
            let mut added = self.new_agent_mentions(&message, &prior.mentioned_agent_ids);
            added.retain(|id| Some(*id) != previous_implicit);
            added
        };
        Ok(Mutation {
            channel,
            message: Some(message),
            change: Change::Edited,
            new_agent_mentions,
            inbox,
        })
    }

    pub(super) async fn delete(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        id: Uuid,
        expected_revision: i64,
        attachment: Option<Uuid>,
    ) -> Result<Mutation> {
        let prior = self.editable(tx, &channel, id).await?;
        if !self.manager(tx, &channel).await? {
            if !self.is_author(&prior) {
                return Err(AuthorityError::Denied.into());
            }
            self.require_post(tx, &channel).await?;
        }
        let cutoff = if attachment.is_some() {
            crate::kanban::attachments::retention_cutoff(self.auth.auth, tx, self.scope).await?
        } else {
            None
        };
        let ids = crate::kanban::attachments::AttachmentOwner::Message(id)
            .live_ids(tx, self.scope, attachment, cutoff)
            .await?;
        if attachment.is_some() && ids.is_empty() {
            return Err(ChannelError::NotFound);
        }
        management::check_revision(expected_revision, prior.revision)?;
        let now = crate::files::intents::now(tx).await?;
        let message = sqlx::query_as("UPDATE channel_messages SET body = CASE WHEN $8 THEN '' ELSE body END,
            mentioned_account_ids = CASE WHEN $8 THEN '{}' ELSE mentioned_account_ids END,
            mentioned_agent_ids = CASE WHEN $8 THEN '{}' ELSE mentioned_agent_ids END,
            deleted_at = CASE WHEN $8 THEN $7 ELSE NULL END, edited_by_account_id = $5, edited_by_principal_id = $6,
            edited_at = $7, revision = revision + 1
            WHERE (organization_id, workspace_id, channel_id, id) = ($1, $2, $3, $4) RETURNING *")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel.id).bind(id)
            .bind(self.actor.account()).bind(self.actor.agent_id()).bind(now).bind(attachment.is_none())
            .fetch_one(&mut **tx).await?;
        crate::kanban::attachments::remove(tx, self.scope, &ids, now).await?;
        Ok(Mutation {
            channel,
            message: Some(message),
            change: if attachment.is_some() {
                Change::Edited
            } else {
                Change::Deleted
            },
            new_agent_mentions: Vec::new(),
            inbox: Vec::new(),
        })
    }

    pub(super) async fn reset(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: Channel,
        expected_epoch: i64,
    ) -> Result<Mutation> {
        if channel.kind == Kind::Dm {
            if self.actor.account() != channel.dm_user_account_id {
                return Err(AuthorityError::Denied.into());
            }
            self.require_exchange(tx, &channel).await?;
        } else if !self.manager(tx, &channel).await? {
            return Err(AuthorityError::Denied.into());
        }
        if channel.archived_at.is_some() {
            return Err(ChannelError::Invalid("archived Channel"));
        }
        check_epoch(expected_epoch, channel.thread_epoch)?;
        let channel = sqlx::query_as("UPDATE channels SET thread_epoch = thread_epoch + 1, revision = revision + 1,
            updated_at = clock_timestamp() WHERE (organization_id, workspace_id, id) = ($1, $2, $3) RETURNING *")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel.id).fetch_one(&mut **tx).await?;
        let message = self
            .insert(tx, &channel, EntryKind::ContextDivider, &Content::default())
            .await?;
        Ok(Mutation {
            channel,
            message: Some(message),
            change: Change::Reset,
            new_agent_mentions: Vec::new(),
            inbox: Vec::new(),
        })
    }

    async fn store_links(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        message: &Message,
        content: &Content,
    ) -> Result<()> {
        let can_read = match self
            .auth
            .resolve(
                tx,
                self.scope,
                self.caller,
                crate::authority::WorkspaceAction::Read,
            )
            .await
        {
            Ok(_) => true,
            Err(
                ChannelError::Authority(AuthorityError::Denied)
                | ChannelError::Credential(crate::auth::AuthError::Authority(AuthorityError::Denied)),
            ) => false,
            Err(error) => return Err(error),
        };
        links::store(
            tx,
            self.scope,
            message,
            content,
            self.auth.link_scope,
            can_read,
        )
        .await
    }

    async fn check_content(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
        content: &mut Content,
    ) -> Result<()> {
        self.authorize_mentions(channel, content)?;
        content.mentioned_account_ids.sort_unstable();
        content.mentioned_account_ids.dedup();
        content.mentioned_agent_ids.sort_unstable();
        content.mentioned_agent_ids.dedup();
        if !crate::discussion::payload_fits(
            &content.body,
            content.mentioned_account_ids.len(),
            content.mentioned_agent_ids.len(),
        ) {
            return Err(ChannelError::Invalid("discussion payload exceeds 2 MiB"));
        }
        let visible = visible_humans(
            tx,
            self.auth.auth.authority().authorizer(),
            self.scope,
            channel.id,
            &content.mentioned_account_ids,
        )
        .await?;
        if visible.len() != content.mentioned_account_ids.len() {
            return Err(ChannelError::Invalid(
                "human mention target cannot read this Channel",
            ));
        }
        // Agent mentions are valid text even when current authority prevents a wakeup.
        Ok(())
    }

    fn new_agent_mentions(&self, message: &Message, previous: &[Uuid]) -> Vec<Uuid> {
        added(&message.mentioned_agent_ids, previous)
            .filter(|id| self.actor.agent_id() != Some(*id))
            .collect()
    }

    pub(super) fn is_author(&self, message: &Message) -> bool {
        (message.author_account_id, message.author_principal_id)
            == (self.actor.account(), self.actor.agent_id())
    }

    pub(super) async fn editable(
        &self,
        db: &mut PgConnection,
        channel: &Channel,
        message: Uuid,
    ) -> Result<Message> {
        self.edit_message_target(db, channel, message, false).await
    }

    pub(super) async fn authored_message(
        &self,
        db: &mut PgConnection,
        channel: &Channel,
        message: Uuid,
    ) -> Result<Message> {
        self.edit_message_target(db, channel, message, true).await
    }

    async fn edit_message_target(
        &self,
        db: &mut PgConnection,
        channel: &Channel,
        message: Uuid,
        include_deleted: bool,
    ) -> Result<Message> {
        let epoch =
            (self.actor.managed && channel.kind == Kind::Dm).then_some(channel.thread_epoch);
        sqlx::query_as("SELECT * FROM channel_messages WHERE (organization_id, workspace_id, channel_id, id) = ($1, $2, $3, $4)
            AND entry_kind = 'message' AND ($5::bigint IS NULL OR thread_epoch = $5)
            AND ($6 OR deleted_at IS NULL)")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel.id).bind(message)
            .bind(epoch).bind(include_deleted).fetch_optional(db).await?.ok_or(ChannelError::NotFound)
    }

    async fn insert(
        &self,
        db: &mut PgConnection,
        channel: &Channel,
        kind: EntryKind,
        content: &Content,
    ) -> Result<Message> {
        // The Workspace lock also serializes sequence assignment, including context dividers.
        let response_revision = if kind == EntryKind::Message
            && content.undirected()
            && self.actor.account().is_some()
            && !self.actor.is_viewer()
            && channel.default_response_agent_id.is_some()
            && management::can_respond(db, self.scope, channel.id).await?
        {
            channel.default_response_revision
        } else {
            None
        };
        Ok(sqlx::query_as("INSERT INTO channel_messages (organization_id, workspace_id, channel_id, id, seq,
            entry_kind, thread_epoch, author_account_id, author_principal_id, body, mentioned_account_ids, mentioned_agent_ids, reply_to_message_id, default_response_revision)
            SELECT $1, $2, $3, $4, COALESCE(MAX(seq), 0) + 1, $5, $6, $7, $8, $9, $10, $11, $12, $13
            FROM channel_messages WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3) RETURNING *")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(channel.id).bind(Uuid::new_v4())
            .bind(kind).bind(channel.thread_epoch).bind(self.actor.account()).bind(self.actor.agent_id()).bind(&content.body)
            .bind(&content.mentioned_account_ids).bind(&content.mentioned_agent_ids).bind(content.reply_to_message_id).bind(response_revision).fetch_one(db).await?)
    }
}

impl Message {
    fn default_responder(&self, channel: &Channel) -> Option<Uuid> {
        channel
            .default_response_agent_id
            .filter(|_| self.default_response_revision == channel.default_response_revision)
    }
}

impl Mutation {
    pub(super) fn notices(
        &self,
        scope: WorkspaceScope,
        source_id: Uuid,
    ) -> impl Iterator<Item = NotificationInput> + '_ {
        self.inbox.iter().map(move |recipient| NotificationInput {
            id: Uuid::new_v4(),
            scope,
            recipient_account_id: *recipient,
            category: NotificationCategory::Mention,
            reason: match (self.channel.kind, self.change) {
                (Kind::HumanDm, _) => "human_dm_message",
                (_, Change::DmReply) => "dm_reply",
                _ => "channel_mention",
            }
            .into(),
            anchor_kind: "channel".into(),
            anchor_id: self.channel.id,
            source_kind: "channel_message".into(),
            source_id,
            gate_id: None,
            message_id: self.message.as_ref().map(|message| message.id),
            comment_id: None,
            title: None,
            body: None,
            created_at: None,
        })
    }
}

pub(super) fn check_epoch(expected: i64, current: i64) -> Result<()> {
    if expected != current {
        return Err(ChannelError::ThreadEpoch { current });
    }
    Ok(())
}

fn added<'a>(current: &'a [Uuid], previous: &'a [Uuid]) -> impl Iterator<Item = Uuid> + 'a {
    current.iter().copied().filter(|id| !previous.contains(id))
}

pub(super) async fn list(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    reader: Reader,
    mcp_page: Option<(Option<Uuid>, i64)>,
) -> Result<Vec<ChannelSummary>> {
    let predicate = Reader::scoped_sql("c", "$3", "$4", 7);
    Ok(sqlx::query_as(AssertSqlSafe(format!("SELECT c.*, {DM_AGENT_COLUMNS},
        COALESCE(latest.seq, 0) AS last_message_seq,
        (c.kind IN ('dm', 'human_dm') AND r.dm_hidden_through_seq IS NOT NULL
            AND COALESCE(latest.seq, 0) <= r.dm_hidden_through_seq) AS dm_hidden,
        EXISTS (SELECT 1 FROM channel_messages m WHERE (m.organization_id, m.workspace_id, m.channel_id) =
            (c.organization_id, c.workspace_id, c.id) AND $4::text <> 'agent' AND m.seq > COALESCE(r.position_seq, 0)
            AND m.entry_kind = 'message' AND m.deleted_at IS NULL) AS has_unread,
        EXISTS (SELECT 1 FROM channel_messages m WHERE (m.organization_id, m.workspace_id, m.channel_id) =
            (c.organization_id, c.workspace_id, c.id) AND $4::text <> 'agent' AND m.seq > COALESCE(r.position_seq, 0)
            AND m.entry_kind = 'message' AND m.deleted_at IS NULL AND $3 = ANY(m.mentioned_account_ids)) AS has_unread_mention,
        (c.kind IN ('public', 'private') AND c.archived_at IS NULL AND ($4::text = 'admin' OR
          ($4::text = 'human' AND EXISTS (SELECT 1 FROM channel_members cm WHERE
            (cm.organization_id, cm.workspace_id, cm.channel_id, cm.account_id) = (c.organization_id, c.workspace_id, c.id, $3)
            AND cm.role = 'manager')))) AS has_management_role
        FROM channels c {DM_AGENT_JOIN}
        LEFT JOIN LATERAL (
            SELECT seq FROM channel_messages m
            WHERE (m.organization_id, m.workspace_id, m.channel_id) = (c.organization_id, c.workspace_id, c.id)
              AND m.entry_kind = 'message' ORDER BY seq DESC LIMIT 1
        ) latest ON true
        LEFT JOIN channel_read_cursors r ON (r.organization_id, r.workspace_id, r.channel_id) =
            (c.organization_id, c.workspace_id, c.id) AND $4::text <> 'agent' AND r.account_id = $3
        WHERE (c.organization_id, c.workspace_id) = ($1, $2) AND {predicate}
          AND NOT (c.kind = 'dm' AND a.removed_at IS NOT NULL AND latest.seq IS NULL)
          AND ($5::uuid IS NULL OR c.id > $5)
        ORDER BY CASE WHEN $6::bigint IS NOT NULL THEN c.id END, c.is_default DESC, c.created_at, c.id LIMIT $6")))
        .bind(scope.organization_id).bind(scope.workspace_id).bind(reader.id).bind(reader.kind)
        .bind(mcp_page.and_then(|(after, _)| after)).bind(mcp_page.map(|(_, limit)| limit))
        .bind(reader.managed).bind(reader.discussion.map(|(channel, _)| channel)).bind(reader.discussion.map(|(_, epoch)| epoch))
        .fetch_all(db).await?)
}

pub(super) async fn history(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    window: HistoryWindow,
    limit: i64,
    epoch: Option<i64>,
) -> Result<(Vec<Message>, Vec<crate::discussion::ProjectedBody>)> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        message: Message,
        #[sqlx(flatten)]
        body: crate::discussion::ProjectedBody,
    }
    // Only scalar heads participate in the running sum; the suffix returns no mention arrays.
    let mention_bytes = crate::discussion::MENTION_BYTES_FLOOR;
    let (comparison, direction, boundary) = match window {
        HistoryWindow::Latest => ("<=", "DESC", i64::MAX),
        HistoryWindow::Before(seq) => ("<", "DESC", seq),
        HistoryWindow::After(seq) => (">", "ASC", seq),
        HistoryWindow::FromMessage(_) => {
            unreachable!("resolve message locator before reading rows")
        }
    };
    let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH heads AS MATERIALIZED (
            SELECT id,seq,{mention_bytes} AS mention_bytes FROM channel_messages
            WHERE (organization_id,workspace_id,channel_id)=($1,$2,$3) AND seq {comparison} $4
              AND ($7::bigint IS NULL OR thread_epoch=$7) ORDER BY seq {direction} LIMIT $5
        ), sized AS (
            SELECT *,SUM(mention_bytes) OVER (ORDER BY seq {direction}) AS mention_total FROM heads
        ) SELECT m.id,channel_id,m.seq,entry_kind,thread_epoch,author_account_id,author_principal_id,reply_to_message_id,default_response_revision,
            CASE WHEN p.mention_total <= $6 THEN mentioned_account_ids ELSE '{{}}'::uuid[] END AS mentioned_account_ids,
            CASE WHEN p.mention_total <= $6 THEN mentioned_agent_ids ELSE '{{}}'::uuid[] END AS mentioned_agent_ids,
            edited_by_account_id,edited_by_principal_id,revision,deleted_at,created_at,edited_at,
            ''::text AS body,p.mention_bytes,
            CASE WHEN deleted_at IS NULL AND entry_kind = 'message'
                THEN substring(convert_to(substring(body for 8192), 'UTF8') for 8192) ELSE ''::bytea END AS body_prefix,
            CASE WHEN deleted_at IS NULL AND entry_kind = 'message'
                THEN octet_length(body) ELSE 0 END AS body_bytes
        FROM sized p JOIN channel_messages m ON (m.organization_id,m.workspace_id,m.channel_id,m.id)=($1,$2,$3,p.id)
        ORDER BY m.seq {direction}"
    )))
    .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(boundary).bind(limit)
    .bind(i64::try_from(crate::discussion::LIST_BYTES).unwrap()).bind(epoch).fetch_all(db).await?;
    Ok(rows.into_iter().map(|row| (row.message, row.body)).unzip())
}

pub(super) async fn locate(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    message: Uuid,
    epoch: Option<i64>,
) -> Result<i64> {
    sqlx::query_scalar(
        "SELECT seq FROM channel_messages WHERE (organization_id, workspace_id, channel_id, id) = ($1, $2, $3, $4)
         AND ($5::bigint IS NULL OR thread_epoch = $5)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(message)
    .bind(epoch)
    .fetch_optional(db)
    .await?
    .ok_or(ChannelError::NotFound)
}

pub(super) async fn first_unread(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    account: Uuid,
) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT seq FROM channel_messages WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3)
           AND seq > COALESCE((SELECT position_seq FROM channel_read_cursors
             WHERE (organization_id, workspace_id, channel_id, account_id) = ($1, $2, $3, $4)), 0)
           AND entry_kind = 'message' AND deleted_at IS NULL ORDER BY seq LIMIT 1",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(account)
    .fetch_optional(db)
    .await?)
}

pub(super) async fn has_at_or_before(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    seq: i64,
    epoch: Option<i64>,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM channel_messages WHERE
        (organization_id,workspace_id,channel_id)=($1,$2,$3) AND seq <= $4
         AND ($5::bigint IS NULL OR thread_epoch=$5))",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(seq)
    .bind(epoch)
    .fetch_one(db)
    .await
}

pub(super) async fn live_message(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    message: Uuid,
) -> Result<Message> {
    sqlx::query_as(
        "SELECT * FROM channel_messages
        WHERE (organization_id, workspace_id, channel_id, id) = ($1, $2, $3, $4)
        AND entry_kind = 'message' AND deleted_at IS NULL",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(message)
    .fetch_optional(db)
    .await?
    .ok_or(ChannelError::NotFound)
}

pub(super) enum ReadPosition {
    Message(Uuid),
    Sequence(i64),
}

pub(super) async fn set_dm_visibility(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    account: Uuid,
    hidden: bool,
    through_seq: Option<i64>,
) -> Result<bool> {
    let changed = if hidden {
        let latest: Option<i64> = sqlx::query_scalar(
            "SELECT seq FROM channel_messages
             WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3)
               AND entry_kind = 'message' ORDER BY seq DESC LIMIT 1",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(channel)
        .fetch_optional(&mut *db)
        .await?;
        let latest = latest.unwrap_or(0);
        let until = through_seq.unwrap_or(latest);
        if !(0..=latest).contains(&until) {
            return Err(ChannelError::Invalid(
                "through_seq is outside the DM message range",
            ));
        }
        sqlx::query(
            "INSERT INTO channel_read_cursors (organization_id, workspace_id, channel_id, account_id, dm_hidden_through_seq)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (organization_id, workspace_id, channel_id, account_id) WHERE account_id IS NOT NULL
             DO UPDATE SET dm_hidden_through_seq = EXCLUDED.dm_hidden_through_seq
             WHERE channel_read_cursors.dm_hidden_through_seq IS DISTINCT FROM EXCLUDED.dm_hidden_through_seq",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(channel)
        .bind(account)
        .bind(until)
        .execute(db)
        .await?
    } else {
        sqlx::query(
            "UPDATE channel_read_cursors SET dm_hidden_through_seq = NULL
             WHERE (organization_id, workspace_id, channel_id, account_id) = ($1, $2, $3, $4)
               AND dm_hidden_through_seq IS NOT NULL",
        )
        .bind(scope.organization_id)
        .bind(scope.workspace_id)
        .bind(channel)
        .bind(account)
        .execute(db)
        .await?
    };
    Ok(changed.rows_affected() != 0)
}

pub(super) async fn mark_read(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    channel: Uuid,
    position: ReadPosition,
    account: Uuid,
) -> Result<(i64, bool)> {
    let (id, seq) = match position {
        ReadPosition::Message(id) => (Some(id), None),
        ReadPosition::Sequence(seq) => (None, Some(seq)),
    };
    let advanced = sqlx::query_scalar("INSERT INTO channel_read_cursors (organization_id, workspace_id, channel_id, account_id, position_seq)
        SELECT $1, $2, $3, $5, seq FROM channel_messages
        WHERE (organization_id, workspace_id, channel_id) = ($1, $2, $3) AND (id = $4 OR seq = $6) AND entry_kind = 'message'
        ON CONFLICT (organization_id, workspace_id, channel_id, account_id) WHERE account_id IS NOT NULL
        DO UPDATE SET position_seq = EXCLUDED.position_seq, updated_at = clock_timestamp()
        WHERE channel_read_cursors.position_seq < EXCLUDED.position_seq RETURNING position_seq")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(id).bind(account).bind(seq)
        .fetch_optional(&mut *db).await?;
    if let Some(seq) = advanced {
        return Ok((seq, true));
    }
    // The upsert skipped a prior cursor or the requested message did not exist.
    let current = sqlx::query_scalar(
        "SELECT c.position_seq FROM channel_read_cursors c
        JOIN channel_messages m USING (organization_id, workspace_id, channel_id)
        WHERE (c.organization_id, c.workspace_id, c.channel_id, c.account_id) = ($1, $2, $3, $5)
          AND (m.id = $4 OR m.seq = $6) AND m.entry_kind = 'message'",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(channel)
    .bind(id)
    .bind(account)
    .bind(seq)
    .fetch_optional(db)
    .await?
    .ok_or(ChannelError::NotFound)?;
    Ok((current, false))
}
