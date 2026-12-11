#![allow(clippy::missing_errors_doc)]

use std::collections::BTreeSet;

use sqlx::PgConnection;
use time::Duration;
use uuid::Uuid;

use crate::{
    authority::{
        AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
    },
    inbox::{self, NotificationCategory, NotificationInput},
};

use super::{Actor, Caller, Kanban, KanbanError, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum Follow {
    Following,
    Unfollowed,
}

#[derive(Clone, Copy, Debug)]
pub struct NotifyLimit {
    pub max: i64,
    pub window: Duration,
}

impl Default for NotifyLimit {
    fn default() -> Self {
        Self {
            max: 20,
            window: Duration::minutes(1),
        }
    }
}

pub struct Notify<'a> {
    pub title: Option<&'a str>,
    pub body: &'a str,
    pub idempotency_key: &'a str,
}

impl Notify<'_> {
    pub(crate) fn validate(&self) -> Result<()> {
        if self
            .title
            .is_some_and(|title| title.chars().count() > 200 || title.contains('\0'))
            || self.body.contains('\0')
            || self.body.trim().is_empty()
            || self.body.chars().count() > 4000
        {
            return Err(KanbanError::Invalid("invalid notify summary length"));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct NotifyResult {
    pub id: Uuid,
    pub hint_recipients: BTreeSet<Uuid>,
}

impl Kanban<'_> {
    /// A missing row means the human has no follow preference and is not following.
    pub async fn get_follow(
        &self,
        scope: WorkspaceScope,
        human: HumanCaller,
        card: Uuid,
    ) -> Result<Option<Follow>> {
        let mut tx = self.auth.begin_read().await?;
        let actor = self
            .resolve_actor(&mut tx, scope, Caller::Human(human), WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        Ok(sqlx::query_scalar("SELECT state FROM card_subscriptions WHERE (organization_id, workspace_id, card_id, account_id) = ($1,$2,$3,$4)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(human.account_id).fetch_optional(&mut *tx).await?)
    }

    pub async fn set_follow(
        &self,
        scope: WorkspaceScope,
        human: HumanCaller,
        card: Uuid,
        value: Follow,
    ) -> Result<()> {
        self.set_follow_as(scope, Caller::Human(human), card, value)
            .await
    }

    pub(crate) async fn set_follow_as(
        &self,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        card: Uuid,
        value: Follow,
    ) -> Result<()> {
        let account = match caller {
            Caller::Human(human) => human.account_id,
            Caller::Session(session) => session.account_id(),
            Caller::Delegated(..) | Caller::Agent(_) => {
                return Err(crate::auth::AuthError::Unauthorized.into());
            }
        };
        let mut tx = self.auth.begin().await?;
        lock_accounts(&mut tx, &[account]).await?;
        lock_workspace(&mut tx, scope).await?;
        let actor = self
            .resolve_actor(&mut tx, scope, caller, WorkspaceAction::Read)
            .await?;
        self.operation(&mut tx, scope, actor).card(card).await?;
        sqlx::query("INSERT INTO card_subscriptions (organization_id, workspace_id, card_id, account_id, state)
            VALUES ($1,$2,$3,$4,$5) ON CONFLICT (organization_id, workspace_id, card_id, account_id)
            DO UPDATE SET state = EXCLUDED.state")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card).bind(account).bind(value)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Send a Card-anchored Inbox summary using a live Machine Agent credential.
    pub async fn notify(
        &self,
        scope: WorkspaceScope,
        bearer: &str,
        card: Uuid,
        input: Notify<'_>,
        limit: NotifyLimit,
    ) -> Result<NotifyResult> {
        let mut tx = self.auth.begin().await?;
        let actor = self
            .authorize_mutation(&mut tx, scope, Caller::Agent(bearer), None)
            .await?;
        let mut op = self.operation(&mut tx, scope, actor);
        let card = op.card(card).await?;
        input.validate()?;
        let request = Idempotency::new(
            scope,
            actor,
            "card.notify",
            input.idempotency_key,
            &(card.id, input.title, input.body),
        )?;
        if let Some(id) = request.admit_notify(op.tx, limit).await? {
            return Ok(NotifyResult {
                id,
                hint_recipients: BTreeSet::new(),
            });
        }
        let recipients = op.notify_recipients(&card).await?;
        let id = op.source;
        request.record(op.tx, id).await?;
        let batch = inbox::record_batch(
            op.tx,
            scope,
            recipients.iter().map(|recipient| NotificationInput {
                id: Uuid::new_v4(),
                scope,
                recipient_account_id: *recipient,
                category: NotificationCategory::Update,
                reason: "agent_notify".into(),
                anchor_kind: "card".into(),
                anchor_id: card.id,
                source_kind: "agent_notify".into(),
                source_id: id,
                gate_id: None,
                title: input.title.map(str::to_owned),
                body: Some(input.body.to_owned()),
                created_at: None,
            }),
        )
        .await?;
        tx.commit().await?;
        if let Some(wake) = batch.next_wake_at {
            crate::jobs::record_committed_wake(wake);
            self.auth.dispatch_wake.arm_earlier(wake);
        }
        Ok(NotifyResult {
            id,
            hint_recipients: recipients,
        })
    }
}

impl super::Operation<'_, '_> {
    async fn notify_recipients(&mut self, card: &super::Card) -> Result<BTreeSet<Uuid>> {
        let scope = self.scope;
        let candidates: Vec<Uuid> = sqlx::query_scalar("SELECT account_id FROM card_subscriptions
            WHERE (organization_id,workspace_id,card_id) = ($1,$2,$3) AND state = 'following'
            UNION SELECT m.account_id FROM card_assignees ca
            JOIN principals p ON (p.organization_id,p.workspace_id,p.id) = (ca.organization_id,ca.workspace_id,ca.principal_id)
            JOIN members m ON (m.organization_id,m.workspace_id,m.id) = (p.organization_id,p.workspace_id,p.member_id)
            WHERE (ca.organization_id,ca.workspace_id,ca.card_id) = ($1,$2,$3) AND m.active")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(card.id).fetch_all(&mut **self.tx).await?;
        let mut recipients = BTreeSet::new();
        for account in candidates {
            if self.permits(account, WorkspaceAction::Read).await? {
                recipients.insert(account);
            }
        }
        if recipients.is_empty() {
            let authorizer = match card.execution_authorizer_account_id {
                Some(account) => Some(account),
                None => sqlx::query_scalar("SELECT m.account_id FROM principals p JOIN members m
                    ON (p.organization_id,p.workspace_id,p.member_id) = (m.organization_id,m.workspace_id,m.id)
                    WHERE (p.organization_id,p.workspace_id,p.id) = ($1,$2,$3) AND m.active")
                    .bind(scope.organization_id).bind(scope.workspace_id).bind(card.execution_authorizer_principal_id)
                    .fetch_optional(&mut **self.tx).await?,
            };
            if let Some(account) = authorizer
                && self.permits(account, WorkspaceAction::Read).await?
            {
                recipients.insert(account);
            } else {
                recipients = self.admins().await?;
            }
        }
        Ok(recipients)
    }
}

pub(crate) struct Idempotency<'a> {
    scope: WorkspaceScope,
    account: Option<Uuid>,
    principal: Option<Uuid>,
    operation: &'static str,
    key: &'a str,
    hash: [u8; 32],
}

impl<'a> Idempotency<'a> {
    pub(super) fn new(
        scope: WorkspaceScope,
        actor: Actor,
        operation: &'static str,
        key: &'a str,
        request: &impl serde::Serialize,
    ) -> Result<Self> {
        Self::new_for_ids(scope, (actor.human, actor.agent()), operation, key, request)
    }

    pub(crate) fn new_for_ids(
        scope: WorkspaceScope,
        (account, principal): (Option<Uuid>, Option<Uuid>),
        operation: &'static str,
        key: &'a str,
        request: &impl serde::Serialize,
    ) -> Result<Self> {
        use sha2::{Digest as _, Sha256};
        if !(1..=255).contains(&key.len()) {
            return Err(KanbanError::Invalid("invalid idempotency key length"));
        }
        let bytes = serde_json::to_vec(request)
            .map_err(|_| KanbanError::Invalid("invalid idempotency input"))?;
        Ok(Self {
            scope,
            account,
            principal,
            operation,
            key,
            hash: Sha256::digest(bytes).into(),
        })
    }

    pub(crate) async fn replay(&self, db: &mut PgConnection) -> Result<Option<Uuid>> {
        let prior: Option<(Uuid, Vec<u8>)> = sqlx::query_as("SELECT result_id, request_hash FROM idempotency_records
            WHERE (organization_id,workspace_id,operation,key) = ($1,$2,$3,$4)
            AND actor_account_id IS NOT DISTINCT FROM $5 AND actor_principal_id IS NOT DISTINCT FROM $6
            AND expires_at > clock_timestamp()")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.operation).bind(self.key)
            .bind(self.account).bind(self.principal).fetch_optional(db).await?;
        match prior {
            Some((id, hash)) if hash == self.hash => Ok(Some(id)),
            Some(_) => Err(AuthorityError::IdempotencyConflict.into()),
            None => Ok(None),
        }
    }

    pub(crate) async fn admit_notify(
        &self,
        db: &mut PgConnection,
        limit: NotifyLimit,
    ) -> Result<Option<Uuid>> {
        if let Some(id) = self.replay(db).await? {
            return Ok(Some(id));
        }
        if limit.max < 1
            || limit.window < Duration::milliseconds(1)
            || limit.window > Duration::days(1)
        {
            return Err(KanbanError::Invalid("invalid notify burst policy"));
        }
        let recent: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM idempotency_records
             WHERE (organization_id,workspace_id,actor_principal_id)=($1,$2,$3)
             AND operation IN ('card.notify','automation.notify')
             AND created_at > clock_timestamp() - $4 * interval '1 millisecond'",
        )
        .bind(self.scope.organization_id)
        .bind(self.scope.workspace_id)
        .bind(self.principal)
        .bind(i64::try_from(limit.window.whole_milliseconds()).unwrap_or(86_400_000))
        .fetch_one(db)
        .await?;
        if recent >= limit.max {
            return Err(KanbanError::NotifyBurstLimit);
        }
        Ok(None)
    }

    pub(crate) async fn record(&self, db: &mut PgConnection, id: Uuid) -> Result<()> {
        sqlx::query("INSERT INTO idempotency_records (organization_id,workspace_id,actor_account_id,actor_principal_id,operation,key,request_hash,result_id,expires_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp() + interval '24 hours')
            ON CONFLICT (organization_id,workspace_id,actor_account_id,actor_principal_id,operation,key)
            DO UPDATE SET request_hash = EXCLUDED.request_hash, result_id = EXCLUDED.result_id,
                          expires_at = EXCLUDED.expires_at, created_at = EXCLUDED.created_at")
            .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(self.account).bind(self.principal)
            .bind(self.operation).bind(self.key).bind(self.hash.as_slice()).bind(id).execute(db).await?;
        Ok(())
    }
}
