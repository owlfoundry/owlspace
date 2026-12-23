use crate::common;
use common::postgres_migrated;
use owlspace_server::{
    authority::{
        Authority, AuthorityError, AuthorityFuture, AuthorityLimits, DefaultAccess, GroupChange,
        HumanCaller, InviteBounds, InviteMint, InviteRedemption, InviteScope, MintedInvite,
        OrgRole, Organization, OrganizationCreated, QuotaPolicy, WorkspaceAction,
        WorkspaceLifecycle, WorkspaceRole, WorkspaceScope,
    },
    config::{SecretSource, SecretValue},
    migrations,
};
use owlspace_types::TenancyMode;
use serde_json::{Value, json};
use sqlx::{ConnectOptions, PgConnection, PgPool, Postgres, Transaction};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

fn caller(account_id: Uuid) -> HumanCaller {
    HumanCaller { account_id }
}

async fn authority_transaction(pool: &PgPool) -> Transaction<'static, Postgres> {
    pool.begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await
        .unwrap()
}

async fn account(pool: &PgPool) -> Uuid {
    let mut tx = authority_transaction(pool).await;
    let id = Authority::register_account(
        &mut tx,
        Some(&format!("{}@example.test", Uuid::new_v4())),
        "Human",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn team(authority: &Authority, pool: &PgPool, owner: Uuid) -> WorkspaceScope {
    let mut tx = authority_transaction(pool).await;
    let result = authority
        .create_organization(&mut tx, caller(owner), "Team")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    WorkspaceScope {
        organization_id: result.organization_id,
        workspace_id: result.default_workspace_id,
    }
}

#[tokio::test]
async fn fixed_organization_without_local_credentials_keeps_setup_closed() {
    let Some((_db, url, pool)) = postgres_migrated().await else {
        return;
    };
    let authority = Authority::new(TenancyMode::SingleOrganization);
    let owner = account(&pool).await;
    let org = bootstrap(&pool, &authority, owner).await.unwrap();
    let mut tx = authority_transaction(&pool).await;
    assert_eq!(
        authority.fixed_organization(&mut tx).await.unwrap(),
        Some(org)
    );
    tx.commit().await.unwrap();
    let credentials: i64 = sqlx::query_scalar("SELECT count(*) FROM local_credentials")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(credentials, 0);
    let app = owlspace_server::ServerBuilder::single_organization(owlspace_server::ServerConfig {
        database_url: Some(SecretSource::Inline(SecretValue::new(url))),
        bootstrap_admin_email: Some("ignored@example.test".into()),
        bootstrap_admin_password: Some(SecretSource::File("/unreadable".into())),
        ..owlspace_server::ServerConfig::default()
    })
    .build()
    .await
    .unwrap();
    let response = tower::ServiceExt::oneshot(
        app,
        axum::http::Request::get("/api/browser/setup")
            .body(axum::body::Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);
}

async fn bootstrap(
    pool: &PgPool,
    authority: &Authority,
    owner: Uuid,
) -> Result<Organization, AuthorityError> {
    let mut tx = authority_transaction(pool).await;
    let result = authority
        .bootstrap_single(&mut tx, owner, "Self-host")
        .await;
    finish(tx, result).await
}

#[tokio::test]
async fn fixed_bootstrap_is_atomic_and_concurrent_replicas_share_the_pin() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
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
    let mut tx = authority_transaction(&pool).await;
    assert_eq!(
        authority.fixed_organization(&mut tx).await.unwrap(),
        Some(organization)
    );
    assert!(matches!(
        authority
            .create_organization(&mut tx, caller(owner), "Other")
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
            "Self-host".into(),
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
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let a = team(&svc, &pool, owner).await;
    let b = team(&svc, &pool, owner).await;
    let private = workspace(&svc, &pool, owner, a.organization_id, DefaultAccess::None).await;
    let principal: Uuid = sqlx::query_scalar(
        "SELECT id FROM principals WHERE organization_id = $1 AND workspace_id = $2",
    )
    .bind(a.organization_id)
    .bind(private.workspace_id)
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
    let mut tx = authority_transaction(&pool).await;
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
    default_access: DefaultAccess,
) -> WorkspaceScope {
    let mut tx = authority_transaction(pool).await;
    let result = svc
        .create_workspace(&mut tx, caller(owner), org, "Additional", default_access)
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
    let mut policy = authority_transaction(pool).await;
    suspend(&mut policy, scope.organization_id).await;
    policy.commit().await.unwrap();
    let outsider = account(pool).await;
    for (who, expected) in [
        (owner, AuthorityError::OrganizationSuspended),
        (outsider, AuthorityError::Denied),
    ] {
        let mut tx = authority_transaction(pool).await;
        let result = svc
            .set_default_access(&mut tx, caller(who), scope, DefaultAccess::None)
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
    let mut tx = authority_transaction(pool).await;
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
    change_org_member(svc, pool, owner, org, person, Some(role)).await
}

async fn change_org_member(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    org: Uuid,
    person: Uuid,
    role: Option<OrgRole>,
) -> Result<(), AuthorityError> {
    change_org_with_caller(svc, pool, caller(owner), org, person, role).await
}

async fn change_org_with_caller(
    svc: &Authority,
    pool: &PgPool,
    actor: HumanCaller,
    org: Uuid,
    person: Uuid,
    role: Option<OrgRole>,
) -> Result<(), AuthorityError> {
    let mut tx = authority_transaction(pool).await;
    let result = svc
        .set_organization_member(&mut tx, actor, org, person, role)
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
    let mut tx = authority_transaction(pool).await;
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
    change_group(svc, pool, owner, scope, change).await.unwrap();
}

async fn change_group(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    scope: WorkspaceScope,
    change: GroupChange<'_>,
) -> Result<Uuid, AuthorityError> {
    let mut tx = authority_transaction(pool).await;
    let result = svc
        .change_group(&mut tx, caller(owner), scope, change)
        .await;
    finish(tx, result).await
}

async fn revoke(svc: &Authority, pool: &PgPool, actor: Uuid, scope: InviteScope, id: Uuid) {
    let mut tx = authority_transaction(pool).await;
    svc.revoke_invite(&mut tx, caller(actor), scope, id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn assert_invite_revoked(pool: &PgPool, org: Uuid, invite_id: Uuid) {
    let revoked: bool = sqlx::query_scalar(
        "SELECT revoked_at IS NOT NULL FROM invites WHERE organization_id = $1 AND id = $2",
    )
    .bind(org)
    .bind(invite_id)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(revoked);
}

async fn archive(svc: &Authority, pool: &PgPool, owner: Uuid, scope: WorkspaceScope) {
    let mut tx = authority_transaction(pool).await;
    svc.set_workspace_lifecycle(&mut tx, caller(owner), scope, WorkspaceLifecycle::Archive)
        .await
        .unwrap()
        .commit(tx, svc)
        .await
        .unwrap();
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
    let mut tx = authority_transaction(pool).await;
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
    let mut tx = authority_transaction(pool).await;
    let result = svc.redeem_invite(&mut tx, caller(person), token).await;
    finish(tx, result).await
}

#[tokio::test]
async fn invites_are_one_time_secrets_and_only_authority_changes_consume_uses() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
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
    revoke(&svc, &pool, owner, scope, viewer.id).await;
    revoke(&svc, &pool, owner, scope, viewer.id).await;
    assert!(matches!(
        redeem(&svc, &pool, loser, &viewer_token).await,
        Err(AuthorityError::InvalidInvite)
    ));
    assert_invite_outcomes(&pool, ws, minted.id, viewer.id).await;
}

async fn assert_invite_outcomes(pool: &PgPool, ws: WorkspaceScope, billable: Uuid, viewer: Uuid) {
    let on_ws = |op: &str, details| (op.to_owned(), Some(ws.workspace_id), details);
    assert_eq!(
        audit_outcomes(pool, ws.organization_id, billable).await,
        vec![
            on_ws("invite.mint", Some(json!({"role": "member"}))),
            on_ws("invite.redeem", Some(json!({"role": "member"}))),
        ]
    );
    assert_eq!(
        audit_outcomes(pool, ws.organization_id, viewer).await,
        vec![
            on_ws("invite.mint", Some(json!({"role": "viewer"}))),
            on_ws("invite.redeem", Some(json!({"role": "viewer"}))),
            on_ws("invite.revoke", None),
        ]
    );
    let idempotency_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM idempotency_records WHERE organization_id = $1 AND result_id = $2 AND length(request_hash) = 32",
    ).bind(ws.organization_id).bind(billable).fetch_one(pool).await.unwrap();
    assert_eq!(idempotency_count, 1);
}

#[tokio::test]
async fn billable_role_upgrades_and_invite_redemption_share_the_organization_seat_fence() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization).with_quota_policy(AuthorityLimits {
        billable_seats: Some(2),
        workspaces: None,
        ..AuthorityLimits::default()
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
    let request = invite(scope, WorkspaceRole::Member, "billable", 1);
    let minted = mint(&svc, &pool, owner, request).await.unwrap();
    let replay = mint(&svc, &pool, owner, request).await.unwrap();
    assert_eq!(replay.id, minted.id);
    assert!(replay.token.is_none());
    let token = minted.token.unwrap();
    let (upgrade, redemption) = tokio::join!(
        set_org(&svc, &pool, owner, org, reader, OrgRole::Admin),
        redeem(&svc, &pool, invitee, &token)
    );
    assert!(matches!(
        (upgrade, redemption),
        (Ok(()), Err(AuthorityError::QuotaExceeded { .. }))
            | (
                Err(AuthorityError::QuotaExceeded { .. }),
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
    allow(&svc, &pool, another_reader, ws, WorkspaceAction::Read)
        .await
        .unwrap();
    let seats: i64 = sqlx::query_scalar("SELECT count(*) FROM organization_members WHERE organization_id = $1 AND active AND role <> 'viewer'")
        .bind(org).fetch_one(&pool).await.unwrap();
    assert_eq!(seats, 2);
}

struct Extension {
    fail: bool,
}

async fn install_extension_policy(pool: &PgPool) {
    sqlx::query("CREATE TABLE extension_policy (org uuid PRIMARY KEY REFERENCES organizations (id), creator uuid NOT NULL REFERENCES accounts (id), suspended boolean NOT NULL DEFAULT false, max_workspaces bigint NOT NULL DEFAULT 2)")
        .execute(pool).await.unwrap();
}

async fn suspend(tx: &mut Transaction<'_, Postgres>, org: Uuid) {
    sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE")
        .bind(org)
        .fetch_one(&mut **tx)
        .await
        .unwrap();
    sqlx::query("UPDATE extension_policy SET suspended = true WHERE org = $1")
        .bind(org)
        .execute(&mut **tx)
        .await
        .unwrap();
}

impl OrganizationCreated for Extension {
    fn created<'a>(
        &'a self,
        db: &'a mut PgConnection,
        organization: Organization,
        creator_account_id: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("INSERT INTO extension_policy (org, creator) VALUES ($1,$2)")
                .bind(organization.organization_id)
                .bind(creator_account_id)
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
                ..AuthorityLimits::default()
            })
        })
    }
}

#[tokio::test]
async fn authority_hooks_and_quota_share_uncommitted_state_and_delete_remains_available() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    install_extension_policy(&pool).await;
    let owner = account(&pool).await;
    let svc =
        Authority::new(TenancyMode::MultiOrganization).with_quota_policy(Extension { fail: false });
    let failing = svc
        .clone()
        .with_organization_created(Extension { fail: true });
    let mut tx = authority_transaction(&pool).await;
    let result = failing
        .create_organization(&mut tx, caller(owner), "Rolled back")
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
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>("SELECT creator FROM extension_policy WHERE org=$1")
            .bind(organization)
            .fetch_one(&pool)
            .await
            .unwrap(),
        owner
    );
    let additional = workspace(&svc, &pool, owner, organization, DefaultAccess::Write).await;
    let mut tx = authority_transaction(&pool).await;
    let result = svc
        .create_workspace(
            &mut tx,
            caller(owner),
            organization,
            "Over cap",
            DefaultAccess::Write,
        )
        .await;
    assert!(matches!(
        finish(tx, result).await,
        Err(AuthorityError::QuotaExceeded { .. })
    ));
    archive(&svc, &pool, owner, additional).await;
    assert!(matches!(
        allow(&svc, &pool, owner, additional, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    assert_suspension(&svc, &pool, owner, default).await;
    allow(&svc, &pool, owner, default, WorkspaceAction::Read)
        .await
        .unwrap();
    let mut tx = authority_transaction(&pool).await;
    let result = svc
        .set_workspace_lifecycle(&mut tx, caller(owner), default, WorkspaceLifecycle::Delete)
        .await;
    assert!(matches!(
        finish(tx, result).await,
        Err(AuthorityError::Invalid(_))
    ));
    let mut tx = authority_transaction(&pool).await;
    svc.set_workspace_lifecycle(
        &mut tx,
        caller(owner),
        additional,
        WorkspaceLifecycle::Delete,
    )
    .await
    .unwrap()
    .commit(tx, &svc)
    .await
    .unwrap();
    assert!(matches!(
        allow(&svc, &pool, owner, additional, WorkspaceAction::Read).await,
        Err(AuthorityError::Denied)
    ));
}

#[tokio::test]
async fn clean_schema_accepts_fixed_and_team_organizations_only() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let fixed_owner = account(&pool).await;
    let fixed = bootstrap(
        &pool,
        &Authority::new(TenancyMode::SingleOrganization),
        fixed_owner,
    )
    .await
    .unwrap();
    let team_owner = account(&pool).await;
    let team = team(
        &Authority::new(TenancyMode::MultiOrganization),
        &pool,
        team_owner,
    )
    .await;

    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM organizations ORDER BY kind")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(kinds, ["fixed", "team"]);
    assert_ne!(fixed.organization_id, team.organization_id);
    let invalid = sqlx::query("UPDATE organizations SET kind = 'personal' WHERE id = $1")
        .bind(team.organization_id)
        .execute(&pool)
        .await
        .unwrap_err();
    assert!(
        invalid
            .as_database_error()
            .is_some_and(|e| e.constraint() == Some("organizations_kind_check"))
    );
    let has_personal_owner: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM information_schema.columns WHERE table_schema = 'public'
                       AND table_name = 'organizations' AND column_name = 'personal_owner_account_id')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!has_personal_owner);
}

#[tokio::test]
async fn inactive_principal_cannot_receive_group_membership_and_can_rejoin() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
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
    let mut tx = authority_transaction(&pool).await;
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
    let mut tx = authority_transaction(&pool).await;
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

#[tokio::test]
async fn archived_workspace_blocks_work_and_invites_but_retains_governance() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let admin = account(&pool).await;
    let reader = account(&pool).await;
    let org = team(&svc, &pool, owner).await.organization_id;
    set_org(&svc, &pool, owner, org, admin, OrgRole::Admin)
        .await
        .unwrap();
    set_org(&svc, &pool, owner, org, reader, OrgRole::Viewer)
        .await
        .unwrap();
    let ws = workspace(&svc, &pool, admin, org, DefaultAccess::None).await;
    let scope = InviteScope::Workspace(ws);
    let request = invite(scope, WorkspaceRole::Viewer, "archive", 0);
    let invitation = mint(&svc, &pool, admin, request).await.unwrap();
    set_member(&svc, &pool, admin, ws, reader, Some(WorkspaceRole::Viewer))
        .await
        .unwrap();
    archive(&svc, &pool, owner, ws).await;

    allow(&svc, &pool, reader, ws, WorkspaceAction::Read)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, admin, ws, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    assert!(matches!(
        mint(
            &svc,
            &pool,
            admin,
            InviteMint {
                idempotency_key: "new",
                ..request
            }
        )
        .await,
        Err(AuthorityError::Denied)
    ));
    set_member(&svc, &pool, admin, ws, reader, None)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, reader, ws, WorkspaceAction::Discover).await,
        Err(AuthorityError::Denied)
    ));
    revoke(&svc, &pool, admin, scope, invitation.id).await;
    assert_invite_revoked(&pool, org, invitation.id).await;
    set_member(&svc, &pool, admin, ws, admin, None)
        .await
        .unwrap();
    change_org_member(&svc, &pool, owner, org, admin, None)
        .await
        .unwrap();
    allow(&svc, &pool, owner, ws, WorkspaceAction::ManageMembers)
        .await
        .unwrap();
}

