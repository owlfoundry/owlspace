use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{
    AuthorityError, AuthorizedHuman, GroupRole, InviteScope, OrgRole, ResourceAccess, Result,
    Visibility, WorkspaceRole,
};

/// Only report committed, non-secret outcomes. No raw input or invite verifier reaches this type.
#[derive(Clone, Copy)]
pub(super) enum AuditOutcome {
    OrganizationCreated,
    OrganizationMemberSet(OrgRole),
    OrganizationMemberRemoved,
    WorkspaceCreated,
    WorkspaceArchived,
    WorkspaceDeleted,
    WorkspaceMemberSet(WorkspaceRole),
    WorkspaceMemberRemoved,
    WorkspaceVisibilitySet(Visibility),
    GroupCreated,
    GroupMemberAdded(Uuid),
    GroupMemberRemoved(Uuid),
    GroupRoleGrantSet(GroupRole),
    GroupRoleGrantCleared,
    GroupResourceGrantSet(ResourceAccess),
    GroupResourceGrantCleared,
    InviteMinted(WorkspaceRole),
    InviteRevoked,
    InviteRedeemed(WorkspaceRole),
}

impl AuditOutcome {
    fn record(self) -> (&'static str, Option<Value>) {
        match self {
            Self::OrganizationCreated => ("organization.create", None),
            Self::OrganizationMemberSet(role) => {
                ("organization.member.set", Some(json!({"role": role})))
            }
            Self::OrganizationMemberRemoved => ("organization.member.remove", None),
            Self::WorkspaceCreated => ("workspace.create", None),
            Self::WorkspaceArchived => ("workspace.archive", None),
            Self::WorkspaceDeleted => ("workspace.delete", None),
            Self::WorkspaceMemberSet(role) => ("workspace.member.set", Some(json!({"role": role}))),
            Self::WorkspaceMemberRemoved => ("workspace.member.remove", None),
            Self::WorkspaceVisibilitySet(visibility) => (
                "workspace.visibility.set",
                Some(json!({"visibility": visibility})),
            ),
            Self::GroupCreated => ("group.create", None),
            Self::GroupMemberAdded(principal) => (
                "group.member.add",
                Some(json!({"principal_id": principal.to_string()})),
            ),
            Self::GroupMemberRemoved(principal) => (
                "group.member.remove",
                Some(json!({"principal_id": principal.to_string()})),
            ),
            Self::GroupRoleGrantSet(role) => ("group.role_grant.set", Some(json!({"role": role}))),
            Self::GroupRoleGrantCleared => ("group.role_grant.clear", None),
            Self::GroupResourceGrantSet(access) => {
                ("group.resource_grant.set", Some(json!({"access": access})))
            }
            Self::GroupResourceGrantCleared => ("group.resource_grant.clear", None),
            Self::InviteMinted(role) => ("invite.mint", Some(json!({"role": role}))),
            Self::InviteRevoked => ("invite.revoke", None),
            Self::InviteRedeemed(role) => ("invite.redeem", Some(json!({"role": role}))),
        }
    }
}

pub(super) async fn audit(
    db: &mut PgConnection,
    scope: InviteScope,
    actor: AuthorizedHuman,
    target: Uuid,
    outcome: AuditOutcome,
) -> Result<()> {
    let (org, workspace) = scope.ids();
    let (operation, details) = outcome.record();
    sqlx::query(
        "INSERT INTO audit_events (id, organization_id, workspace_id, actor_account_id, actor_principal_id, operation, target_id, details)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    ).bind(Uuid::new_v4()).bind(org).bind(workspace).bind(workspace.is_none().then_some(actor.account_id)).bind(actor.principal_id).bind(operation).bind(target).bind(details)
        .execute(db).await?;
    Ok(())
}

/// The governing Organization or Workspace lock serializes lookup and insertion.
pub(super) struct Idempotency<'a> {
    pub scope: InviteScope,
    pub actor: AuthorizedHuman,
    pub operation: &'static str,
    pub key: &'a str,
    pub hash: [u8; 32],
}

impl Idempotency<'_> {
    pub async fn replay(&self, db: &mut PgConnection) -> Result<Option<Uuid>> {
        if !(1..=255).contains(&self.key.len()) {
            return Err(AuthorityError::Invalid("invalid idempotency key length"));
        }
        let existing: Option<(Uuid, Vec<u8>)> = match self.scope {
            InviteScope::Organization(org) => {
                sqlx::query_as(
                    "SELECT result_id, request_hash FROM idempotency_records
                 WHERE organization_id = $1 AND workspace_id IS NULL AND actor_account_id = $2
                   AND actor_principal_id IS NULL AND operation = $3 AND key = $4
                   AND expires_at > clock_timestamp()",
                )
                .bind(org)
                .bind(self.actor.account_id)
                .bind(self.operation)
                .bind(self.key)
                .fetch_optional(db)
                .await?
            }
            InviteScope::Workspace(scope) => {
                sqlx::query_as(
                    "SELECT result_id, request_hash FROM idempotency_records
                 WHERE organization_id = $1 AND workspace_id = $2 AND actor_account_id IS NULL
                   AND actor_principal_id = $3 AND operation = $4 AND key = $5
                   AND expires_at > clock_timestamp()",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(self.actor.principal_id)
                .bind(self.operation)
                .bind(self.key)
                .fetch_optional(db)
                .await?
            }
        };
        match existing {
            Some((id, hash)) if hash == self.hash => Ok(Some(id)),
            Some(_) => Err(AuthorityError::IdempotencyConflict),
            None => Ok(None),
        }
    }

    pub async fn record(&self, db: &mut PgConnection, result: Uuid) -> Result<()> {
        let (org, workspace) = self.scope.ids();
        sqlx::query(
            "INSERT INTO idempotency_records (organization_id, workspace_id, actor_account_id, actor_principal_id,
                                             operation, key, request_hash, result_id, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, clock_timestamp() + interval '24 hours')
             ON CONFLICT (organization_id, workspace_id, actor_account_id, actor_principal_id, operation, key)
             DO UPDATE SET request_hash = EXCLUDED.request_hash, result_id = EXCLUDED.result_id, expires_at = EXCLUDED.expires_at",
        ).bind(org).bind(workspace).bind(workspace.is_none().then_some(self.actor.account_id)).bind(self.actor.principal_id).bind(self.operation).bind(self.key)
            .bind(self.hash.as_slice()).bind(result).execute(db).await?;
        Ok(())
    }
}
