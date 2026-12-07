mod common;

use common::postgres;
use owlspace_server::{
    CORE_MIGRATOR,
    authority::{
        Authority, AuthorityError, AuthorityFuture, AuthorityLimits, GroupChange, HumanCaller,
        InviteBounds, InviteMint, InviteRedemption, InviteScope, MintedInvite, OrgRole,
        Organization, OrganizationCreated, OrganizationKind, QuotaPolicy, ResourceAccess, StepUp,
        Visibility, WorkspaceAction, WorkspaceLifecycle, WorkspaceRole, WorkspaceScope,
    },
    config::{SecretSource, SecretValue},
    migrations::{self, MigrationError},
};
use owlspace_types::TenancyMode;
use sqlx::{PgConnection, PgPool, migrate::Migrator};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

fn caller(id: Uuid) -> HumanCaller {
    HumanCaller {
        account_id: id,
        step_up: StepUp::Fresh,
    }
}

async fn account(pool: &PgPool) -> Uuid {
    let mut tx = pool.begin().await.unwrap();
    let id = Authority::register_account(
        &mut tx,
        &format!("{}@example.test", Uuid::new_v4()),
        "Human",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn team(authority: &Authority, pool: &PgPool, owner: Uuid) -> WorkspaceScope {
    let mut tx = pool.begin().await.unwrap();
    let result = authority
        .create_organization(&mut tx, caller(owner), "Team", OrganizationKind::Team)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    WorkspaceScope {
        organization_id: result.organization_id,
        workspace_id: result.default_workspace_id,
    }
}

async fn migrated(pool: &PgPool) {
    CORE_MIGRATOR.run(pool).await.unwrap();
}

#[tokio::test]
async fn upgrades_from_deployed_baseline_and_retains_rolling_verify_history() {
    let Some((_container, url, pool)) = postgres().await else {
        return;
    };
    let baseline = CORE_MIGRATOR.iter().next().unwrap().clone();
    let new_version = CORE_MIGRATOR.iter().last().unwrap().version;
    Migrator::with_migrations(vec![baseline.clone()])
        .run(&pool)
        .await
        .unwrap();
    assert!(
        matches!(migrations::verify(&pool).await, Err(MigrationError::MissingVersion(version)) if version == new_version)
    );
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT to_regclass('organizations') IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    migrations::apply(&SecretSource::Inline(SecretValue::new(url)))
        .await
        .unwrap();
    migrations::verify(&pool).await.unwrap();
    let checksum: Vec<u8> =
        sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = $1")
            .bind(baseline.version)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(checksum, baseline.checksum.as_ref());
}

async fn bootstrap(
    pool: &PgPool,
    authority: &Authority,
    owner: Uuid,
) -> Result<Organization, AuthorityError> {
    let mut tx = pool.begin().await.unwrap();
    let result = authority
        .bootstrap_single(&mut tx, owner, "Self-host")
        .await;
    finish(tx, result).await
}

#[tokio::test]
async fn fixed_bootstrap_is_atomic_and_concurrent_replicas_share_the_pin() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    migrations::verify(&pool).await.unwrap();
    let authority = Authority::new(TenancyMode::SingleOrganization);
    let a = account(&pool).await;
    let b = account(&pool).await;
    let (one, two) = tokio::join!(
        bootstrap(&pool, &authority, a),
        bootstrap(&pool, &authority, b)
    );
    let (organization, owner) = match (one, two) {
        (Ok(org), Err(AuthorityError::AlreadyBootstrapped)) => (org, a),
        (Err(AuthorityError::AlreadyBootstrapped), Ok(org)) => (org, b),
        _ => panic!("exactly one single-Organization bootstrap must commit"),
    };
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        authority.fixed_organization(&mut tx).await.unwrap(),
        Some(organization)
    );
    assert!(matches!(
        authority
            .create_organization(&mut tx, caller(owner), "Other", OrganizationKind::Team)
            .await,
        Err(AuthorityError::Tenancy)
    ));
    tx.commit().await.unwrap();
    let row: (Uuid, Uuid, String, String, String, String, String) = sqlx::query_as(
        "SELECT om.account_id, w.id, w.name, g.name, om.role, m.role, p.kind FROM organizations o
         JOIN workspaces w ON (w.organization_id, w.id) = (o.id, o.default_workspace_id)
         JOIN members m ON (m.organization_id, m.workspace_id) = (o.id, w.id)
         JOIN organization_members om ON (om.organization_id, om.account_id) = (o.id, m.account_id)
         JOIN principals p ON (p.organization_id, p.workspace_id, p.member_id) = (o.id, w.id, m.id)
         JOIN group_principals gp ON (gp.organization_id, gp.workspace_id, gp.principal_id) = (o.id, w.id, p.id)
         JOIN groups g ON (g.organization_id, g.workspace_id, g.id) = (o.id, w.id, gp.group_id)",
    ).fetch_one(&pool).await.unwrap();
    assert_eq!(
        row,
        (
            owner,
            organization.default_workspace_id,
            "default".into(),
            "default".into(),
            "owner".into(),
            "admin".into(),
            "member".into()
        )
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM organizations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn scoped_foreign_keys_reject_cross_workspace_members_and_cross_organization_default() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let a = team(&svc, &pool, owner).await;
    let b = team(&svc, &pool, owner).await;
    let restricted = workspace(
        &svc,
        &pool,
        owner,
        a.organization_id,
        Visibility::Restricted,
    )
    .await;
    let principal: Uuid = sqlx::query_scalar(
        "SELECT id FROM principals WHERE organization_id = $1 AND workspace_id = $2",
    )
    .bind(a.organization_id)
    .bind(restricted.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let group = default_group(&pool, a).await;
    let error = sqlx::query("INSERT INTO group_principals VALUES ($1, $2, $3, $4)")
        .bind(a.organization_id)
        .bind(a.workspace_id)
        .bind(group)
        .bind(principal)
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(
        error
            .as_database_error()
            .unwrap()
            .is_foreign_key_violation()
    );
    let error = sqlx::query("INSERT INTO invites (organization_id, workspace_id, id, verifier, role) VALUES ($1, $2, $3, $4, 'viewer')")
        .bind(a.organization_id).bind(b.workspace_id).bind(Uuid::new_v4()).bind([0_u8; 32].as_slice())
        .execute(&pool).await.unwrap_err();
    assert!(
        error
            .as_database_error()
            .unwrap()
            .is_foreign_key_violation()
    );
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("UPDATE organizations SET default_workspace_id = $2 WHERE id = $1")
        .bind(a.organization_id)
        .bind(b.workspace_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    let error = tx.commit().await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("organizations_default_workspace_fk")
    );
}

#[tokio::test]
async fn workspace_policy_and_zero_seat_ceilings_apply_to_live_human_principals() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let guest = account(&pool).await;
    let outsider = account(&pool).await;
    let open = team(&svc, &pool, owner).await;
    let overseas = team(&svc, &pool, outsider).await;
    let restricted = workspace(
        &svc,
        &pool,
        owner,
        open.organization_id,
        Visibility::Restricted,
    )
    .await;
    let org = open.organization_id;
    set_org(&svc, &pool, owner, org, guest, OrgRole::Admin)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, guest, open, WorkspaceAction::Read).await,
        Err(AuthorityError::Denied)
    ));
    assert!(matches!(
        allow(
            &svc,
            &pool,
            owner,
            WorkspaceScope {
                organization_id: overseas.organization_id,
                workspace_id: open.workspace_id
            },
            WorkspaceAction::Discover
        )
        .await,
        Err(AuthorityError::Denied)
    ));
    set_member(&svc, &pool, owner, open, guest, Some(WorkspaceRole::Member))
        .await
        .unwrap();
    set_member(
        &svc,
        &pool,
        owner,
        restricted,
        guest,
        Some(WorkspaceRole::Member),
    )
    .await
    .unwrap();
    allow(&svc, &pool, guest, open, WorkspaceAction::Write)
        .await
        .unwrap();
    allow(&svc, &pool, guest, restricted, WorkspaceAction::Discover)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, guest, restricted, WorkspaceAction::Read).await,
        Err(AuthorityError::Denied)
    ));
    let group = default_group(&pool, restricted).await;
    grant(
        &svc,
        &pool,
        owner,
        restricted,
        GroupChange::Role {
            group,
            role: Some(WorkspaceRole::Viewer),
        },
    )
    .await;
    allow(&svc, &pool, guest, restricted, WorkspaceAction::Read)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, guest, restricted, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    grant(
        &svc,
        &pool,
        owner,
        restricted,
        GroupChange::Resource {
            group,
            access: Some(ResourceAccess::Write),
        },
    )
    .await;
    allow(&svc, &pool, guest, restricted, WorkspaceAction::Write)
        .await
        .unwrap();
    assert_viewer_cascade(&svc, &pool, owner, guest, open, restricted).await;
}

