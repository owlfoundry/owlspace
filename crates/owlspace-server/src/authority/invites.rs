use owlspace_types::{TenancyMode, administration as dto};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Authority, AuthorityError, AuthorizedHuman, HumanCaller, InviteScope, OrgAction, OrgRole,
    Result, WorkspaceAction, WorkspaceRole, WorkspaceScope, active_account, check_seat,
    lock_accounts, lock_workspace,
    membership::{
        kick_workspace_browser, org_role, put_org_member, put_workspace_member, workspace_member,
    },
    records::{AuditOutcome, Idempotency, audit},
};

/// Viewer invites may omit either bound; billable role invites require both.
#[derive(Clone, Copy, Debug)]
pub struct InviteBounds {
    pub max_uses: Option<i32>,
    pub expires_at: Option<OffsetDateTime>,
}

/// Input to invite minting. `WorkspaceRole` contains precisely the three invitable roles.
#[derive(Clone, Copy, Debug)]
pub struct InviteMint<'a> {
    pub scope: InviteScope,
    pub role: WorkspaceRole,
    pub bounds: InviteBounds,
    pub idempotency_key: &'a str,
}

/// Invite result. Reveal the token only after committing the initial successful mint.
pub struct MintedInvite {
    pub id: Uuid,
    pub token: Option<String>,
}

/// Redemption outcome. `applied` is false when the caller already has the granted authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InviteRedemption {
    pub id: Uuid,
    pub scope: InviteScope,
    pub applied: bool,
    pub added_billable_seat: bool,
}

#[derive(sqlx::FromRow)]
struct Invite {
    organization_id: Uuid,
    workspace_id: Option<Uuid>,
    role: WorkspaceRole,
}

impl Invite {
    fn scope(&self) -> InviteScope {
        self.workspace_id.map_or(
            InviteScope::Organization(self.organization_id),
            |workspace_id| {
                InviteScope::Workspace(WorkspaceScope {
                    organization_id: self.organization_id,
                    workspace_id,
                })
            },
        )
    }
}

#[derive(sqlx::FromRow)]
struct InviteSummaryRow {
    id: Uuid,
    role: WorkspaceRole,
    max_uses: Option<i32>,
    uses_count: i32,
    expires_at: Option<OffsetDateTime>,
}

macro_rules! usable_invite {
    () => {
        "i.revoked_at IS NULL AND (i.expires_at IS NULL OR i.expires_at > statement_timestamp())
         AND (i.max_uses IS NULL OR i.uses_count < i.max_uses)"
    };
}

fn invite_verifier(token: &str) -> Result<[u8; 32]> {
    let mut secret = [0_u8; 32];
    hex::decode_to_slice(token, &mut secret).map_err(|_| AuthorityError::InvalidInvite)?;
    Ok(Sha256::digest(secret).into())
}

impl Authority {
    /// Mint a scoped invite and record an idempotent public result, with no persisted plaintext.
    ///
    /// # Errors
    /// Rejects invalid bounds, insufficient authority, suspension, or key conflict.
    pub async fn mint_invite(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        input: InviteMint<'_>,
    ) -> Result<MintedInvite> {
        let (org, workspace) = input.scope.ids();
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org_exclusive(tx, org).await?;
        let actor = self
            .invite_actor(tx, caller, input.scope, input.role)
            .await?;
        let record = Idempotency {
            scope: input.scope,
            actor,
            operation: "invite.mint",
            key: input.idempotency_key,
            hash: request_hash(input),
        };
        if let Some(id) = record.replay(tx).await? {
            return Ok(MintedInvite { id, token: None });
        }
        validate_bounds(tx, input.role, input.bounds).await?;
        self.quota.check_write_access(tx, org).await?;
        if let InviteScope::Workspace(scope) = input.scope {
            lock_workspace(tx, scope).await?;
            self.invite_actor(tx, caller, input.scope, input.role)
                .await?;
        }
        let mut secret = [0_u8; 32];
        getrandom::fill(&mut secret).map_err(|_| AuthorityError::Entropy)?;
        let token = hex::encode(secret);
        let verifier = Sha256::digest(secret);
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO invites (organization_id, workspace_id, id, verifier, role, max_uses, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7)")
            .bind(org).bind(workspace).bind(id).bind(verifier.as_slice()).bind(input.role)
            .bind(input.bounds.max_uses).bind(input.bounds.expires_at).execute(&mut **tx).await?;
        record.record(tx, id).await?;
        audit(
            tx,
            input.scope,
            actor,
            id,
            AuditOutcome::InviteMinted(input.role),
        )
        .await?;
        Ok(MintedInvite {
            id,
            token: Some(token),
        })
    }