#[tokio::test]
async fn concurrent_owner_removals_keep_an_active_organization_owner() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let first = account(&pool).await;
    let second = account(&pool).await;
    let org = team(&svc, &pool, first).await.organization_id;
    set_org(&svc, &pool, first, org, second, OrgRole::Member)
        .await
        .unwrap();
    change_org_with_caller(
        &svc,
        &pool,
        caller(first),
        org,
        second,
        Some(OrgRole::Owner),
    )
    .await
    .unwrap();

    // Distinct accounts: the second transaction waits for the first transaction's Org lock.
    let mut first_removal = authority_transaction(&pool).await;
    svc.set_organization_member(&mut first_removal, caller(first), org, first, None)
        .await
        .unwrap();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let second_pool = pool.clone();
    let second_removal = tokio::spawn(async move {
        let mut tx = authority_transaction(&second_pool).await;
        sender.send(backend_pid(&mut tx).await).unwrap();
        let result = svc
            .set_organization_member(&mut tx, caller(second), org, second, None)
            .await;
        finish(tx, result).await
    });
    wait_for_blocked_transaction(&mut first_removal, receiver.await.unwrap()).await;
    first_removal.commit().await.unwrap();
    assert!(matches!(
        second_removal.await.unwrap(),
        Err(AuthorityError::LastOrgOwner)
    ));
    assert_eq!(organization_role(&pool, org, second).await, OrgRole::Owner);
}

