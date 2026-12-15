use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{
    AuthorityError, AuthorizedHuman, DefaultAccess, InviteScope, OrgRole, Result, WorkspaceRole,
};

/// Only report committed, non-secret outcomes. No raw input or invite verifier reaches this type.
#[derive(Clone, Copy)]
pub(crate) enum AuditOutcome<'a> {
    Automation {
        operation: &'static str,
        revision: i64,
        changed_fields: &'a [&'static str],
    },
    ScheduleCircuitPause {
        revision: i64,
        cause_run_id: Uuid,
    },
    Fleet(&'static str),
    ConnectorCall {
        scope: &'static str,
        slug: &'a str,
        tool: &'a str,
        outcome: &'static str,
        duration_ms: u64,
    },
    OrganizationCreated,
    OrganizationRenamed,
    OrganizationMemberSet(OrgRole),
    OrganizationMemberRemoved,
    WorkspaceCreated,
    WorkspaceArchived,
    WorkspaceReopened,
    WorkspaceRenamed,
    WorkspaceDeleted,
    WorkspaceMemberSet(WorkspaceRole),
    WorkspaceMemberRemoved,
    WorkspaceDefaultAccessSet(DefaultAccess),
    GroupCreated,
    GroupRenamed,
    GroupDeleted,
    GroupMemberAdded(Uuid),
    GroupMemberRemoved(Uuid),
    InviteMinted(WorkspaceRole),
    InviteRevoked,
    InviteRedeemed(WorkspaceRole),
}

impl AuditOutcome<'_> {
    fn record(self, kind: &'static str) -> (&'static str, Option<Value>) {
        match self {
            Self::Automation {
                operation,
                revision,
                changed_fields,
            } => (
                operation,
                Some(json!({
                    "principal_kind": kind, "revision": revision, "changed_fields": changed_fields,
                })),
            ),
            Self::ScheduleCircuitPause {
                revision,
                cause_run_id,
            } => (
                "schedule.circuit_pause",
                Some(json!({
                    "principal_kind": kind, "revision": revision, "changed_fields": ["state", "next_run_at"],
                    "cause_run_id": cause_run_id,
                })),
            ),
            Self::Fleet(operation) => (operation, None),
            Self::ConnectorCall {
                scope,
                slug,
                tool,
                outcome,
                duration_ms,
            } => (
                "connector.call",
                Some(
                    json!({"principal_kind": kind, "scope": scope, "slug": slug, "tool": tool, "outcome": outcome, "duration_ms": duration_ms}),
                ),
            ),
            Self::OrganizationCreated => ("organization.create", None),
            Self::OrganizationRenamed => ("organization.rename", None),
            Self::OrganizationMemberSet(role) => {
                ("organization.member.set", Some(json!({"role": role})))
            }
            Self::OrganizationMemberRemoved => ("organization.member.remove", None),
            Self::WorkspaceCreated => ("workspace.create", None),
            Self::WorkspaceArchived => ("workspace.archive", None),
            Self::WorkspaceReopened => ("workspace.reopen", None),
            Self::WorkspaceRenamed => ("workspace.rename", None),
            Self::WorkspaceDeleted => ("workspace.delete", None),
            Self::WorkspaceMemberSet(role) => ("workspace.member.set", Some(json!({"role": role}))),
            Self::WorkspaceMemberRemoved => ("workspace.member.remove", None),
            Self::WorkspaceDefaultAccessSet(default_access) => (
                "workspace.default_access.set",
                Some(json!({"default_access": default_access})),
            ),
            Self::GroupCreated => ("group.create", None),
            Self::GroupRenamed => ("group.rename", None),
            Self::GroupDeleted => ("group.delete", None),
            Self::GroupMemberAdded(principal) => (
                "group.member.add",
                Some(json!({"principal_id": principal.to_string()})),
            ),
            Self::GroupMemberRemoved(principal) => (
                "group.member.remove",
                Some(json!({"principal_id": principal.to_string()})),
            ),
            Self::InviteMinted(role) => ("invite.mint", Some(json!({"role": role}))),
            Self::InviteRevoked => ("invite.revoke", None),
            Self::InviteRedeemed(role) => ("invite.redeem", Some(json!({"role": role}))),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum AuditActor {
    Human(AuthorizedHuman),
    Agent(Uuid),
    System,
}

impl From<AuthorizedHuman> for AuditActor {
    fn from(human: AuthorizedHuman) -> Self {
        Self::Human(human)
    }
}

impl AuditActor {
    pub(crate) fn ids(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Human(human) => (
                human.principal_id.is_none().then_some(human.account_id),
                human.principal_id,
            ),
            Self::Agent(principal) => (None, Some(principal)),
            Self::System => (None, None),
        }
    }

    pub(crate) const fn kind(self) -> &'static str {
        match self {
            Self::Human(_) => "member",
            Self::Agent(_) => "agent",
            Self::System => "system",
        }
    }
}

pub(crate) async fn audit(
    db: &mut PgConnection,
    scope: InviteScope,
    actor: impl Into<AuditActor>,
    target: Uuid,
    outcome: AuditOutcome<'_>,
) -> Result<Uuid> {
    let id = Uuid::new_v4();
    let (org, workspace) = scope.ids();
    let actor = actor.into();
    let (account, principal) = actor.ids();
    let (operation, details) = outcome.record(actor.kind());
    sqlx::query(
        "INSERT INTO audit_events (id, organization_id, workspace_id, actor_account_id, actor_principal_id, operation, target_id, details)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    ).bind(id).bind(org).bind(workspace).bind(account).bind(principal).bind(operation).bind(target).bind(details)
        .execute(db).await?;
    Ok(id)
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
                // A human keeps the same retry namespace when acquiring or losing a local
                // membership. Check the account and its durable principal as separate index probes.
                sqlx::query_as(
                    "SELECT result_id, request_hash FROM idempotency_records
                     WHERE organization_id = $1 AND workspace_id = $2 AND actor_account_id = $3
                       AND actor_principal_id IS NULL AND operation = $5 AND key = $6
                       AND expires_at > clock_timestamp()
                     UNION ALL
                     SELECT result_id, request_hash FROM idempotency_records
                     WHERE organization_id = $1 AND workspace_id = $2 AND actor_account_id IS NULL
                       AND actor_principal_id = COALESCE($4, (
                           SELECT p.id FROM members m
                           JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
                           WHERE m.organization_id = $1 AND m.workspace_id = $2 AND m.account_id = $3 AND p.kind = 'member'
                       )) AND operation = $5 AND key = $6 AND expires_at > clock_timestamp()",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(self.actor.account_id)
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
        ).bind(org).bind(workspace).bind(self.actor.principal_id.is_none().then_some(self.actor.account_id)).bind(self.actor.principal_id).bind(self.operation).bind(self.key)
            .bind(self.hash.as_slice()).bind(result).execute(db).await?;
        Ok(())
    }
}