async fn assert_viewer_cascade(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    guest: Uuid,
    open: WorkspaceScope,
    restricted: WorkspaceScope,
) {
    let org = open.organization_id;
    let created = workspace(svc, pool, guest, org, Visibility::Open).await;
    assert!(matches!(
        set_org(svc, pool, owner, org, guest, OrgRole::Viewer).await,
        Err(AuthorityError::LastWorkspaceAdmin)
    ));
    assert!(matches!(
        set_member(svc, pool, guest, created, guest, None).await,
        Err(AuthorityError::LastWorkspaceAdmin)
    ));
    set_member(svc, pool, guest, created, owner, Some(WorkspaceRole::Admin))
        .await
        .unwrap();
    set_org(svc, pool, owner, org, guest, OrgRole::Viewer)
        .await
        .unwrap();
    for scope in [open, restricted, created] {
        let role: WorkspaceRole = sqlx::query_scalar("SELECT role FROM members WHERE organization_id = $1 AND workspace_id = $2 AND account_id = $3")
            .bind(org).bind(scope.workspace_id).bind(guest).fetch_one(pool).await.unwrap();
        assert_eq!(role, WorkspaceRole::Viewer);
    }
    allow(svc, pool, guest, restricted, WorkspaceAction::Read)
        .await
        .unwrap();
    assert!(matches!(
        allow(svc, pool, guest, restricted, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    assert!(matches!(
        set_member(
            svc,
            pool,
            owner,
            restricted,
            guest,
            Some(WorkspaceRole::Member)
        )
        .await,
        Err(AuthorityError::ViewerUpgradeRequired)
    ));
    allow(svc, pool, owner, created, WorkspaceAction::ManagePolicy)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        svc.authorizer()
            .workspace(
                &mut tx,
                HumanCaller {
                    account_id: owner,
                    step_up: StepUp::Absent
                },
                created,
                WorkspaceAction::ManagePolicy
            )
            .await,
        Err(AuthorityError::StepUpRequired)
    ));
    tx.rollback().await.unwrap();
}

async fn finish<T>(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    result: Result<T, AuthorityError>,
) -> Result<T, AuthorityError> {
    if result.is_ok() {
        tx.commit().await.unwrap();
    } else {
        tx.rollback().await.unwrap();
    }
    result
}

async fn workspace(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    org: Uuid,
    visibility: Visibility,
) -> WorkspaceScope {
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .create_workspace(&mut tx, caller(owner), org, "Additional", visibility)
        .await;
    finish(tx, result).await.unwrap()
}

async fn assert_suspension(svc: &Authority, pool: &PgPool, owner: Uuid, scope: WorkspaceScope) {
    let input = invite(
        InviteScope::Workspace(scope),
        WorkspaceRole::Viewer,
        "before-suspension",
        0,
    );
    let original = mint(svc, pool, owner, input).await.unwrap();
    sqlx::query("UPDATE extension_policy SET suspended = true WHERE org = $1")
        .bind(scope.organization_id)
        .execute(pool)
        .await
        .unwrap();
    let outsider = account(pool).await;
    for (who, expected) in [
        (owner, AuthorityError::OrganizationSuspended),
        (outsider, AuthorityError::Denied),
    ] {
        let mut tx = pool.begin().await.unwrap();
        let result = svc
            .set_visibility(&mut tx, caller(who), scope, Visibility::Restricted)
            .await;
        assert_eq!(
            finish(tx, result).await.unwrap_err().to_string(),
            expected.to_string()
        );
    }
    let replay = mint(svc, pool, owner, input).await.unwrap();
    assert_eq!(replay.id, original.id);
    assert!(replay.token.is_none());
}

async fn default_group(pool: &PgPool, scope: WorkspaceScope) -> Uuid {
    sqlx::query_scalar("SELECT id FROM groups WHERE organization_id = $1 AND workspace_id = $2 AND name = 'default'")
        .bind(scope.organization_id).bind(scope.workspace_id).fetch_one(pool).await.unwrap()
}

async fn allow(
    svc: &Authority,
    pool: &PgPool,
    person: Uuid,
    scope: WorkspaceScope,
    action: WorkspaceAction,
) -> Result<(), AuthorityError> {
    let mut tx = pool.begin().await.unwrap();
    svc.authorizer()
        .workspace(&mut tx, caller(person), scope, action)
        .await
        .map(|_| ())
}

async fn set_org(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    org: Uuid,
    person: Uuid,
    role: OrgRole,
) -> Result<(), AuthorityError> {
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .set_organization_member(&mut tx, caller(owner), org, person, Some(role))
        .await;
    finish(tx, result).await
}

async fn set_member(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    scope: WorkspaceScope,
    person: Uuid,
    role: Option<WorkspaceRole>,
) -> Result<(), AuthorityError> {
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .set_workspace_member(&mut tx, caller(owner), scope, person, role)
        .await;
    finish(tx, result).await
}

async fn grant(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    scope: WorkspaceScope,
    change: GroupChange<'_>,
) {
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .change_group(&mut tx, caller(owner), scope, change)
        .await;
    finish(tx, result).await.unwrap();
}

fn invite(scope: InviteScope, role: WorkspaceRole, key: &str, uses: i32) -> InviteMint<'_> {
    InviteMint {
        scope,
        role,
        idempotency_key: key,
        bounds: if role == WorkspaceRole::Viewer {
            InviteBounds {
                max_uses: None,
                expires_at: None,
            }
        } else {
            InviteBounds {
                max_uses: Some(uses),
                expires_at: Some(OffsetDateTime::now_utc() + Duration::HOUR),
            }
        },
    }
}