async fn backend_pid(tx: &mut Transaction<'_, Postgres>) -> i32 {
    sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut **tx)
        .await
        .unwrap()
}

async fn wait_for_blocked_transaction(blocker: &mut Transaction<'_, Postgres>, waiting_pid: i32) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let is_waiting: bool =
                sqlx::query_scalar("SELECT pg_backend_pid() = ANY(pg_blocking_pids($1))")
                    .bind(waiting_pid)
                    .fetch_one(&mut **blocker)
                    .await
                    .unwrap();
            if is_waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the second transaction must wait on the first transaction's fence");
}

#[tokio::test]
async fn extension_fence_orders_accounts_before_the_tenancy_scoped_organization() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let multi = Authority::new(TenancyMode::MultiOrganization);
    let single = Authority::new(TenancyMode::SingleOrganization);
    let mut accounts = [account(&pool).await, account(&pool).await];
    accounts.sort_unstable();
    let [lower, higher] = accounts;
    let team = team(&multi, &pool, lower).await.organization_id;
    let fixed = bootstrap(&pool, &single, higher)
        .await
        .unwrap()
        .organization_id;

    let mut held = authority_transaction(&pool).await;
    single
        .fence_organization_write(&mut held, fixed, &[higher])
        .await
        .unwrap();
    let (started, waiting) = tokio::sync::oneshot::channel();
    let other = pool.clone();
    let writer = multi.clone();
    let reversed = tokio::spawn(async move {
        let mut tx = authority_transaction(&other).await;
        started.send(backend_pid(&mut tx).await).unwrap();
        writer
            .fence_organization_write(&mut tx, team, &[higher, lower, higher])
            .await
            .unwrap();
        tx.commit().await.unwrap();
    });
    wait_for_blocked_transaction(&mut held, waiting.await.unwrap()).await;

    // Both test-pool connections are holding transactions. A separate observer
    // can check locks while the writer waits for the higher account.
    let mut observer = pool.connect_options().connect().await.unwrap();
    sqlx::query("SELECT id FROM organizations WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(team)
        .execute(&mut observer)
        .await
        .unwrap();
    for (query, id) in [
        (
            "SELECT id FROM accounts WHERE id = $1 FOR NO KEY UPDATE NOWAIT",
            lower,
        ),
        // A second shared lock would succeed if the fixed fence were only shared.
        (
            "SELECT id FROM organizations WHERE id = $1 FOR SHARE NOWAIT",
            fixed,
        ),
    ] {
        let error = sqlx::query(query)
            .bind(id)
            .execute(&mut observer)
            .await
            .unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("55P03")
        );
    }
    held.commit().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), reversed)
        .await
        .unwrap()
        .unwrap();

    let mut probe = authority_transaction(&pool).await;
    for (wrong_tenancy, org) in [(&single, team), (&multi, fixed)] {
        assert!(matches!(
            wrong_tenancy
                .fence_organization_write(&mut probe, org, &accounts)
                .await,
            Err(AuthorityError::Denied)
        ));
    }
    probe.rollback().await.unwrap();
}

