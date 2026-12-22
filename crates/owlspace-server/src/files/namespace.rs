use owlspace_types::files::SpaceFileScope;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::{FileActor, FileCaller, FileError, Result};
use crate::{
    auth::AgentAuthority,
    authority::{
        Authority, AuthorityError, HumanCaller, OrgAction, WorkspaceAction, WorkspaceScope,
    },
    dispatch::ManagedToolCaller,
};

/// A durable file namespace. Personal ownership is resolved from live authentication.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileNamespace {
    pub organization_id: Uuid,
    pub drive: Drive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Drive {
    Organization,
    Workspace(Uuid),
    Personal(Uuid),
}

impl From<WorkspaceScope> for FileNamespace {
    fn from(scope: WorkspaceScope) -> Self {
        Self {
            organization_id: scope.organization_id,
            drive: Drive::Workspace(scope.workspace_id),
        }
    }
}

impl FileNamespace {
    pub(crate) const fn from_columns(
        organization_id: Uuid,
        workspace_id: Option<Uuid>,
        owner: Option<Uuid>,
    ) -> Self {
        let drive = match (workspace_id, owner) {
            (Some(id), _) => Drive::Workspace(id),
            (None, Some(id)) => Drive::Personal(id),
            (None, None) => Drive::Organization,
        };
        Self {
            organization_id,
            drive,
        }
    }

    #[must_use]
    pub const fn scope(self) -> SpaceFileScope {
        match self.drive {
            Drive::Organization => SpaceFileScope::Organization,
            Drive::Workspace(_) => SpaceFileScope::Workspace,
            Drive::Personal(_) => SpaceFileScope::Personal,
        }
    }

    #[must_use]
    pub const fn workspace_id(self) -> Option<Uuid> {
        match self.drive {
            Drive::Workspace(id) => Some(id),
            _ => None,
        }
    }

