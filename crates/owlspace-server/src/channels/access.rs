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
    pub(super) async fn human_caller(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
    ) -> Result<HumanCaller> {
        match caller {
            Caller::Human(human) => Ok(human),
            Caller::Session(session) => Ok(self.auth.recheck_caller(tx, session, None).await?),
            Caller::Pat(bearer, surface)
                if matches!(action, WorkspaceAction::Read | WorkspaceAction::Write) =>
            {
                Ok(human(
                    self.auth
                        .file_pat_identity(tx, bearer, surface, scope, action)
                        .await?
                        .account_id,
                ))
            }
            Caller::Agent(_) | Caller::Pat(_, _) => Err(AuthorityError::Denied.into()),
        }
    }

    pub(crate) async fn resolve(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        action: WorkspaceAction,
    ) -> Result<Reader> {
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
        let owner = match caller {
            Caller::Agent(bearer) => {
                self.auth
                    .agent_identity(tx, bearer, scope, action)
                    .await?
                    .owner_account_id
            }
            _ => {
                self.human_caller(tx, scope, caller, action)
                    .await?
                    .account_id
            }
        };
        let (accounts, agents) = targets;
        let mut accounts = [accounts, &[owner]].concat();
        self.extend_target_accounts(tx, scope, agents, &mut accounts)
            .await?;
        lock_accounts(tx, &accounts).await?;
        let quota = if check_org_write {
            self.auth
                .authority()
                .check_write_access(tx, scope.organization_id)
                .await
        } else {
            Ok(())
        };
        lock_workspace(tx, scope).await?;
        let actor = self.resolve(tx, scope, caller, action).await?;
        quota?;
        Ok(actor)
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
                WHERE (organization_id, workspace_id) = ($1, $2) AND id = ANY($3)",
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
        Ok((
            super::visibility::load(tx, scope, channel, actor).await?,
            true,
        ))
    }

    pub(super) async fn check_target(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        scope: WorkspaceScope,
        caller: Caller<'_>,
        actor: Reader,
        agent: Uuid,
    ) -> Result<()> {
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
        if channel.kind == Kind::Dm {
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
        let authorizer = self.auth.auth.authority().authorizer();
        let admission = authorizer
            .workspace_admission(tx, human(account), self.scope)
            .await?;
        admission.authorize(account, WorkspaceAction::Write)?;
        let owner = Reader::human(account, admission);
        self.auth
            .check_target(tx, self.scope, Caller::Human(human(account)), owner, agent)
            .await
    }

    pub(super) async fn require_post(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        channel: &Channel,
    ) -> Result<()> {
        if channel.archived_at.is_some() {
            return Err(ChannelError::Invalid("archived Channel"));
        }
        match channel.kind {
            Kind::Dm => self.require_exchange(tx, channel).await,
            _ if channel.posting_policy == Some(PostingPolicy::AllMembers)
                || self.manager(tx, channel).await? =>
            {
                Ok(())
            }
            _ => Err(AuthorityError::Denied.into()),
        }
    }
}
