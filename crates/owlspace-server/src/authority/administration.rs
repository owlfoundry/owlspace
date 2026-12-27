//! Read projections for Browser administration and Organization metadata edits.

type WorkspaceMembershipRow = (Uuid, Uuid, String, WorkspaceRole, Option<Vec<u8>>);

use std::collections::BTreeMap;

use owlspace_types::{TenancyMode, administration as dto};
use sqlx::{Postgres, Transaction, types::Json};
use uuid::Uuid;

use super::{
    Authority, HumanCaller, InviteScope, OrgAction, OrgRole, PresenceChanges, Result,
    WorkspaceAction, WorkspaceAdmission, WorkspaceRole, WorkspaceScope, lock_accounts, name,
    records::{AuditOutcome, audit},
    workspace_authority_sql,
};

#[derive(sqlx::FromRow)]
struct SessionWorkspaceRow {
    organization_id: Uuid,
    workspace_id: Uuid,
    name: String,
    is_default: bool,
    #[sqlx(flatten)]
    admission: WorkspaceAdmission,
}

#[derive(sqlx::FromRow)]
struct GroupRow {
    group_id: Uuid,
    name: String,
    principal_ids: Vec<Uuid>,
    machine_grants: Json<Vec<dto::GroupMachineGrant>>,
}

impl Authority {
    pub(crate) async fn session_organizations(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        account: Uuid,
    ) -> Result<Vec<dto::SessionOrganization>> {
        let fixed = self.tenancy == TenancyMode::SingleOrganization;
        let organizations: Vec<(Uuid, String, OrgRole)> = sqlx::query_as(
            "SELECT o.id, o.name, om.role FROM organizations o
             JOIN organization_members om ON om.organization_id = o.id
             JOIN accounts a ON a.id = om.account_id
             WHERE a.id = $1 AND a.status = 'active' AND om.active AND (o.kind = 'fixed') = $2
             ORDER BY o.name, o.id",
        )
        .bind(account)
        .bind(fixed)
        .fetch_all(&mut **tx)
        .await?;
        let rows: Vec<SessionWorkspaceRow> = sqlx::query_as(workspace_authority_sql!(@select "$1", "$2",
            ", w.organization_id, w.id AS workspace_id, w.name, w.id = o.default_workspace_id AS is_default",
            " ORDER BY is_default DESC, w.name, w.id"))
            .bind(account)
            .bind(fixed)
            .fetch_all(&mut **tx)
            .await?;
        let mut scopes = BTreeMap::<_, Vec<_>>::new();
        for row in rows {
            if row
                .admission
                .authorize(account, WorkspaceAction::Read)
                .is_err()
            {
                continue;
            }
            scopes
                .entry(row.organization_id)
                .or_default()
                .push(dto::SessionWorkspace {
                    workspace_id: row.workspace_id,
                    name: row.name,
                    effective_role: row.admission.effective_role().into(),
                    default_access: row.admission.default_access.into(),
                    lifecycle: if row.admission.active {
                        dto::WorkspaceStatus::Active
                    } else {
                        dto::WorkspaceStatus::Archived
                    },
                    is_default: row.is_default,
                });
        }
        let mut result = Vec::with_capacity(organizations.len());
        for (organization_id, name, role) in organizations {
            let suspended = self.organization_suspended(tx, organization_id).await?;
            result.push(dto::SessionOrganization {
                organization_id,
                name,
                kind: if fixed {
                    dto::OrganizationKind::Fixed
                } else {
                    dto::OrganizationKind::Team
                },
                role: role.into(),
                suspended,
                workspaces: scopes.remove(&organization_id).unwrap_or_default(),
            });
        }
        Ok(result)
    }

