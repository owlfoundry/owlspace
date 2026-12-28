use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::authority::DispatchAction;

use super::{
    Caller, Channel, ChannelError, Channels, Kind, Operation, PostingPolicy, Reader, Result, Role,
    human, management,
};
use crate::authority::{
    AuthorityError, HumanCaller, WorkspaceAction, WorkspaceScope, lock_accounts, lock_workspace,
};

impl Channels<'_> {
    pub(crate) async fn human_caller(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
    ) -> Result<HumanCaller> {
        match caller {
            Caller::Human(human) => Ok(human),
            Caller::Session(session) => Ok(self.auth.recheck_caller(tx, session).await?),
            Caller::Delegated(bearer, surface)
                if matches!(action, WorkspaceAction::Read | WorkspaceAction::Write) =>
            {
                Ok(human(
                    self.auth
                        .delegated_identity(tx, bearer, surface, scope, action)
                        .await?
                        .account_id,
                ))
            }
            Caller::Agent(_) | Caller::Delegated(_, _) | Caller::Managed(_) => {
                Err(AuthorityError::Denied.into())
            }
        }
    }

    pub(crate) async fn resolve(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
    ) -> Result<Reader> {
        if let Caller::Managed(caller) = caller {
            return Ok(Reader::managed(
                caller.authorize_in(tx, scope, action).await?,
            ));
        }
        if let Caller::Agent(bearer) = caller {
            let agent = self.auth.agent_identity(tx, bearer, scope, action).await?;
            return Ok(Reader::agent(agent.agent_id));
        }
        let human = self.human_caller(tx, scope, caller, action).await?;
        let admission = self
            .auth
            .authority()
            .authorizer()
            .workspace_admission(tx, human, scope)
            .await?;
        admission.authorize(human.account_id, action)?;
        Ok(Reader::human(human.account_id, admission))
    }

    pub(super) async fn lock_actor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
        targets: (&[Uuid], &[Uuid]),
        check_org_write: bool,
    ) -> Result<Reader> {
        let (reader, quota) = self
            .lock_actor_with_admission(tx, scope, caller, action, targets, check_org_write.into())
            .await?;
        quota?;
        Ok(reader)
    }

    pub(super) async fn lock_actor_with_admission(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
        targets: (&[Uuid], &[Uuid]),
        org_write: crate::authority::OrganizationWrite,
    ) -> Result<(Reader, std::result::Result<(), AuthorityError>)> {
        let owners = match caller {
            Caller::Managed(managed) => managed.account_locks(tx, scope).await?,
            Caller::Agent(bearer) => vec![
                self.auth
                    .agent_identity(tx, bearer, scope, action)
                    .await?
                    .owner_account_id,
            ],
            _ => vec![
                self.human_caller(tx, scope, caller, action)
                    .await?
                    .account_id,
            ],
        };
        let (accounts, agents) = targets;
        let mut accounts = [accounts, &owners].concat();
        self.extend_target_accounts(tx, scope, agents, &mut accounts)
            .await?;
        lock_accounts(tx, &accounts).await?;
        let quota = org_write
            .lock(self.auth.authority(), tx, scope.organization_id)
            .await;
        lock_workspace(tx, scope).await?;
        let actor = self.resolve(tx, scope, caller, action).await?;
        Ok((actor, quota))
    }

    pub(super) async fn rostered(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        account: Uuid,
    ) -> Result<bool> {
        let authorizer = self.auth.authority().authorizer();
        match authorizer
            .workspace_admission(tx, human(account), scope)
            .await
        {
            Ok(admission) => Ok(admission.rostered()),
            Err(AuthorityError::Denied) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) async fn lock_command(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        channel_id: Uuid,
        command: &super::Command,
    ) -> Result<Option<(Reader, std::result::Result<(), AuthorityError>)>> {
        use super::{Command, Participant};
        let uses_default = match command {
            Command::Settings { fields, .. } | Command::SettingsWithTags { fields, .. } => {
                fields.default_response_agent_id.is_none()
            }
            Command::Append { content, .. } => content.undirected(),
            _ => false,
        };
        let (mut accounts, mut agents) = management::dm_participants(tx, scope, channel_id).await?;
        match command {
            Command::Settings { fields, .. } | Command::SettingsWithTags { fields, .. } => {
                agents.extend(match fields.default_response_agent_id {
                    Some(id) => id,
                    None => management::responder(tx, scope, channel_id).await?,
                });
            }
            Command::SetMember {
                participant: Participant::Human(id),
                ..
            } => accounts.push(*id),
            Command::SetMember {
                participant: Participant::Agent(id),
                ..
            } => agents.push(*id),
            Command::Append { content, .. } | Command::Edit { content, .. } => {
                accounts.extend(&content.mentioned_account_ids);
                agents.extend(&content.mentioned_agent_ids);
                if matches!(command, Command::Append { .. }) {
                    content
                        .extend_reply_locks(tx, scope, channel_id, &mut accounts, &mut agents)
                        .await?;
                }
            }
            _ => {}
        }
        let delete = command.is_delete();
        let discussion = matches!(caller, Caller::Session(_))
            && (command.message_input().is_some() || matches!(command, Command::Delete { .. }));
        let action = if discussion {
            WorkspaceAction::Read
        } else {
            WorkspaceAction::Write
        };
        let (actor, quota) = self
            .lock_actor_with_admission(
                tx,
                scope,
                caller,
                action,
                (&accounts, &agents),
                if matches!(command, Command::DeleteAttachment { .. }) || (delete && !discussion) {
                    crate::authority::OrganizationWrite::Policy
                } else {
                    (!delete || discussion).into()
                },
            )
            .await?;
        // Selection may have changed while waiting for the Workspace. Never add
        // an owner lock after the Organization fence; restart in account order.
        if uses_default
            && let Some(agent) = management::responder(tx, scope, channel_id).await?
            && !agents.contains(&agent)
        {
            return Ok(None);
        }
        if matches!(command, Command::DeleteAttachment { .. }) {
            quota?;
            self.resolve(tx, scope, caller, WorkspaceAction::Read)
                .await?;
            return Ok(Some((actor, Ok(()))));
        }
        if discussion && !actor.is_viewer() {
            self.resolve(tx, scope, caller, WorkspaceAction::Write)
                .await?;
        }
        Ok(Some((actor, quota)))
    }

    pub(super) async fn extend_target_accounts(
        &self,
        tx: &mut sqlx::PgConnection,
        scope: WorkspaceScope,
        agents: &[Uuid],
        accounts: &mut Vec<Uuid>,
    ) -> Result<()> {
        if !agents.is_empty() {
            // Owners are immutable. Only use this lookup to determine the account locks;
            // a missing target is reported after live caller and Channel admission.
            let owners: Vec<Uuid> = sqlx::query_scalar(
                "SELECT owner_account_id FROM agents
                WHERE (organization_id, workspace_id) = ($1, $2) AND id = ANY($3)
                  AND owner_account_id IS NOT NULL",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(agents)
            .fetch_all(tx)
            .await?;
            accounts.extend(owners);
        }
        Ok(())
    }

    pub(super) async fn mutation_channel(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        actor: Reader,
        channel: Uuid,
        allow_write_only: bool,
    ) -> Result<(Channel, bool)> {
        if let Caller::Agent(bearer) = caller {
            match self
                .auth
                .agent_identity(tx, bearer, scope, WorkspaceAction::Read)
                .await
            {
                Ok(_) => (),
                Err(crate::auth::AuthError::Authority(AuthorityError::Denied))
                    if allow_write_only =>
                {
                    return Ok((
                        super::visibility::public_write(tx, scope, channel).await?,
                        false,
                    ));
                }
                Err(error) => return Err(error.into()),
            }
        }
        if actor.is_viewer() {
            let own_agent_dm: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM channels
                WHERE (organization_id, workspace_id, id, dm_user_account_id) = ($1, $2, $3, $4) AND kind = 'dm')")
                .bind(scope.organization_id).bind(scope.workspace_id).bind(channel).bind(actor.id).fetch_one(&mut **tx).await?;
            if own_agent_dm {
                return Err(AuthorityError::Denied.into());
            }
        }
        Ok((
            super::visibility::load(tx, scope, channel, actor).await?,
            true,
        ))
    }

    pub(super) async fn require_dm_exchange(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        account: Uuid,
        agent: Uuid,
    ) -> Result<()> {
        let authorizer = self.auth.authority().authorizer();
        let admission = authorizer
            .workspace_admission(tx, human(account), scope)
            .await?;
        admission.authorize(account, WorkspaceAction::Write)?;
        let owner = Reader::human(account, admission);
        self.check_target(tx, scope, Caller::Human(human(account)), owner, agent)
            .await
    }

    pub(super) async fn check_target(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        actor: Reader,
        agent: Uuid,
    ) -> Result<()> {
        if let Caller::Managed(managed) = caller {
            let access = managed
                .authorize_in(tx, scope, WorkspaceAction::Write)
                .await?;
            crate::dispatch::require_managed_attention_target(
                tx,
                self.auth.authority().authorizer(),
                scope,
                access,
                agent,
            )
            .await?;
            return Ok(());
        }
        let machine_id = sqlx::query_scalar("SELECT machine_id FROM agents WHERE (organization_id, workspace_id, id) = ($1, $2, $3)")
            .bind(scope.organization_id).bind(scope.workspace_id).bind(agent).fetch_optional(&mut **tx).await?
            .ok_or(AuthorityError::Denied)?;
        let dispatch = DispatchAction {
            machine_id,
            agent_id: Some(agent),
        };
        let target = match caller {
            Caller::Agent(bearer) => {
                self.auth
                    .dispatch_agent_target_locked(tx, bearer, scope, dispatch)
                    .await?
            }
            _ => {
                self.auth
                    .authority()
                    .authorizer()
                    .dispatch_target_locked(tx, human(actor.id), scope, dispatch)
                    .await?
            }
        };
        // Dispatch establishes live binding, credentials and owner write ceiling. The
        // target independently needs an explicit read grant; dispatch never grants it.
        if !target.permissions.iter().any(|p| p == "read") {
            return Err(AuthorityError::Denied.into());
        }
        Ok(())
    }
}