    #[must_use]
    pub const fn workspace(self) -> Option<WorkspaceScope> {
        match self.drive {
            Drive::Workspace(workspace_id) => Some(WorkspaceScope {
                organization_id: self.organization_id,
                workspace_id,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub const fn owner(self) -> Option<Uuid> {
        match self.drive {
            Drive::Personal(id) => Some(id),
            _ => None,
        }
    }

    pub(super) const fn id(self) -> Uuid {
        match self.drive {
            Drive::Workspace(id) | Drive::Personal(id) => id,
            Drive::Organization => self.organization_id,
        }
    }

    // Literal scope predicates let PostgreSQL use the matching partial index.
    pub(super) const fn partition(self) -> &'static str {
        match self.drive {
            Drive::Organization => {
                "scope = 'organization' AND organization_id = $1 AND $2::uuid = $1"
            }
            Drive::Workspace(_) => {
                "scope = 'workspace' AND organization_id = $1 AND workspace_id = $2"
            }
            Drive::Personal(_) => {
                "scope = 'personal' AND organization_id = $1 AND owner_account_id = $2"
            }
        }
    }

    // A retired namespace already refunded its reservations; lifecycle cleanup owns its payloads.
    pub(super) async fn lock_for_failure_cleanup(
        self,
        db: &mut PgConnection,
        authority: &Authority,
    ) -> Result<bool> {
        let org = self.organization_id;
        match self.drive {
            Drive::Organization => {
                authority.lock_org_exclusive(db, org).await?;
                Ok(true)
            }
            Drive::Workspace(workspace_id) => Ok(super::gc::locked_workspace_deleted(
                db,
                WorkspaceScope {
                    organization_id: org,
                    workspace_id,
                },
            )
            .await?
                == Some(false)),
            Drive::Personal(owner) => Ok(sqlx::query_scalar::<_, bool>(
                "SELECT active AND role <> 'viewer' FROM organization_members
                 WHERE (organization_id, account_id) = ($1, $2) FOR NO KEY UPDATE",
            )
            .bind(org)
            .bind(owner)
            .fetch_optional(db)
            .await?
            .unwrap_or(false)),
        }
    }
}

/// Scope selector from an adapter. `entry_workspace_id` is an authority ceiling for delegated
/// credentials; it does not make Organization or Personal content part of that Workspace.
#[derive(Clone, Copy, Debug)]
pub struct FileRequestScope {
    pub organization_id: Uuid,
    pub scope: SpaceFileScope,
    pub entry_workspace_id: Option<Uuid>,
    pub delivery_id: Option<Uuid>,
}

impl From<WorkspaceScope> for FileRequestScope {
    fn from(scope: WorkspaceScope) -> Self {
        Self {
            organization_id: scope.organization_id,
            scope: SpaceFileScope::Workspace,
            entry_workspace_id: Some(scope.workspace_id),
            delivery_id: None,
        }
    }
}

impl FileRequestScope {
    pub(crate) fn target(self, scope: SpaceFileScope, workspace_id: Option<Uuid>) -> Result<Self> {
        if scope != SpaceFileScope::Workspace && workspace_id.is_some() {
            return Err(FileError::Invalid(
                "target workspace applies only to Workspace files",
            ));
        }
        let target = Self {
            scope,
            entry_workspace_id: workspace_id.or(self.entry_workspace_id),
            ..self
        };
        if scope == SpaceFileScope::Workspace {
            target.entry()?;
        }
        Ok(target)
    }

    pub(crate) fn entry(self) -> Result<WorkspaceScope> {
        Ok(WorkspaceScope {
            organization_id: self.organization_id,
            workspace_id: self
                .entry_workspace_id
                .ok_or(FileError::Invalid("workspace entry required"))?,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct FileIdentity {
    pub namespace: FileNamespace,
    pub account: Option<Uuid>,
    pub actor: FileActor,
    agent: Option<AgentAuthority>,
}

impl FileIdentity {
    pub(super) fn managed(scope: WorkspaceScope, agent: Uuid) -> Self {
        Self {
            namespace: scope.into(),
            account: None,
            actor: FileActor::Agent(agent),
            agent: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileClaim {
    pub workspace_id: Uuid,
    pub delivery_id: Uuid,
    pub generation: Uuid,
}

pub(crate) async fn managed_read_namespace(
    tx: &mut Transaction<'_, Postgres>,
    caller: &ManagedToolCaller,
    workspace_id: Uuid,
    scope: SpaceFileScope,
    delivery_id: Option<Uuid>,
) -> Result<(FileNamespace, Uuid)> {
    let workspace = caller.scope();
    if workspace.workspace_id != workspace_id
        || delivery_id.is_some_and(|id| id != caller.delivery_id())
        || scope == SpaceFileScope::Personal
    {
        return Err(FileError::NotFound);
    }
    let access = caller
        .authorize_in(tx, workspace, WorkspaceAction::FileRead)
        .await?;
    let namespace = if scope == SpaceFileScope::Organization {
        let active: bool = sqlx::query_scalar(
            "SELECT status='active' FROM workspaces WHERE (organization_id,id)=($1,$2)",
        )
        .bind(workspace.organization_id)
        .bind(workspace.workspace_id)
        .fetch_one(&mut **tx)
        .await?;
        if !active {
            return Err(FileError::NotFound);
        }
        FileNamespace {
            organization_id: workspace.organization_id,
            drive: Drive::Organization,
        }
    } else {
        workspace.into()
    };
    Ok((namespace, access.agent))
}

impl FileCaller<'_> {
    pub(super) async fn identify(
        self,
        authority: &Authority,
        tx: &mut Transaction<'_, Postgres>,
        request: FileRequestScope,
        write: bool,
    ) -> Result<FileIdentity> {
        let action = if write {
            WorkspaceAction::FileWrite
        } else {
            WorkspaceAction::FileRead
        };
        let mut agent = None;
        let account = match self {
            Self::Agent(auth, bearer) => {
                if write && request.scope == SpaceFileScope::Organization {
                    return Err(AuthorityError::Denied.into());
                }
                let entry = request.entry()?;
                let identity = auth.agent_identity(tx, bearer, entry, action).await?;
                if request.scope == SpaceFileScope::Organization {
                    // A frozen Workspace allows historical reads of its own files, but is not an
                    // active entry for an Agent to reach Organization files.
                    let active: bool = sqlx::query_scalar("SELECT status = 'active' FROM workspaces WHERE (organization_id,id)=($1,$2)")
                        .bind(entry.organization_id).bind(entry.workspace_id).fetch_one(&mut **tx).await?;
                    if !active {
                        return Err(AuthorityError::Denied.into());
                    }
                }
                agent = Some(identity);
                identity.owner_account_id
            }
            Self::Delegated(auth, bearer, surface) => {
                auth.delegated_identity(tx, bearer, surface, request.entry()?, action)
                    .await?
                    .account_id
            }
            Self::Session(auth, session) => auth.recheck_caller(tx, session).await?.account_id,
            Self::Human(caller) => caller.account_id,
            Self::Managed(_) => return Err(AuthorityError::Denied.into()),
        };
        let human = HumanCaller {
            account_id: account,
        };
        let authorizer = authority.authorizer();
        let drive = match request.scope {
            SpaceFileScope::Workspace => {
                let scope = request.entry()?;
                if matches!(self, Self::Human(_) | Self::Session(..)) {
                    authorizer.workspace(tx, human, scope, action).await?;
                }
                Drive::Workspace(scope.workspace_id)
            }
            SpaceFileScope::Organization => {
                authorizer
                    .organization(
                        tx,
                        human,
                        request.organization_id,
                        if write {
                            OrgAction::WriteFiles
                        } else {
                            OrgAction::Discover
                        },
                    )
                    .await?;
                Drive::Organization
            }
            SpaceFileScope::Personal => {
                authorizer
                    .organization(
                        tx,
                        human,
                        request.organization_id,
                        OrgAction::UsePersonalFiles,
                    )
                    .await?;
                Drive::Personal(account)
            }
        };
        Ok(FileIdentity {
            namespace: FileNamespace {
                organization_id: request.organization_id,
                drive,
            },
            account: Some(account),
            actor: agent.map_or(FileActor::Account(account), |value| {
                FileActor::Agent(value.principal_id)
            }),
            agent,
        })
    }

    /// Check the same claim used by Personal Memory, on this operation's existing transaction.
    pub(super) async fn file_claim(
        self,
        tx: &mut Transaction<'_, Postgres>,
        request: FileRequestScope,
        identity: FileIdentity,
    ) -> Result<Option<FileClaim>> {
        let (Self::Agent(auth, _), Some(agent), Drive::Personal(_)) =
            (self, identity.agent, identity.namespace.drive)
        else {
            return Ok(None);
        };
        let entry = request.entry()?;
        let delivery_id = request.delivery_id.ok_or(AuthorityError::Denied)?;
        let generation =
            crate::dispatch::context::personal_file_claim(auth, tx, entry, agent, delivery_id)
                .await
                .map_err(|error| match error {
                    crate::dispatch::DeliveryError::Database(error) => FileError::Database(error),
                    crate::dispatch::DeliveryError::Authority(error) => FileError::Authority(error),
                    crate::dispatch::DeliveryError::Credential(error) => FileError::Auth(error),
                    _ => AuthorityError::Denied.into(),
                })?
                .ok_or(AuthorityError::Denied)?;
        Ok(Some(FileClaim {
            workspace_id: entry.workspace_id,
            delivery_id,
            generation,
        }))
    }
}