async fn mint(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    input: InviteMint<'_>,
) -> Result<MintedInvite, AuthorityError> {
    let mut tx = pool.begin().await.unwrap();
    let result = svc.mint_invite(&mut tx, caller(owner), input).await;
    finish(tx, result).await
}

async fn mint_unlimited_viewer(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    scope: InviteScope,
) -> MintedInvite {
    let request = invite(scope, WorkspaceRole::Viewer, "read", 0);
    let minted = mint(svc, pool, owner, request).await.unwrap();
    let different = InviteMint {
        bounds: InviteBounds {
            max_uses: Some(0),
            expires_at: None,
        },
        ..request
    };
    assert!(matches!(
        mint(svc, pool, owner, different).await,
        Err(AuthorityError::IdempotencyConflict)
    ));
    minted
}

async fn redeem(
    svc: &Authority,
    pool: &PgPool,
    person: Uuid,
    token: &str,
) -> Result<InviteRedemption, AuthorityError> {
    let mut tx = pool.begin().await.unwrap();
    let result = svc.redeem_invite(&mut tx, caller(person), token).await;
    finish(tx, result).await
}

#[tokio::test]
async fn invites_are_one_time_secrets_and_only_authority_changes_consume_uses() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let a = account(&pool).await;
    let b = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let scope = InviteScope::Workspace(ws);
    let input = invite(scope, WorkspaceRole::Member, "billable", 1);
    let minted = mint(&svc, &pool, owner, input).await.unwrap();
    let token = minted.token.unwrap();
    let first: (Vec<u8>, i32) = sqlx::query_as(
        "SELECT verifier, uses_count FROM invites WHERE organization_id = $1 AND id = $2",
    )
    .bind(ws.organization_id)
    .bind(minted.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(first.0.len(), 32);
    assert_ne!(first.0, hex::decode(&token).unwrap());
    assert_eq!(first.1, 0);
    let replay = mint(&svc, &pool, owner, input).await.unwrap();
    assert_eq!(replay.id, minted.id);
    assert!(replay.token.is_none());
    let changed = InviteMint {
        bounds: InviteBounds {
            max_uses: Some(2),
            ..input.bounds
        },
        ..input
    };
    assert!(matches!(
        mint(&svc, &pool, owner, changed).await,
        Err(AuthorityError::IdempotencyConflict)
    ));
    let (one, two) = tokio::join!(
        redeem(&svc, &pool, a, &token),
        redeem(&svc, &pool, b, &token)
    );
    let (winner, loser) = match (one, two) {
        (Ok(accepted), Err(AuthorityError::InvalidInvite)) if accepted.applied => (a, b),
        (Err(AuthorityError::InvalidInvite), Ok(accepted)) if accepted.applied => (b, a),
        _ => panic!("bounded invite should be consumed exactly once"),
    };
    assert!(!redeem(&svc, &pool, winner, &token).await.unwrap().applied);
    let viewer = mint_unlimited_viewer(&svc, &pool, owner, scope).await;
    let viewer_token = viewer.token.unwrap();
    assert!(
        redeem(&svc, &pool, loser, &viewer_token)
            .await
            .unwrap()
            .applied
    );
    assert!(
        !redeem(&svc, &pool, winner, &viewer_token)
            .await
            .unwrap()
            .applied
    );
    let viewer_state: (Option<i32>, Option<OffsetDateTime>, i32) = sqlx::query_as("SELECT max_uses, expires_at, uses_count FROM invites WHERE organization_id = $1 AND id = $2")
        .bind(ws.organization_id).bind(viewer.id).fetch_one(&pool).await.unwrap();
    assert_eq!(viewer_state, (None, None, 1));
    let second = mint(
        &svc,
        &pool,
        owner,
        invite(scope, WorkspaceRole::Admin, "admin", 1),
    )
    .await
    .unwrap();
    assert!(matches!(
        redeem(&svc, &pool, loser, &second.token.unwrap()).await,
        Err(AuthorityError::ViewerUpgradeRequired)
    ));
    let mut tx = pool.begin().await.unwrap();
    svc.revoke_invite(&mut tx, caller(owner), scope, viewer.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        redeem(&svc, &pool, loser, &viewer_token).await,
        Err(AuthorityError::InvalidInvite)
    ));
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM audit_events WHERE organization_id = $1 AND target_id = $2 AND operation = 'invite.mint'),
                (SELECT count(*) FROM audit_events WHERE organization_id = $1 AND target_id = $2 AND operation = 'invite.redeem'),
                (SELECT count(*) FROM idempotency_records WHERE organization_id = $1 AND result_id = $2 AND length(request_hash) = 32)",
    ).bind(ws.organization_id).bind(minted.id).fetch_one(&pool).await.unwrap();
    assert_eq!(counts, (1, 1, 1));
}