#[tokio::test]
async fn extension_suspension_serializes_with_core_admission() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    install_extension_policy(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization)
        .with_quota_policy(Extension { fail: false })
        .with_organization_created(Extension { fail: false });
    let owner = account(&pool).await;
    let scope = team(&svc, &pool, owner).await;
    let mut policy = authority_transaction(&pool).await;
    suspend(&mut policy, scope.organization_id).await;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let admission_pool = pool.clone();
    let admission = tokio::spawn(async move {
        let mut tx = authority_transaction(&admission_pool).await;
        sender.send(backend_pid(&mut tx).await).unwrap();
        let result = svc
            .set_default_access(&mut tx, caller(owner), scope, DefaultAccess::None)
            .await;
        finish(tx, result).await
    });
    wait_for_blocked_transaction(&mut policy, receiver.await.unwrap()).await;
    policy.commit().await.unwrap();
    assert!(matches!(
        admission.await.unwrap(),
        Err(AuthorityError::OrganizationSuspended)
    ));
    let default_access: DefaultAccess = sqlx::query_scalar(
        "SELECT default_access FROM workspaces WHERE organization_id = $1 AND id = $2",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(default_access, DefaultAccess::Write);
}

#[tokio::test]
async fn suspended_organization_can_narrow_existing_roles_and_remove_group_members() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    install_extension_policy(&pool).await;
    let svc = Authority::new(TenancyMode::MultiOrganization)
        .with_quota_policy(Extension { fail: false })
        .with_organization_created(Extension { fail: false });
    let owner = account(&pool).await;
    let member = account(&pool).await;
    let outsider = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let org = ws.organization_id;
    set_org(&svc, &pool, owner, org, member, OrgRole::Member)
        .await
        .unwrap();
    set_member(&svc, &pool, owner, ws, member, Some(WorkspaceRole::Member))
        .await
        .unwrap();
    let group = default_group(&pool, ws).await;
    let principal = principal_id(&pool, ws, member).await;
    let membership = |present| GroupChange::Membership {
        group,
        principal,
        present,
    };
    let mut policy = authority_transaction(&pool).await;
    suspend(&mut policy, org).await;
    policy.commit().await.unwrap();

    set_member(&svc, &pool, owner, ws, member, Some(WorkspaceRole::Viewer))
        .await
        .unwrap();
    assert!(matches!(
        set_member(&svc, &pool, owner, ws, member, Some(WorkspaceRole::Member)).await,
        Err(AuthorityError::OrganizationSuspended)
    ));
    set_org(&svc, &pool, owner, org, member, OrgRole::Viewer)
        .await
        .unwrap();
    assert!(matches!(
        set_org(&svc, &pool, owner, org, member, OrgRole::Member).await,
        Err(AuthorityError::OrganizationSuspended)
    ));
    assert!(matches!(
        set_org(&svc, &pool, owner, org, outsider, OrgRole::Viewer).await,
        Err(AuthorityError::OrganizationSuspended)
    ));
    grant(&svc, &pool, owner, ws, membership(false)).await;
    assert!(matches!(
        change_group(&svc, &pool, owner, ws, membership(true)).await,
        Err(AuthorityError::OrganizationSuspended)
    ));
}