    /// Revoke a scoped invite without retaining or needing its plaintext token.
    ///
    /// # Errors
    /// Rejects insufficient authority, wrong scope, or database failure.
    pub async fn revoke_invite(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: InviteScope,
        invite: Uuid,
    ) -> Result<()> {
        let (org, workspace) = scope.ids();
        lock_accounts(tx, &[caller.account_id]).await?;
        self.lock_org_exclusive(tx, org).await?;
        if let InviteScope::Workspace(scope) = scope {
            lock_workspace(tx, scope).await?;
        }
        let actor = self.manage_invites(tx, caller, scope).await?;
        let changed = sqlx::query("UPDATE invites SET revoked_at = clock_timestamp() WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND id = $3 AND revoked_at IS NULL")
            .bind(org).bind(workspace).bind(invite).execute(&mut **tx).await?;
        if changed.rows_affected() != 0 {
            audit(tx, scope, actor, invite, AuditOutcome::InviteRevoked).await?;
        }
        Ok(())
    }

    async fn manage_invites(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: InviteScope,
    ) -> Result<AuthorizedHuman> {
        match scope {
            InviteScope::Organization(org) => {
                self.authorizer()
                    .organization(tx, caller, org, OrgAction::RevokeInvite)
                    .await
            }
            InviteScope::Workspace(scope) => {
                self.authorizer()
                    .workspace(tx, caller, scope, WorkspaceAction::RevokeInvite)
                    .await
            }
        }
    }

    pub(crate) async fn list_invites(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: InviteScope,
    ) -> Result<Vec<dto::InviteSummary>> {
        self.manage_invites(tx, caller, scope).await?;
        let (org, workspace) = scope.ids();
        let rows: Vec<InviteSummaryRow> = sqlx::query_as(concat!(
            "SELECT i.id, i.role, i.max_uses, i.uses_count, i.expires_at FROM invites i
             WHERE i.organization_id = $1 AND i.workspace_id IS NOT DISTINCT FROM $2 AND ",
            usable_invite!(),
            " ORDER BY i.expires_at NULLS LAST, i.id",
        ))
        .bind(org)
        .bind(workspace)
        .fetch_all(&mut **tx)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| dto::InviteSummary {
                invite_id: row.id,
                role: row.role.into(),
                max_uses: row.max_uses,
                uses_count: row.uses_count,
                expires_at: row.expires_at,
            })
            .collect())
    }

    pub(crate) async fn inspect_invite(
        &self,
        db: &mut PgConnection,
        token: &str,
    ) -> Result<Option<(String, Option<String>, WorkspaceRole)>> {
        let Ok(verifier) = invite_verifier(token) else {
            return Ok(None);
        };
        Ok(sqlx::query_as(concat!(
            "SELECT o.name, w.name, i.role FROM invites i
             JOIN organizations o ON o.id = i.organization_id
             LEFT JOIN workspaces w ON (w.organization_id, w.id) = (i.organization_id, i.workspace_id)
             WHERE i.verifier = $1 AND (o.kind = 'fixed') = $2 AND (i.workspace_id IS NULL OR w.status = 'active') AND ",
            usable_invite!(),
        )).bind(verifier.as_slice()).bind(self.tenancy == TenancyMode::SingleOrganization).fetch_optional(db).await?)
    }

    /// Redeem an invite for an authenticated account. A new account can be provisioned on the same transaction.
    /// A billable Workspace invite upgrades an Organization viewer to member under the seat limit.
    ///
    /// # Errors
    /// Rejects inactive accounts, invalid invites, suspension, or lack of a billable seat.
    pub async fn redeem_invite(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        token: &str,
    ) -> Result<InviteRedemption> {
        let (redemption, _) = self.redeem_invite_with_presence(tx, caller, token).await?;
        Ok(redemption)
    }

    /// Redeem an invitation and return presence changes alongside the redemption.
    ///
    /// # Errors
    /// Rejects invalid invites or a failed authority or database check.
    pub async fn redeem_invite_with_presence(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        token: &str,
    ) -> Result<(InviteRedemption, super::PresenceChanges)> {
        let verifier = invite_verifier(token)?;
        // The verifier is a global lookup key. After resolving the scope, every check and write is scoped.
        let invite: Invite = sqlx::query_as(
            "SELECT organization_id, workspace_id, role FROM invites WHERE verifier = $1",
        )
        .bind(verifier.as_slice())
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(AuthorityError::InvalidInvite)?;
        let account = caller.account_id;
        let org = invite.organization_id;
        lock_accounts(tx, &[account]).await?;
        active_account(tx, account).await?;
        self.lock_org_exclusive(tx, org).await?;
        let planned = org_role(tx, org, account).await?;
        let scope = invite.scope();
        // The Organization lock fences membership and lifecycle changes while planning admission.
        if let InviteScope::Workspace(scope) = scope {
            let active: bool = sqlx::query_scalar(
                "SELECT status = 'active' FROM workspaces WHERE organization_id = $1 AND id = $2",
            )
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .fetch_one(&mut **tx)
            .await?;
            if !active {
                return Err(AuthorityError::InvalidInvite);
            }
        }
        let id = valid_invite(tx, scope, verifier.as_slice()).await?;
        let org_grant = match scope {
            InviteScope::Organization(_) => as_org_role(invite.role),
            InviteScope::Workspace(_) if invite.role == WorkspaceRole::Viewer => OrgRole::Viewer,
            InviteScope::Workspace(_) => OrgRole::Member,
        };
        let added_billable_seat =
            org_grant > OrgRole::Viewer && planned.is_none_or(|role| role == OrgRole::Viewer);
        let redemption = InviteRedemption {
            id,
            scope,
            applied: true,
            added_billable_seat,
        };
        let already_granted = match scope {
            InviteScope::Organization(_) => planned.is_some_and(|current| current >= org_grant),
            InviteScope::Workspace(scope) => {
                planned.is_some_and(|current| current >= org_grant)
                    && workspace_member(tx, scope, account)
                        .await?
                        .is_some_and(|(current, _)| current >= invite.role)
            }
        };
        if already_granted {
            return Ok((
                InviteRedemption {
                    applied: false,
                    ..redemption
                },
                super::PresenceChanges::default(),
            ));
        }
        self.quota.check_write_access(tx, org).await?;
        if added_billable_seat {
            let limits = self.quota.limits(tx, org).await?;
            check_seat(tx, org, &limits).await?;
        }
        if let InviteScope::Workspace(scope) = scope {
            lock_workspace(tx, scope).await?;
        }
        consume_invite(tx, scope, id).await?;
        let role = planned.map_or(org_grant, |current| current.max(org_grant));
        if planned != Some(role) {
            put_org_member(tx, org, account, role).await?;
        }
        let mut actor = AuthorizedHuman::organization(account, role);
        let changes = if let InviteScope::Workspace(scope) = scope {
            actor.principal_id = Some(put_workspace_member(tx, scope, account, invite.role).await?);
            // A new local Member replaces the tagged account's routing identity.
            kick_workspace_browser(tx, scope, account).await?
        } else {
            super::PresenceChanges::default()
        };
        audit(
            tx,
            scope,
            actor,
            id,
            AuditOutcome::InviteRedeemed(invite.role),
        )
        .await?;
        Ok((redemption, changes))
    }

    async fn invite_actor(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: HumanCaller,
        scope: InviteScope,
        role: WorkspaceRole,
    ) -> Result<AuthorizedHuman> {
        match scope {
            InviteScope::Organization(org) => {
                self.authorizer()
                    .organization(tx, caller, org, OrgAction::MintInvite(role))
                    .await
            }
            InviteScope::Workspace(scope) => {
                self.authorizer()
                    .workspace(tx, caller, scope, WorkspaceAction::MintInvite(role))
                    .await
            }
        }
    }
}