impl Operation<'_, '_> {
    pub(super) async fn manager(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
    ) -> Result<bool> {
        if self.actor.is_viewer() || matches!(channel.kind, Kind::Dm | Kind::HumanDm) {
            return Ok(false);
        }
        Ok(self.actor.is_admin()
            || management::member_role(
                tx,
                self.scope,
                channel.id,
                self.actor.account(),
                self.actor.agent_id(),
            )
            .await?
                == Some(Role::Manager))
    }

    pub(super) async fn require_exchange(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
    ) -> Result<()> {
        let (Some(account), Some(agent)) = (channel.dm_user_account_id, channel.dm_agent_id) else {
            return Err(AuthorityError::Denied.into());
        };
        // The caller passed ChannelRead and live Workspace Write. For Agent replies that
        // includes the bound Agent's own write grant, not its owner's authority alone.
        // Both parties still depend on the bound human's current dispatch authority.
        self.auth
            .require_dm_exchange(tx, self.scope, account, agent)
            .await
    }

    pub(super) async fn require_post(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
    ) -> Result<()> {
        if self.actor.is_viewer() {
            if !matches!(self.caller, Caller::Session(_))
                || !(channel.kind == Kind::HumanDm
                    || channel.posting_policy == Some(PostingPolicy::AllMembers))
            {
                return Err(AuthorityError::Denied.into());
            }
            let admission = self
                .auth
                .auth
                .authority()
                .authorizer()
                .workspace_admission(tx, human(self.actor.id), self.scope)
                .await?;
            if !admission.active {
                return Err(AuthorityError::Denied.into());
            }
        }
        if channel.archived_at.is_some() {
            return Err(ChannelError::Invalid("archived Channel"));
        }
        match channel.kind {
            Kind::Dm => self.require_exchange(tx, channel).await,
            Kind::HumanDm => {
                let (Some(low), Some(high)) =
                    (channel.human_low_account_id, channel.human_high_account_id)
                else {
                    return Err(AuthorityError::Denied.into());
                };
                if self.auth.rostered(tx, self.scope, low).await?
                    && self.auth.rostered(tx, self.scope, high).await?
                {
                    Ok(())
                } else {
                    Err(AuthorityError::Denied.into())
                }
            }
            Kind::Public | Kind::Private => match channel.posting_policy {
                Some(PostingPolicy::AllMembers | PostingPolicy::WritersOnly) => Ok(()),
                Some(PostingPolicy::ManagersOnly)
                    if self.can_post_as_manager(tx, channel).await? =>
                {
                    Ok(())
                }
                _ => Err(AuthorityError::Denied.into()),
            },
        }
    }