async fn principal_id(pool: &PgPool, scope: WorkspaceScope, account: Uuid) -> Uuid {
    sqlx::query_scalar(
        "SELECT p.id FROM principals p JOIN members m ON (m.organization_id, m.workspace_id, m.id) = (p.organization_id, p.workspace_id, p.member_id)
         WHERE p.organization_id = $1 AND p.workspace_id = $2 AND m.account_id = $3",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(account).fetch_one(pool).await.unwrap()
}

async fn audit_outcomes(
    pool: &PgPool,
    org: Uuid,
    target: Uuid,
) -> Vec<(String, Option<Uuid>, Option<Value>)> {
    sqlx::query_as("SELECT operation, workspace_id, details FROM audit_events WHERE organization_id = $1 AND target_id = $2 ORDER BY operation")
        .bind(org).bind(target).fetch_all(pool).await.unwrap()
}

#[tokio::test]
async fn group_audit_records_only_changed_memberships_with_exact_outcomes() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let org = ws.organization_id;
    let other = workspace(&svc, &pool, owner, org, DefaultAccess::Write).await;
    let group = default_group(&pool, ws).await;
    let principal = principal_id(&pool, ws, owner).await;
    let membership = |present| GroupChange::Membership {
        group,
        principal,
        present,
    };
    // Bootstrap already enrolled this principal. Only one real remove and one real add follow.
    for change in [
        membership(true),
        membership(false),
        membership(false),
        membership(true),
        membership(true),
    ] {
        grant(&svc, &pool, owner, ws, change).await;
    }
    grant(&svc, &pool, owner, other, membership(false)).await;
    let ghost = Uuid::new_v4();
    grant(
        &svc,
        &pool,
        owner,
        ws,
        GroupChange::Membership {
            group: ghost,
            principal,
            present: false,
        },
    )
    .await;
    assert_eq!(audit_outcomes(&pool, org, ghost).await, vec![]);
    let on_ws = |operation: &str, details| (operation.to_owned(), Some(ws.workspace_id), details);
    let principal_detail = json!({"principal_id": principal.to_string()});
    assert_eq!(
        audit_outcomes(&pool, org, group).await,
        vec![
            on_ws("group.member.add", Some(principal_detail.clone())),
            on_ws("group.member.remove", Some(principal_detail)),
        ]
    );
}

#[tokio::test]
async fn member_and_default_access_audit_records_only_state_transitions() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let member = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let org = ws.organization_id;
    change_org_member(&svc, &pool, owner, org, member, None)
        .await
        .unwrap();
    for _ in 0..2 {
        set_org(&svc, &pool, owner, org, member, OrgRole::Member)
            .await
            .unwrap();
        set_member(&svc, &pool, owner, ws, member, Some(WorkspaceRole::Member))
            .await
            .unwrap();
        let mut tx = authority_transaction(&pool).await;
        svc.set_default_access(&mut tx, caller(owner), ws, DefaultAccess::None)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let principal = principal_id(&pool, ws, member).await;
    for _ in 0..2 {
        set_member(&svc, &pool, owner, ws, member, None)
            .await
            .unwrap();
        change_org_member(&svc, &pool, owner, org, member, None)
            .await
            .unwrap();
    }
    assert_eq!(
        audit_outcomes(&pool, org, member).await,
        vec![
            ("organization.member.remove".into(), None, None),
            (
                "organization.member.set".into(),
                None,
                Some(json!({"role": "member"}))
            ),
        ]
    );
    assert_eq!(
        audit_outcomes(&pool, org, principal).await,
        vec![
            (
                "workspace.member.remove".into(),
                Some(ws.workspace_id),
                None
            ),
            (
                "workspace.member.set".into(),
                Some(ws.workspace_id),
                Some(json!({"role": "member"}))
            ),
        ]
    );
    assert_eq!(
        audit_outcomes(&pool, org, ws.workspace_id).await,
        vec![(
            "workspace.default_access.set".into(),
            Some(ws.workspace_id),
            Some(json!({"default_access": "none"}))
        ),]
    );
}

async fn organization_role(pool: &PgPool, org: Uuid, account: Uuid) -> OrgRole {
    sqlx::query_scalar("SELECT role FROM organization_members WHERE organization_id = $1 AND account_id = $2 AND active")
        .bind(org).bind(account).fetch_one(pool).await.unwrap()
}

#[tokio::test]
async fn owner_handoff_and_workspace_delete_require_live_roles() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let next = account(&pool).await;
    let scope = team(&svc, &pool, owner).await;
    let org = scope.organization_id;
    set_org(&svc, &pool, owner, org, next, OrgRole::Admin)
        .await
        .unwrap();
    assert!(matches!(
        set_org(&svc, &pool, next, org, owner, OrgRole::Member).await,
        Err(AuthorityError::Denied)
    ));
    assert!(matches!(
        change_org_with_caller(
            &svc,
            &pool,
            caller(owner),
            org,
            owner,
            Some(OrgRole::Member)
        )
        .await,
        Err(AuthorityError::LastOrgOwner)
    ));
    change_org_with_caller(&svc, &pool, caller(owner), org, next, Some(OrgRole::Owner))
        .await
        .unwrap();
    assert_eq!(organization_role(&pool, org, owner).await, OrgRole::Owner);
    assert_eq!(organization_role(&pool, org, next).await, OrgRole::Owner);
    change_org_with_caller(&svc, &pool, caller(next), org, owner, Some(OrgRole::Viewer))
        .await
        .unwrap();
    assert_eq!(organization_role(&pool, org, owner).await, OrgRole::Viewer);
    let ws = workspace(&svc, &pool, next, org, DefaultAccess::None).await;
    let mut denied_tx = authority_transaction(&pool).await;
    assert!(matches!(
        svc.set_workspace_lifecycle(
            &mut denied_tx,
            caller(owner),
            ws,
            WorkspaceLifecycle::Delete
        )
        .await,
        Err(AuthorityError::Denied)
    ));
    denied_tx.rollback().await.unwrap();
    let mut tx = authority_transaction(&pool).await;
    svc.set_workspace_lifecycle(&mut tx, caller(next), ws, WorkspaceLifecycle::Delete)
        .await
        .unwrap()
        .commit(tx, &svc)
        .await
        .unwrap();
}