#[tokio::test]
async fn billable_role_upgrades_and_invite_redemption_share_the_organization_seat_fence() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization).with_quota_policy(AuthorityLimits {
        billable_seats: Some(2),
        workspaces: None,
    });
    let owner = account(&pool).await;
    let reader = account(&pool).await;
    let invitee = account(&pool).await;
    let another_reader = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let org = ws.organization_id;
    let scope = InviteScope::Organization(org);
    set_org(&svc, &pool, owner, org, reader, OrgRole::Viewer)
        .await
        .unwrap();
    let token = mint(
        &svc,
        &pool,
        owner,
        invite(scope, WorkspaceRole::Member, "billable", 1),
    )
    .await
    .unwrap()
    .token
    .unwrap();
    let (upgrade, redemption) = tokio::join!(
        set_org(&svc, &pool, owner, org, reader, OrgRole::Admin),
        redeem(&svc, &pool, invitee, &token)
    );
    assert!(matches!(
        (upgrade, redemption),
        (Ok(()), Err(AuthorityError::SeatLimit))
            | (
                Err(AuthorityError::SeatLimit),
                Ok(InviteRedemption { applied: true, .. })
            )
    ));
    let token = mint(
        &svc,
        &pool,
        owner,
        invite(scope, WorkspaceRole::Viewer, "readers", 0),
    )
    .await
    .unwrap()
    .token
    .unwrap();
    assert!(
        redeem(&svc, &pool, another_reader, &token)
            .await
            .unwrap()
            .applied
    );
    assert!(matches!(
        allow(&svc, &pool, another_reader, ws, WorkspaceAction::Read).await,
        Err(AuthorityError::Denied)
    ));
    let seats: i64 = sqlx::query_scalar("SELECT count(*) FROM organization_members WHERE organization_id = $1 AND active AND role <> 'viewer'")
        .bind(org).fetch_one(&pool).await.unwrap();
    assert_eq!(seats, 2);
}