const fn as_org_role(role: WorkspaceRole) -> OrgRole {
    match role {
        WorkspaceRole::Viewer => OrgRole::Viewer,
        WorkspaceRole::Member => OrgRole::Member,
        WorkspaceRole::Admin => OrgRole::Admin,
    }
}

async fn valid_invite(db: &mut PgConnection, scope: InviteScope, verifier: &[u8]) -> Result<Uuid> {
    let (org, workspace) = scope.ids();
    sqlx::query_scalar("SELECT id FROM invites WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND verifier = $3 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > clock_timestamp())")
        .bind(org).bind(workspace).bind(verifier).fetch_optional(db).await?.ok_or(AuthorityError::InvalidInvite)
}

async fn consume_invite(db: &mut PgConnection, scope: InviteScope, id: Uuid) -> Result<()> {
    let (org, workspace) = scope.ids();
    let changed = sqlx::query(
        "UPDATE invites SET uses_count = uses_count + 1 WHERE organization_id = $1 AND workspace_id IS NOT DISTINCT FROM $2 AND id = $3
         AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > clock_timestamp()) AND (max_uses IS NULL OR uses_count < max_uses)",
    ).bind(org).bind(workspace).bind(id).execute(db).await?;
    if changed.rows_affected() != 1 {
        return Err(AuthorityError::InvalidInvite);
    }
    Ok(())
}

async fn validate_bounds(
    db: &mut PgConnection,
    role: WorkspaceRole,
    bounds: InviteBounds,
) -> Result<()> {
    if bounds.max_uses.is_some_and(|max| max <= 0)
        || (role != WorkspaceRole::Viewer
            && (bounds.max_uses.is_none() || bounds.expires_at.is_none()))
    {
        return Err(AuthorityError::Invalid(
            "billable invites require positive max_uses and expires_at",
        ));
    }
    if let Some(expiration) = bounds.expires_at {
        let future: bool = sqlx::query_scalar("SELECT $1 > clock_timestamp()")
            .bind(expiration)
            .fetch_one(db)
            .await?;
        if !future {
            return Err(AuthorityError::Invalid(
                "invite expiration must be in the future",
            ));
        }
    }
    Ok(())
}

fn request_hash(input: InviteMint<'_>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update([match input.role {
        WorkspaceRole::Viewer => 0,
        WorkspaceRole::Member => 1,
        WorkspaceRole::Admin => 2,
    }]);
    hash.update([u8::from(input.bounds.max_uses.is_some())]);
    hash.update(input.bounds.max_uses.unwrap_or_default().to_be_bytes());
    match input.bounds.expires_at {
        Some(expiration) => {
            hash.update([1]);
            hash.update(expiration.unix_timestamp_nanos().to_be_bytes());
        }
        None => hash.update([0]),
    }
    hash.finalize().into()
}