#[tokio::test]
async fn implicit_organization_authority_has_scoped_audit_and_invite_replay() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let admin = account(&pool).await;
    let local_admin = account(&pool).await;
    let open = team(&svc, &pool, owner).await;
    let org = open.organization_id;
    set_org(&svc, &pool, owner, org, admin, OrgRole::Admin)
        .await
        .unwrap();
    set_org(&svc, &pool, owner, org, local_admin, OrgRole::Member)
        .await
        .unwrap();
    let private = workspace(&svc, &pool, owner, org, DefaultAccess::None).await;
    // Remove the creator's local membership to exercise the account fallback for both admins.
    set_member(&svc, &pool, owner, private, owner, None)
        .await
        .unwrap();
    set_member(
        &svc,
        &pool,
        admin,
        private,
        local_admin,
        Some(WorkspaceRole::Admin),
    )
    .await
    .unwrap();
    for actor in [owner, admin, local_admin] {
        for action in [
            WorkspaceAction::Read,
            WorkspaceAction::Write,
            WorkspaceAction::ManagePolicy,
        ] {
            allow(&svc, &pool, actor, private, action).await.unwrap();
        }
        assert_workspace_invite_actor(&svc, &pool, actor, private, actor != local_admin).await;
    }
}

async fn assert_workspace_invite_actor(
    svc: &Authority,
    pool: &PgPool,
    actor: Uuid,
    scope: WorkspaceScope,
    account_attribution: bool,
) {
    let request = invite(
        InviteScope::Workspace(scope),
        WorkspaceRole::Admin,
        "shared-key",
        1,
    );
    let original = mint(svc, pool, actor, request).await.unwrap();
    let replay = mint(svc, pool, actor, request).await.unwrap();
    assert_eq!(replay.id, original.id);
    assert!(replay.token.is_none());
    revoke(svc, pool, actor, request.scope, original.id).await;
    let expected = if account_attribution {
        (Some(actor), None)
    } else {
        (None, Some(principal_id(pool, scope, actor).await))
    };
    let audit: Vec<(Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "SELECT actor_account_id, actor_principal_id FROM audit_events WHERE organization_id = $1 AND workspace_id = $2 AND target_id = $3",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(original.id).fetch_all(pool).await.unwrap();
    assert_eq!(audit, vec![expected, expected]);
    let record: (Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "SELECT actor_account_id, actor_principal_id FROM idempotency_records WHERE organization_id = $1 AND workspace_id = $2 AND result_id = $3",
    ).bind(scope.organization_id).bind(scope.workspace_id).bind(original.id).fetch_one(pool).await.unwrap();
    assert_eq!(record, expected);
}

#[tokio::test]
async fn workspace_default_access_applies_to_members_without_local_roles() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let member = account(&pool).await;
    let viewer = account(&pool).await;
    let writable = team(&svc, &pool, owner).await;
    let org = writable.organization_id;
    set_org(&svc, &pool, owner, org, member, OrgRole::Member)
        .await
        .unwrap();
    set_org(&svc, &pool, owner, org, viewer, OrgRole::Viewer)
        .await
        .unwrap();
    allow(&svc, &pool, member, writable, WorkspaceAction::Write)
        .await
        .unwrap();
    allow(&svc, &pool, viewer, writable, WorkspaceAction::Read)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, viewer, writable, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    let readable = workspace(&svc, &pool, owner, org, DefaultAccess::Read).await;
    let private = workspace(&svc, &pool, owner, org, DefaultAccess::None).await;
    for account in [member, viewer] {
        allow(&svc, &pool, account, readable, WorkspaceAction::Read)
            .await
            .unwrap();
        assert!(matches!(
            allow(&svc, &pool, account, readable, WorkspaceAction::Write).await,
            Err(AuthorityError::Denied)
        ));
        assert!(matches!(
            allow(&svc, &pool, account, private, WorkspaceAction::Discover).await,
            Err(AuthorityError::Denied)
        ));
    }
    set_member(
        &svc,
        &pool,
        owner,
        private,
        viewer,
        Some(WorkspaceRole::Viewer),
    )
    .await
    .unwrap();
    allow(&svc, &pool, viewer, private, WorkspaceAction::Read)
        .await
        .unwrap();
    assert!(matches!(
        allow(&svc, &pool, viewer, private, WorkspaceAction::Write).await,
        Err(AuthorityError::Denied)
    ));
    set_member(
        &svc,
        &pool,
        owner,
        readable,
        member,
        Some(WorkspaceRole::Admin),
    )
    .await
    .unwrap();
    allow(&svc, &pool, member, readable, WorkspaceAction::Write)
        .await
        .unwrap();
}

#[tokio::test]
async fn normalized_account_email_may_be_duplicate_or_missing() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let mut tx = authority_transaction(&pool).await;
    let a = Authority::register_account(&mut tx, Some(" Same@Example.Test "), "A")
        .await
        .unwrap();
    let b = Authority::register_account(&mut tx, Some("same@example.test"), "B")
        .await
        .unwrap();
    let c = Authority::register_account(&mut tx, None, "C")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_ne!(a, b);
    let actual: Vec<Option<String>> =
        sqlx::query_scalar("SELECT email FROM accounts WHERE id = ANY($1) ORDER BY display_name")
            .bind([a, b, c].as_slice())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        actual,
        vec![
            Some("same@example.test".into()),
            Some("same@example.test".into()),
            None
        ]
    );
}