struct Extension {
    fail: bool,
}

impl OrganizationCreated for Extension {
    fn created<'a>(
        &'a self,
        db: &'a mut PgConnection,
        organization: Organization,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("INSERT INTO extension_policy (org) VALUES ($1)")
                .bind(organization.organization_id)
                .execute(db)
                .await?;
            if self.fail {
                return Err(AuthorityError::Invalid("extension refused initialization"));
            }
            Ok(())
        })
    }
}

impl QuotaPolicy for Extension {
    fn check_write_access<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            let suspended: bool =
                sqlx::query_scalar("SELECT suspended FROM extension_policy WHERE org = $1")
                    .bind(org)
                    .fetch_one(db)
                    .await?;
            if suspended {
                return Err(AuthorityError::OrganizationSuspended);
            }
            Ok(())
        })
    }

    fn limits<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(async move {
            let limit =
                sqlx::query_scalar("SELECT max_workspaces FROM extension_policy WHERE org = $1")
                    .bind(org)
                    .fetch_one(db)
                    .await?;
            Ok(AuthorityLimits {
                billable_seats: None,
                workspaces: Some(limit),
            })
        })
    }
}

#[tokio::test]
async fn authority_hooks_and_quota_share_uncommitted_state_and_delete_remains_available() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    sqlx::query("CREATE TABLE extension_policy (org uuid PRIMARY KEY REFERENCES organizations (id), suspended boolean NOT NULL DEFAULT false, max_workspaces bigint NOT NULL DEFAULT 2)")
        .execute(&pool).await.unwrap();
    let owner = account(&pool).await;
    let svc =
        Authority::new(TenancyMode::MultiOrganization).with_quota_policy(Extension { fail: false });
    let failing = svc
        .clone()
        .with_organization_created(Extension { fail: true });
    let mut tx = pool.begin().await.unwrap();
    let result = failing
        .create_organization(
            &mut tx,
            caller(owner),
            "Rolled back",
            OrganizationKind::Team,
        )
        .await;
    assert!(matches!(
        finish(tx, result).await,
        Err(AuthorityError::Invalid(_))
    ));
    let counts: (i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM organizations), (SELECT count(*) FROM extension_policy), (SELECT count(*) FROM audit_events)")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(counts, (0, 0, 0));
    let svc = svc.with_organization_created(Extension { fail: false });
    let default = team(&svc, &pool, owner).await;
    let organization = default.organization_id;
    let additional = workspace(&svc, &pool, owner, organization, Visibility::Open).await;
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .create_workspace(
            &mut tx,
            caller(owner),
            organization,
            "Over cap",
            Visibility::Open,
        )
        .await;
    assert!(matches!(
        finish(tx, result).await,
        Err(AuthorityError::WorkspaceLimit)
    ));
    let mut tx = pool.begin().await.unwrap();
    svc.set_workspace_lifecycle(
        &mut tx,
        caller(owner),
        additional,
        WorkspaceLifecycle::Archive,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        allow(&svc, &pool, owner, additional, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    assert_suspension(&svc, &pool, owner, default).await;
    allow(&svc, &pool, owner, default, WorkspaceAction::Read)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .set_workspace_lifecycle(&mut tx, caller(owner), default, WorkspaceLifecycle::Delete)
        .await;
    assert!(matches!(
        finish(tx, result).await,
        Err(AuthorityError::Invalid(_))
    ));
    let mut tx = pool.begin().await.unwrap();
    svc.set_workspace_lifecycle(
        &mut tx,
        caller(owner),
        additional,
        WorkspaceLifecycle::Delete,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(matches!(
        allow(&svc, &pool, owner, additional, WorkspaceAction::Read).await,
        Err(AuthorityError::Denied)
    ));
}

#[tokio::test]
async fn personal_organization_is_unique_per_account_and_has_no_invites() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let create = || async {
        let mut tx = pool.begin().await.unwrap();
        let result = svc
            .create_organization(
                &mut tx,
                caller(owner),
                "Personal",
                OrganizationKind::Personal,
            )
            .await;
        finish(tx, result).await
    };
    let (one, two) = tokio::join!(create(), create());
    let ((Ok(organization), Err(AuthorityError::PersonalOrganizationExists))
    | (Err(AuthorityError::PersonalOrganizationExists), Ok(organization))) = (one, two)
    else {
        panic!("only one personal Organization can be created");
    };
    let scope = InviteScope::Organization(organization.organization_id);
    assert!(matches!(
        mint(
            &svc,
            &pool,
            owner,
            invite(scope, WorkspaceRole::Viewer, "personal", 0)
        )
        .await,
        Err(AuthorityError::Invalid(_))
    ));
    let other = team(&svc, &pool, owner).await;
    assert_ne!(other.organization_id, organization.organization_id);
}

#[tokio::test]
async fn repeatable_read_cannot_admit_a_demoted_admin_from_a_stale_snapshot() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let other = account(&pool).await;
    let scope = team(&svc, &pool, owner).await;
    set_org(
        &svc,
        &pool,
        owner,
        scope.organization_id,
        other,
        OrgRole::Member,
    )
    .await
    .unwrap();
    set_member(&svc, &pool, owner, scope, other, Some(WorkspaceRole::Admin))
        .await
        .unwrap();
    let mut stale = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .execute(&mut *stale)
        .await
        .unwrap();
    let seen: WorkspaceRole = sqlx::query_scalar("SELECT role FROM members WHERE organization_id = $1 AND workspace_id = $2 AND account_id = $3")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(other).fetch_one(&mut *stale).await.unwrap();
    assert_eq!(seen, WorkspaceRole::Admin);
    set_member(
        &svc,
        &pool,
        owner,
        scope,
        other,
        Some(WorkspaceRole::Member),
    )
    .await
    .unwrap();
    assert!(matches!(
        svc.set_visibility(&mut stale, caller(other), scope, Visibility::Restricted)
            .await,
        Err(AuthorityError::TransactionIsolation)
    ));
    assert!(matches!(
        svc.authorizer()
            .workspace(
                &mut stale,
                caller(other),
                scope,
                WorkspaceAction::ManagePolicy
            )
            .await,
        Err(AuthorityError::Denied)
    ));
    stale.rollback().await.unwrap();
}