    async fn can_post_as_manager(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
    ) -> Result<bool> {
        if !self.manager(tx, channel).await? {
            return Ok(false);
        }
        let Some(account) = self.actor.interactive_account else {
            return Ok(true);
        };
        let admission = self
            .auth
            .auth
            .authority()
            .authorizer()
            .workspace_admission(tx, human(account), self.scope)
            .await?;
        Ok(admission.administrator()
            || management::member_role(tx, self.scope, channel.id, Some(account), None).await?
                == Some(Role::Manager))
    }

    pub(super) fn authorize_mentions(
        &self,
        channel: &Channel,
        content: &super::Content,
    ) -> Result<()> {
        if !content.mentioned_agent_ids.is_empty()
            && (self.actor.is_viewer() || channel.kind == Kind::HumanDm)
        {
            return Err(AuthorityError::Denied.into());
        }
        Ok(())
    }

    pub(super) async fn authorize_command(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
        command: &super::Command,
    ) -> Result<()> {
        use super::Command;
        match command {
            Command::Append { content, .. } | Command::Edit { content, .. } => {
                self.require_post(tx, channel).await?;
                self.authorize_mentions(channel, content)?;
                match command {
                    Command::Append {
                        expected_thread_epoch,
                        ..
                    } if self.actor.managed && channel.kind == Kind::Dm => {
                        super::timeline::check_epoch(*expected_thread_epoch, channel.thread_epoch)?;
                    }
                    Command::Edit { message_id, .. } => {
                        // Admit an idempotent replay even after the recorded revision is no longer current.
                        let message = self.authored_message(tx, channel, *message_id).await?;
                        if !self.is_author(&message) {
                            return Err(AuthorityError::Denied.into());
                        }
                    }
                    _ => {}
                }
            }
            Command::Delete { message_id, .. } | Command::DeleteAttachment { message_id, .. } => {
                if !self.manager(tx, channel).await? {
                    let message = self.editable(tx, channel, *message_id).await?;
                    if !self.is_author(&message) {
                        return Err(AuthorityError::Denied.into());
                    }
                    self.require_post(tx, channel).await?;
                }
            }
            Command::Reset { .. } if channel.kind == Kind::Dm => {
                if self.actor.account() != channel.dm_user_account_id {
                    return Err(AuthorityError::Denied.into());
                }
                self.require_exchange(tx, channel).await?;
            }
            _ if channel.kind == Kind::HumanDm => return Err(AuthorityError::Denied.into()),
            _ => {}
        }
        Ok(())
    }
}