#[tokio::test]
async fn billable_workspace_assignments_and_invites_upgrade_viewers_under_seat_limit() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization).with_quota_policy(AuthorityLimits {
        billable_seats: Some(2),
        workspaces: None,
        ..AuthorityLimits::default()
    });
    let owner = account(&pool).await;
    let target = account(&pool).await;
    let full = account(&pool).await;
    for role in [WorkspaceRole::Member, WorkspaceRole::Admin] {
        for invite_path in [false, true] {
            let ws = team(&svc, &pool, owner).await;
            let org = ws.organization_id;
            for account in [target, full] {
                set_org(&svc, &pool, owner, org, account, OrgRole::Viewer)
                    .await
                    .unwrap();
            }
            if invite_path {
                let token = mint(
                    &svc,
                    &pool,
                    owner,
                    invite(InviteScope::Workspace(ws), role, "upgrade", 2),
                )
                .await
                .unwrap()
                .token
                .unwrap();
                assert!(redeem(&svc, &pool, target, &token).await.unwrap().applied);
                assert!(matches!(
                    redeem(&svc, &pool, full, &token).await,
                    Err(AuthorityError::QuotaExceeded { .. })
                ));
            } else {
                set_member(&svc, &pool, owner, ws, target, Some(role))
                    .await
                    .unwrap();
                assert!(matches!(
                    set_member(&svc, &pool, owner, ws, full, Some(role)).await,
                    Err(AuthorityError::QuotaExceeded { .. })
                ));
            }
            assert_eq!(organization_role(&pool, org, target).await, OrgRole::Member);
            assert_eq!(organization_role(&pool, org, full).await, OrgRole::Viewer);
            let members: Vec<(Uuid, WorkspaceRole)> = sqlx::query_as("SELECT account_id, role FROM members WHERE organization_id = $1 AND workspace_id = $2 AND account_id = ANY($3) AND active")
                .bind(org).bind(ws.workspace_id).bind([target, full].as_slice()).fetch_all(&pool).await.unwrap();
            assert_eq!(members, vec![(target, role)]);
        }
    }
}

#[tokio::test]
async fn existing_members_can_redeem_admin_invites_in_either_scope() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization).with_quota_policy(AuthorityLimits {
        billable_seats: Some(2),
        workspaces: None,
        ..AuthorityLimits::default()
    });
    let owner = account(&pool).await;
    let member = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let org = ws.organization_id;
    set_org(&svc, &pool, owner, org, member, OrgRole::Member)
        .await
        .unwrap();
    set_member(&svc, &pool, owner, ws, member, Some(WorkspaceRole::Member))
        .await
        .unwrap();
    for scope in [InviteScope::Workspace(ws), InviteScope::Organization(org)] {
        let token = mint(
            &svc,
            &pool,
            owner,
            invite(scope, WorkspaceRole::Admin, "upgrade", 1),
        )
        .await
        .unwrap()
        .token
        .unwrap();
        assert!(redeem(&svc, &pool, member, &token).await.unwrap().applied);
        if scope == InviteScope::Workspace(ws) {
            assert_eq!(organization_role(&pool, org, member).await, OrgRole::Member);
            allow(&svc, &pool, member, ws, WorkspaceAction::ManageMembers)
                .await
                .unwrap();
        } else {
            assert_eq!(organization_role(&pool, org, member).await, OrgRole::Admin);
        }
    }
}

#[tokio::test]
async fn invite_retry_namespace_survives_changes_in_local_admin_membership() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let svc = Authority::new(TenancyMode::MultiOrganization);
    let owner = account(&pool).await;
    let ws = team(&svc, &pool, owner).await;
    let scope = InviteScope::Workspace(ws);
    let with_principal = invite(scope, WorkspaceRole::Viewer, "principal", 0);
    let principal_invite = mint(&svc, &pool, owner, with_principal).await.unwrap();
    set_member(&svc, &pool, owner, ws, owner, None)
        .await
        .unwrap();
    let with_account = invite(scope, WorkspaceRole::Viewer, "account", 0);
    let account_invite = mint(&svc, &pool, owner, with_account).await.unwrap();
    assert_mint_retry(&svc, &pool, owner, with_principal, principal_invite.id).await;
    set_member(&svc, &pool, owner, ws, owner, Some(WorkspaceRole::Admin))
        .await
        .unwrap();
    assert_mint_retry(&svc, &pool, owner, with_account, account_invite.id).await;
}

async fn assert_mint_retry(
    svc: &Authority,
    pool: &PgPool,
    owner: Uuid,
    request: InviteMint<'_>,
    expected_id: Uuid,
) {
    let retry = mint(svc, pool, owner, request).await.unwrap();
    assert_eq!(retry.id, expected_id);
    assert!(retry.token.is_none());
    let changed = InviteMint {
        bounds: InviteBounds {
            max_uses: Some(1),
            ..request.bounds
        },
        ..request
    };
    assert!(matches!(
        mint(svc, pool, owner, changed).await,
        Err(AuthorityError::IdempotencyConflict)
    ));
}

pub(crate) struct OwnerJournal {
    pub(crate) reject: bool,
}

impl QuotaPolicy for OwnerJournal {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
    }

    fn check_organization_owner<'a>(
        &'a self,
        db: &'a mut PgConnection,
        org: Uuid,
        account: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query("INSERT INTO extension_owner_grants VALUES ($1, $2)")
                .bind(org)
                .bind(account)
                .execute(db)
                .await?;
            if self.reject {
                return Err(AuthorityError::Denied);
            }
            Ok(())
        })
    }
}