#[tokio::test]
async fn inactive_principal_cannot_receive_group_membership_and_can_rejoin() {
    let Some((_container, _, pool)) = postgres().await else {
        return;
    };
    migrated(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let other = account(&pool).await;
    let scope = team(&svc, &pool, owner).await;
    set_org(
        &svc,
        &pool,
        owner,
        scope.organization_id,
        other,
        OrgRole::Member,
    )
    .await
    .unwrap();
    set_member(
        &svc,
        &pool,
        owner,
        scope,
        other,
        Some(WorkspaceRole::Member),
    )
    .await
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let principal = svc
        .authorizer()
        .workspace(&mut tx, caller(other), scope, WorkspaceAction::Discover)
        .await
        .unwrap()
        .principal_id
        .unwrap();
    tx.commit().await.unwrap();
    set_member(&svc, &pool, owner, scope, other, None)
        .await
        .unwrap();
    let group = default_group(&pool, scope).await;
    let mut tx = pool.begin().await.unwrap();
    let result = svc
        .change_group(
            &mut tx,
            caller(owner),
            scope,
            GroupChange::Membership {
                group,
                principal,
                present: true,
            },
        )
        .await;
    assert!(matches!(
        finish(tx, result).await,
        Err(AuthorityError::Denied)
    ));
    let token = mint(
        &svc,
        &pool,
        owner,
        invite(
            InviteScope::Workspace(scope),
            WorkspaceRole::Member,
            "rejoin",
            1,
        ),
    )
    .await
    .unwrap()
    .token
    .unwrap();
    assert!(redeem(&svc, &pool, other, &token).await.unwrap().applied);
    let present: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM group_principals WHERE organization_id = $1 AND workspace_id = $2 AND group_id = $3 AND principal_id = $4)")
        .bind(scope.organization_id).bind(scope.workspace_id).bind(group).bind(principal).fetch_one(&pool).await.unwrap();
    assert!(present);
}