    pub(crate) async fn set_display_name(
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        display_name: &str,
    ) -> Result<()> {
        sqlx::query("UPDATE accounts SET display_name = $2 WHERE id = $1")
            .bind(caller.account_id)
            .bind(name(display_name)?)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    pub(crate) async fn rename_organization(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
        new_name: &str,
    ) -> Result<PresenceChanges> {
        let new_name = name(new_name)?;
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org_exclusive(tx, org).await?;
        let actor = self
            .authorizer()
            .organization(tx, caller, org, OrgAction::ManageWorkspaces)
            .await?;
        self.quota.check_write_access(tx, org).await?;
        let updated =
            sqlx::query("UPDATE organizations SET name = $2 WHERE id = $1 AND name <> $2")
                .bind(org)
                .bind(new_name)
                .execute(&mut **tx)
                .await?;
        if updated.rows_affected() == 0 {
            return Ok(PresenceChanges::default());
        }
        audit(
            tx,
            InviteScope::Organization(org),
            actor,
            org,
            AuditOutcome::OrganizationRenamed,
        )
        .await?;
        self.organization_changes(tx, org).await
    }

    pub(crate) async fn organization_changes(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
    ) -> Result<PresenceChanges> {
        let mut changes = PresenceChanges::default();
        for workspace_id in sqlx::query_scalar(
            "SELECT id FROM workspaces WHERE organization_id = $1 AND status <> 'deleted'",
        )
        .bind(org)
        .fetch_all(&mut **tx)
        .await?
        {
            changes.include(WorkspaceScope {
                organization_id: org,
                workspace_id,
            });
        }
        Ok(changes)
    }

    pub(crate) async fn organization_members(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        org: Uuid,
    ) -> Result<Vec<dto::OrgMembership>> {
        self.authorizer()
            .organization(tx, caller, org, OrgAction::ChangeMembership)
            .await?;
        let rows: Vec<(Uuid, String, OrgRole, Option<Vec<u8>>)> = sqlx::query_as(
            "SELECT a.id, a.display_name, om.role, a.avatar_sha256 FROM organization_members om
             JOIN accounts a ON a.id = om.account_id WHERE om.organization_id = $1 AND om.active
             AND a.status = 'active' ORDER BY a.display_name, a.id",
        )
        .bind(org)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(account_id, display_name, role, avatar_hash)| dto::OrgMembership {
                    avatar_url: crate::auth::avatar::url(account_id, avatar_hash.as_deref()),
                    account_id,
                    display_name,
                    role: role.into(),
                },
            )
            .collect())
    }

    pub(crate) async fn workspace_memberships(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
    ) -> Result<Vec<dto::WorkspaceMembership>> {
        self.authorizer()
            .workspace(tx, caller, scope, WorkspaceAction::ManageMembers)
            .await?;
        let rows: Vec<WorkspaceMembershipRow> = sqlx::query_as(
            "SELECT a.id, p.id, a.display_name, m.role, a.avatar_sha256 FROM members m
             JOIN accounts a ON a.id = m.account_id
             JOIN organization_members om ON (om.organization_id, om.account_id) = (m.organization_id, m.account_id)
             JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (m.organization_id, m.workspace_id, m.id)
             WHERE (m.organization_id, m.workspace_id) = ($1, $2) AND m.active AND om.active AND a.status = 'active'
             ORDER BY a.display_name, a.id",
        ).bind(scope.organization_id).bind(scope.workspace_id).fetch_all(&mut **tx).await?;
        Ok(rows
            .into_iter()
            .map(
                |(account_id, principal_id, display_name, role, avatar_hash)| {
                    dto::WorkspaceMembership {
                        avatar_url: crate::auth::avatar::url(account_id, avatar_hash.as_deref()),
                        account_id,
                        principal_id,
                        display_name,
                        role: role.into(),
                    }
                },
            )
            .collect())
    }

    pub(crate) async fn workspace_groups(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: WorkspaceScope,
    ) -> Result<Vec<dto::WorkspaceGroup>> {
        self.authorizer()
            .workspace(tx, caller, scope, WorkspaceAction::ManagePolicy)
            .await?;
        let rows: Vec<GroupRow> = sqlx::query_as(
            "SELECT g.id AS group_id, g.name,
               ARRAY(SELECT p.principal_id FROM group_principals p
                     WHERE (p.organization_id, p.workspace_id, p.group_id) = (g.organization_id, g.workspace_id, g.id)
                     ORDER BY p.principal_id) AS principal_ids,
               COALESCE((SELECT jsonb_agg(jsonb_build_object('machine_id', m.machine_id, 'automatic', m.automatic) ORDER BY m.machine_id)
                     FROM group_machines m WHERE (m.organization_id, m.workspace_id, m.group_id) = (g.organization_id, g.workspace_id, g.id)), '[]'::jsonb) AS machine_grants
             FROM groups g WHERE (g.organization_id, g.workspace_id) = ($1, $2) ORDER BY g.name, g.id",
        ).bind(scope.organization_id).bind(scope.workspace_id).fetch_all(&mut **tx).await?;
        Ok(rows
            .into_iter()
            .map(|row| dto::WorkspaceGroup {
                group_id: row.group_id,
                name: row.name,
                principal_ids: row.principal_ids,
                machine_grants: row.machine_grants.0,
            })
            .collect())
    }
}