pub(crate) async fn install_owner_journal(pool: &PgPool) {
    sqlx::query(
        "CREATE TABLE extension_owner_grants (organization_id uuid, account_id uuid,
            PRIMARY KEY (organization_id, account_id))",
    )
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn owner_promotion_commits_or_rolls_back_extension_accounting_with_the_role() {
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    install_owner_journal(&pool).await;
    let service = Authority::new(TenancyMode::MultiOrganization)
        .with_quota_policy(OwnerJournal { reject: false });
    let owner = account(&pool).await;
    let target = account(&pool).await;
    let org = team(&service, &pool, owner).await.organization_id;
    set_org(&service, &pool, owner, org, target, OrgRole::Member)
        .await
        .unwrap();
    let grants = "SELECT count(*) FROM extension_owner_grants";
    for commit in [false, true] {
        let mut tx = authority_transaction(&pool).await;
        service
            .set_organization_member(&mut tx, caller(owner), org, target, Some(OrgRole::Owner))
            .await
            .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(grants)
                .fetch_one(&mut *tx)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(grants)
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        assert_eq!(organization_role(&pool, org, target).await, OrgRole::Member);
        if commit {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
            assert_eq!(
                sqlx::query_scalar::<_, i64>(grants)
                    .fetch_one(&pool)
                    .await
                    .unwrap(),
                0
            );
            assert_eq!(organization_role(&pool, org, target).await, OrgRole::Member);
        }
    }
    // The journal uses a plain INSERT, so a repeated Owner grant would fail.
    set_org(&service, &pool, owner, org, target, OrgRole::Owner)
        .await
        .unwrap();
    assert_eq!(organization_role(&pool, org, target).await, OrgRole::Owner);
    let recorded: (Uuid, Uuid) =
        sqlx::query_as("SELECT organization_id, account_id FROM extension_owner_grants")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(recorded, (org, target));
}

pub(crate) struct OwnerAllowance;

impl QuotaPolicy for OwnerAllowance {
    fn limits<'a>(
        &'a self,
        _: &'a mut PgConnection,
        _: Uuid,
    ) -> AuthorityFuture<'a, AuthorityLimits> {
        Box::pin(std::future::ready(Ok(AuthorityLimits::default())))
    }

    fn check_organization_creation<'a>(
        &'a self,
        db: &'a mut PgConnection,
        account: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        owner_allowance(db, account)
    }

    fn check_organization_owner<'a>(
        &'a self,
        db: &'a mut PgConnection,
        _: Uuid,
        account: Uuid,
    ) -> AuthorityFuture<'a, ()> {
        owner_allowance(db, account)
    }
}

fn owner_allowance(db: &mut PgConnection, account: Uuid) -> AuthorityFuture<'_, ()> {
    Box::pin(async move {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM organization_members WHERE account_id=$1 AND active AND role='owner'")
            .bind(account).fetch_one(db).await?;
        if count >= 1 {
            return Err(AuthorityError::AccountQuotaExceeded {
                details: Box::new(owlspace_types::auth::QuotaExceeded {
                    scope: "account".into(),
                    metric: "organization_ownership".into(),
                    limit: 1,
                    current: Some(count),
                    manage_url: Some("/account/organization-ownership".into()),
                }),
            });
        }
        Ok(())
    })
}

#[tokio::test]
async fn account_owner_admission_serializes_creation_and_promotion() {
    use axum::response::IntoResponse as _;
    let Some((_db, _, pool)) = postgres_migrated().await else {
        return;
    };
    let service = Authority::new(TenancyMode::MultiOrganization).with_quota_policy(OwnerAllowance);
    let owner = account(&pool).await;
    let team = team(&service, &pool, owner).await;
    let concurrent_creator = account(&pool).await;
    let candidate = account(&pool).await;
    let mut tx = authority_transaction(&pool).await;
    service
        .set_organization_member(
            &mut tx,
            caller(owner),
            team.organization_id,
            candidate,
            Some(OrgRole::Member),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let service = &service;
    let pool = &pool;
    let create = |id| async move {
        let mut tx = authority_transaction(pool).await;
        let result = service
            .create_organization(&mut tx, caller(id), "Independent")
            .await;
        if result.is_ok() {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
        result.map(|_| ())
    };
    let promote = async {
        let mut tx = authority_transaction(pool).await;
        let result = service
            .set_organization_member(
                &mut tx,
                caller(owner),
                team.organization_id,
                candidate,
                Some(OrgRole::Owner),
            )
            .await;
        if result.is_ok() {
            tx.commit().await.unwrap();
        } else {
            tx.rollback().await.unwrap();
        }
        result
    };
    let creations = tokio::join!(create(concurrent_creator), create(concurrent_creator));
    let creation_and_promotion = tokio::join!(create(candidate), promote);
    for ((left, right), right_promotes_another_account) in
        [(creations, false), (creation_and_promotion, true)]
    {
        let (error, redacted) = match (left, right) {
            (Ok(()), Err(error)) => (error, right_promotes_another_account),
            (Err(error), Ok(())) => (error, false),
            result => panic!("expected exactly one admission: {result:?}"),
        };
        assert!(matches!(error, AuthorityError::AccountQuotaExceeded { .. }));
        let response = owlspace_server::auth::AuthError::from(error).into_response();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body = common::auth::expect(response, axum::http::StatusCode::CONFLICT).await;
        assert_eq!(body["code"], "quota_exceeded");
        assert_eq!(body["scope"], "account");
        if redacted {
            assert!(body.get("current").is_none());
            assert!(body.get("manage_url").is_none());
        } else {
            assert_eq!(body["current"], 1);
            assert_eq!(body["manage_url"], "/account/organization-ownership");
        }
        assert!(!body.to_string().contains(&team.organization_id.to_string()));
    }
    let mut tx = authority_transaction(pool).await;
    service
        .set_organization_member(
            &mut tx,
            caller(owner),
            team.organization_id,
            owner,
            Some(OrgRole::Owner),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
}
