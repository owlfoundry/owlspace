use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{
        ConnectInfo, DefaultBodyLimit, FromRef, FromRequestParts, Path, Query, RawQuery, Request,
        State,
    },
    http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, post},
};
use owlspace_types::{
    TenancyMode,
    auth::{
        AccountChangeRequest, AccountPage, AccountStatus, AccountSummary, HumanAccount,
        InviteAcceptance, InviteRegistration, LocalRegistration, LocalSetup, OwlAuthLogin,
        OwlAuthLoginRequest, OwlAuthPublicConfig, PasswordChange, PasswordLogin,
        PasswordResetCompletion, PatExchange, PatRequest,
    },
};
use uuid::Uuid;

use super::{
    AccountChange, AuthError, AuthService, BrowserSessionCookie, Result, Secret, SessionAuthMethod,
    owlauth::{CALLBACK, CallbackFailure, PENDING_COOKIE_MAX_AGE},
    session::{COOKIE, NewSession, SESSION_BINDING_COOKIE, VerifiedSession, cookie},
};

const OWLAUTH_PENDING: &str = "__Host-owlspace-owlauth-pending";
const SESSION_COOKIE_MAX_AGE: u32 = 7 * 24 * 60 * 60;
// A replacement outlives both the old session's remaining window and a renewal
// admitted before that session expired. Its own credential may expire sooner.
const SESSION_BINDING_MAX_AGE: u32 = 2 * SESSION_COOKIE_MAX_AGE;

/// Exact configured public Origin proof for a Browser request or upgrade.
/// This is independent of the HTTP Host and forwarded headers.
pub struct ExactOrigin;

/// Ordinary BFF mutation proof: exact Origin, live session, and matching CSRF.
/// Recheck the session and current authority in the write transaction.
pub struct BrowserMutation(pub VerifiedSession);

struct SetupPending;
struct PasswordMutation(VerifiedSession);

impl<S: Send + Sync> FromRequestParts<S> for ExactOrigin
where
    AuthService: FromRef<S>,
{
    type Rejection = AuthError;
    fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> impl Future<Output = Result<Self>> + Send {
        let service = AuthService::from_ref(state);
        let mut origins = parts.headers.get_all(header::ORIGIN).iter();
        std::future::ready(
            if origins
                .next()
                .is_some_and(|origin| origin.as_bytes() == service.state.origin.as_bytes())
                && origins.next().is_none()
            {
                Ok(Self)
            } else {
                Err(AuthError::BrowserProof)
            },
        )
    }
}

impl<S: Send + Sync> FromRequestParts<S> for VerifiedSession
where
    AuthService: FromRef<S>,
{
    type Rejection = AuthError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let session = AuthService::from_ref(state)
            .authenticate(&parts.headers)
            .await?;
        if session.must_change_password {
            return Err(AuthError::PasswordChangeRequired);
        }
        Ok(session)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for BrowserMutation
where
    AuthService: FromRef<S>,
{
    type Rejection = AuthError;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        ExactOrigin::from_request_parts(parts, state).await?;
        let session = VerifiedSession::from_request_parts(parts, state).await?;
        session.require_csrf(&parts.headers)?;
        Ok(Self(session))
    }
}

impl FromRequestParts<AuthService> for PasswordMutation {
    type Rejection = AuthError;
    async fn from_request_parts(parts: &mut Parts, state: &AuthService) -> Result<Self> {
        ExactOrigin::from_request_parts(parts, state).await?;
        let session = state.authenticate(&parts.headers).await?;
        session.require_csrf(&parts.headers)?;
        Ok(Self(session))
    }
}

impl FromRequestParts<AuthService> for SetupPending {
    type Rejection = AuthError;
    async fn from_request_parts(_: &mut Parts, state: &AuthService) -> Result<Self> {
        if state.setup_pending().await? {
            Ok(Self)
        } else {
            Err(AuthError::NotFound)
        }
    }
}

// The socket address comes from Axum's listener, not forwarding headers.
// In-process routers have a deterministic fallback local to this service.
pub(crate) struct Source(pub(crate) super::rate_limit::Key);

impl<S: Send + Sync> FromRequestParts<S> for Source {
    type Rejection = std::convert::Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = std::result::Result<Self, Self::Rejection>> + Send {
        let ip = parts
            .extensions
            .get::<ConnectInfo<std::net::SocketAddr>>()
            .map(|ConnectInfo(peer)| peer.ip().to_canonical());
        std::future::ready(Ok(Self(super::rate_limit::Key::Source(ip))))
    }
}

impl AuthService {
    pub(crate) fn routes(
        &self,
        secret: &crate::config::SecretValue,
        jobs: crate::jobs::JobRunner,
        files: Option<&crate::files::SpaceFiles>,
        discovery: crate::BrowserDiscovery,
    ) -> Result<Router> {
        use crate::files::{
            download::DownloadSigner,
            http::{self as file_http, Surface},
        };
        let download_signer = DownloadSigner::new(secret);
        let mut browser = super::oauth::browser_routes()
            .route("/auth/owlauth/config", get(owlauth_config))
            .route(
                "/auth/session",
                get(super::administration::read_session)
                    .layer(Extension(discovery))
                    .delete(logout),
            )
            .route("/auth/session/renew", post(renew_session))
            .route("/accounts/{account}/avatar", get(super::avatar::get))
            .merge(super::administration::routes(self.state.tenancy))
            .route("/auth/invite", post(accept_invite))
            .route(
                "/organizations/{org}/pat-credentials",
                get(list_credentials),
            )
            .route("/organizations/{org}/pats/{id}", delete(revoke_pat))
            .route(
                "/organizations/{org}/pat-exchange-codes/{id}",
                delete(cancel_code),
            )
            .route("/pats", post(mint_pat))
            .route("/pat-exchange-codes", post(mint_code))
            .merge(Self::browser_fleet_routes())
            .merge(crate::fleet::cloud_http::browser_routes())
            .merge(crate::feed::routes())
            .merge(super::webhooks::routes())
            .merge(super::dispatch::routes(Surface::Browser))
            .merge(crate::channels::http::routes(Surface::Browser, files))
            .merge(crate::kanban::http::routes(Surface::Browser, files))
            .merge(crate::kanban::http::chat_attachments::routes(
                Surface::Browser,
                files,
                &download_signer,
            ))
            .merge(file_http::routes(Surface::Browser, files, &download_signer));
        let mut routes = Self::machine_fleet_routes()
            .merge(super::oauth::routes(&self.state.base_path))
            .merge(super::dispatch::routes(Surface::Machine))
            .route("/api/machine/pat-exchange", post(exchange_pat))
            .route("/api/machine/whoami", get(super::identity::http))
            .merge(crate::fleet::directory::routes())
            .merge(crate::feed::machine_routes())
            .merge(file_http::routes(Surface::Machine, files, &download_signer))
            .merge(crate::channels::http::routes(Surface::Machine, files))
            .merge(crate::kanban::http::routes(Surface::Machine, files))
            .merge(crate::kanban::http::chat_attachments::routes(
                Surface::Machine,
                files,
                &download_signer,
            ));
        if let Some(files) = files {
            routes = routes.merge(crate::files::download::local_downloads(
                files,
                download_signer,
            ));
        }
        if self.state.local_password.enabled() {
            browser = browser
                .route("/setup", get(setup_available).post(setup))
                .route("/auth/login", post(login))
                .route("/auth/signup", post(signup))
                .route("/auth/invite-registration", post(invite_registration))
                .route("/auth/change-password", post(change_password))
                .route("/auth/reset-password", post(complete_reset))
                .route("/accounts", post(owner_create))
                .route("/accounts/{account}/password-reset", post(issue_reset));
        }
        if self.state.tenancy == TenancyMode::SingleOrganization {
            browser = browser
                .route("/accounts", get(list_accounts))
                .route("/accounts/{account}/disable", post(disable))
                .route("/accounts/{account}/restore", post(restore))
                .route(
                    "/accounts/{account}/revoke-sessions",
                    post(revoke_all_sessions),
                );
        }
        if self.state.owlauth.is_some() {
            browser = browser.route("/auth/owlauth/login", post(start_owlauth));
            routes = routes
                .route(CALLBACK, get(owlauth_callback))
                .route("/api/webhooks/owlauth", post(webhook));
        }
        Ok(routes
            .merge(crate::fleet::cloud_http::public_routes())
            .nest("/api/browser", browser)
            .layer(Extension(super::oauth::OAuth::new(secret)?))
            .layer(Extension(crate::feed::Feed::new(secret, jobs)))
            .layer(DefaultBodyLimit::max(64 * 1024))
            .layer(middleware::from_fn(no_store))
            .with_state(self.clone()))
    }
}

pub(crate) const CONTENT_JSON_LIMIT: DefaultBodyLimit = DefaultBodyLimit::max(2 * 1024 * 1024);

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    if response
        .extensions()
        .get::<super::avatar::PrivateAvatar>()
        .is_none()
    {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

fn set_cookie(headers: &mut HeaderMap, name: &str, value: &str, age: u32) -> Result<()> {
    let value = format!("{name}={value}; Max-Age={age}; Path=/; HttpOnly; Secure; SameSite=Lax");
    headers.append(
        header::SET_COOKIE,
        HeaderValue::from_str(&value).map_err(|_| AuthError::Internal)?,
    );
    Ok(())
}

fn session_cookie_age(expires_at: time::OffsetDateTime) -> u32 {
    let remaining = (expires_at - time::OffsetDateTime::now_utc()).whole_seconds();
    u32::try_from(remaining.clamp(0, i64::from(SESSION_COOKIE_MAX_AGE)))
        .expect("cookie age is bounded by SESSION_COOKIE_MAX_AGE")
}

fn write_session_cookie(
    response: &mut Response,
    value: &str,
    change: BrowserSessionCookie,
) -> Result<()> {
    let age = match change {
        BrowserSessionCookie::Issued { max_age_secs, .. }
        | BrowserSessionCookie::Renewed { max_age_secs, .. } => max_age_secs,
        BrowserSessionCookie::Cleared => 0,
    };
    set_cookie(response.headers_mut(), COOKIE, value, age)?;
    response.extensions_mut().insert(change);
    Ok(())
}

fn set_login_cookies(
    response: &mut Response,
    secret: &Secret,
    account_id: Uuid,
    max_age_secs: u32,
    method: SessionAuthMethod,
) -> Result<()> {
    write_session_cookie(
        response,
        &secret.encode(""),
        BrowserSessionCookie::Issued {
            account_id,
            max_age_secs,
            method,
        },
    )?;
    set_cookie(
        response.headers_mut(),
        SESSION_BINDING_COOKIE,
        secret
            .id
            .as_hyphenated()
            .encode_lower(&mut Uuid::encode_buffer()),
        SESSION_BINDING_MAX_AGE,
    )
}

async fn setup_available(_: SetupPending) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn setup(
    State(service): State<AuthService>,
    _: SetupPending,
    _: ExactOrigin,
    source: Source,
    Json(input): Json<LocalSetup>,
) -> Result<impl IntoResponse> {
    service.state.limiter.check("setup", source.0, 10)?;
    let account_id = service.bootstrap(input).await?;
    Ok((StatusCode::CREATED, Json(HumanAccount { account_id })))
}

fn establish(session: NewSession) -> Result<Response> {
    let (secret, body) = session.into_session();
    let account_id = body.account_id;
    let mut response = Json(body).into_response();
    set_login_cookies(
        &mut response,
        &secret,
        account_id,
        SESSION_COOKIE_MAX_AGE,
        SessionAuthMethod::Password,
    )?;
    Ok(response)
}

async fn login(
    State(service): State<AuthService>,
    _: ExactOrigin,
    source: Source,
    headers: HeaderMap,
    Json(input): Json<PasswordLogin>,
) -> Result<impl IntoResponse> {
    service.state.limiter.check("login", source.0, 10)?;
    let prior = service.replaced_session(&headers).await?;
    let session = service.login(input, prior).await?;
    establish(session)
}

async fn signup(
    State(service): State<AuthService>,
    _: ExactOrigin,
    source: Source,
    headers: HeaderMap,
    Json(input): Json<LocalRegistration>,
) -> Result<impl IntoResponse> {
    service.state.limiter.check("signup", source.0, 5)?;
    let prior = service.replaced_session(&headers).await?;
    let session = service.signup(input, None, prior).await?;
    establish(session)
}

async fn invite_registration(
    State(service): State<AuthService>,
    _: ExactOrigin,
    source: Source,
    headers: HeaderMap,
    Json(input): Json<InviteRegistration>,
) -> Result<impl IntoResponse> {
    service
        .state
        .limiter
        .check("invite-registration", source.0, 30)?;
    let prior = service.replaced_session(&headers).await?;
    let session = service
        .signup(input.registration, Some(&input.token), prior)
        .await?;
    establish(session)
}

async fn accept_invite(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(input): Json<InviteAcceptance>,
) -> Result<StatusCode> {
    service.accept_invite(&session, &input.token).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn renew_session(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    let proof = cookie(&headers, COOKIE).ok_or(AuthError::Unauthorized)?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    let renewal = service.renew_idle_session(&session).await?;
    if let Some(expires_at) = renewal.cookie_expires_at {
        write_session_cookie(
            &mut response,
            proof,
            BrowserSessionCookie::Renewed {
                account_id: session.account_id(),
                max_age_secs: session_cookie_age(expires_at),
            },
        )?;
    }
    if let Some(delay) = renewal.retry_after_ms {
        response
            .headers_mut()
            .insert("x-owlspace-renew-after-ms", HeaderValue::from(delay));
    }
    Ok(response)
}

async fn logout(
    State(service): State<AuthService>,
    PasswordMutation(session): PasswordMutation,
) -> Result<impl IntoResponse> {
    service.logout(&session).await?;
    let mut response = revocation_response(StatusCode::NO_CONTENT);
    write_session_cookie(&mut response, "", BrowserSessionCookie::Cleared)?;
    set_cookie(response.headers_mut(), OWLAUTH_PENDING, "", 0)?;
    Ok(response)
}

async fn owner_create(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(input): Json<LocalRegistration>,
) -> Result<impl IntoResponse> {
    let account_id = service.owner_add_account(&session, input).await?;
    Ok((StatusCode::CREATED, Json(HumanAccount { account_id })))
}

async fn change_password(
    State(service): State<AuthService>,
    PasswordMutation(session): PasswordMutation,
    Json(input): Json<PasswordChange>,
) -> Result<impl IntoResponse> {
    service.change_password(&session, input).await?;
    let mut response = revocation_response(StatusCode::NO_CONTENT);
    write_session_cookie(&mut response, "", BrowserSessionCookie::Cleared)?;
    Ok(response)
}

async fn issue_reset(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(account): Path<Uuid>,
) -> Result<impl IntoResponse> {
    Ok((
        StatusCode::CREATED,
        Json(service.issue_reset(&session, account).await?),
    ))
}

#[derive(serde::Deserialize)]
struct AccountListQuery {
    status: AccountStatus,
    cursor: Option<Uuid>,
    limit: Option<u16>,
}

type AccountListRow = (
    Uuid,
    String,
    crate::authority::OrgRole,
    i64,
    Option<Vec<u8>>,
);

async fn list_accounts(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Query(query): Query<AccountListQuery>,
) -> Result<Json<AccountPage>> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(AuthError::InvalidInput);
    }
    let mut tx = service.begin_read().await?;
    let org = read_fixed_owner(&service, &mut tx, &session).await?;
    let rows: Vec<AccountListRow> = sqlx::query_as(
        "SELECT a.id,a.display_name,m.role,a.access_revision,CASE WHEN a.status = 'active' THEN a.avatar_sha256 END
        FROM organization_members m JOIN accounts a ON a.id=m.account_id
        WHERE m.organization_id=$1 AND m.active AND a.status=$2 AND ($3::uuid IS NULL OR a.id>$3)
        ORDER BY a.id LIMIT $4",
    )
    .bind(org)
    .bind(match query.status {
        AccountStatus::Active => "active",
        AccountStatus::Disabled => "disabled",
    })
    .bind(query.cursor)
    .bind(i64::from(limit) + 1)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let next_cursor = (rows.len() > usize::from(limit)).then(|| rows[usize::from(limit) - 1].0);
    let items = rows
        .into_iter()
        .take(usize::from(limit))
        .map(
            |(account_id, display_name, role, revision, avatar_hash)| AccountSummary {
                avatar_url: super::avatar::url(account_id, avatar_hash.as_deref()),
                account_id,
                display_name,
                role: role.into(),
                status: query.status,
                revision,
            },
        )
        .collect();
    Ok(Json(AccountPage { items, next_cursor }))
}

async fn read_fixed_owner(
    service: &AuthService,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &VerifiedSession,
) -> Result<Uuid> {
    let caller = service.recheck_caller(tx, session).await?;
    let org = service
        .authority
        .fixed_organization(tx)
        .await?
        .ok_or(AuthError::NotFound)?
        .organization_id;
    service.require_owner(tx, caller, org).await?;
    Ok(org)
}

enum BrowserAccountChange {
    Suspend,
    Restore,
    RevokeSessions,
}

async fn change_account(
    service: AuthService,
    session: VerifiedSession,
    account: Uuid,
    change: BrowserAccountChange,
    expected_revision: i64,
) -> Result<StatusCode> {
    service
        .state
        .limiter
        .check("account-change", session.account_id(), 10)?;
    // Reject non-owners before contacting the upstream identity or exposing target state.
    let mut preflight = service.begin_read().await?;
    let org = read_fixed_owner(&service, &mut preflight, &session).await?;
    if crate::authority::org_role(&mut preflight, org, account)
        .await?
        .is_none()
    {
        return Err(AuthError::NotFound);
    }
    preflight.commit().await?;
    let change = match change {
        BrowserAccountChange::Suspend => AccountChange::Suspend,
        BrowserAccountChange::Restore => {
            AccountChange::Restore(service.prepare_reactivation(account).await?)
        }
        BrowserAccountChange::RevokeSessions => AccountChange::RevokeSessions,
    };
    let session = service.verify_provider_session(session).await?;
    let tx = service.begin().await?;
    let mut guard = service
        .fence_account_change(tx, &session, account, change)
        .await?;
    service
        .fence_fixed_account_policy(&mut guard, Some(session.account_id()))
        .await?;
    guard.commit_applied(expected_revision).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn disable(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(account): Path<Uuid>,
    Json(input): Json<AccountChangeRequest>,
) -> Result<StatusCode> {
    change_account(
        service,
        session,
        account,
        BrowserAccountChange::Suspend,
        input.expected_revision,
    )
    .await
}

async fn restore(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(account): Path<Uuid>,
    Json(input): Json<AccountChangeRequest>,
) -> Result<StatusCode> {
    change_account(
        service,
        session,
        account,
        BrowserAccountChange::Restore,
        input.expected_revision,
    )
    .await
}

async fn revoke_all_sessions(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path(account): Path<Uuid>,
    Json(input): Json<AccountChangeRequest>,
) -> Result<StatusCode> {
    change_account(
        service,
        session,
        account,
        BrowserAccountChange::RevokeSessions,
        input.expected_revision,
    )
    .await
}

async fn complete_reset(
    State(service): State<AuthService>,
    _: ExactOrigin,
    source: Source,
    Json(input): Json<PasswordResetCompletion>,
) -> Result<Response> {
    service
        .state
        .limiter
        .check("reset-complete", source.0, 30)?;
    service
        .complete_reset(&input.token, input.new_password)
        .await?;
    Ok(revocation_response(StatusCode::NO_CONTENT))
}

async fn mint_pat(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(input): Json<PatRequest>,
) -> Result<impl IntoResponse> {
    Ok((
        StatusCode::CREATED,
        Json(service.mint_pat(&session, input).await?),
    ))
}

async fn mint_code(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Json(input): Json<PatRequest>,
) -> Result<impl IntoResponse> {
    Ok((
        StatusCode::CREATED,
        Json(service.mint_exchange_code(&session, input).await?),
    ))
}

async fn list_credentials(
    State(service): State<AuthService>,
    session: VerifiedSession,
    Path(org): Path<Uuid>,
) -> Result<impl IntoResponse> {
    Ok(Json(service.list_pats(&session, org).await?))
}

async fn revoke_pat(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    service.revoke_pat(&session, org, id, false).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_code(
    State(service): State<AuthService>,
    BrowserMutation(session): BrowserMutation,
    Path((org, id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    service.revoke_pat(&session, org, id, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn exchange_pat(
    State(service): State<AuthService>,
    source: Source,
    Json(input): Json<PatExchange>,
) -> Result<impl IntoResponse> {
    service.state.limiter.check("pat-exchange", source.0, 60)?;
    Ok(Json(service.exchange_pat(&input.code).await?))
}

async fn owlauth_config(
    State(service): State<AuthService>,
    source: Source,
) -> Result<Json<OwlAuthPublicConfig>> {
    service
        .state
        .limiter
        .check("owlauth-config", source.0, 60)?;
    Ok(Json(service.owlauth_config().await?))
}

async fn start_owlauth(
    State(service): State<AuthService>,
    _: ExactOrigin,
    source: Source,
    input: Option<Json<OwlAuthLoginRequest>>,
) -> Result<impl IntoResponse> {
    service.state.limiter.check("owlauth-start", source.0, 30)?;
    let input = input.map_or_default(|Json(input)| input);
    if input.provider_key.as_ref().is_some_and(|key| {
        !(1..=64).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    }) || input.ui_locale.as_ref().is_some_and(|locale| {
        !(2..=35).contains(&locale.len())
            || !locale
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return Err(AuthError::InvalidInput);
    }
    let (hosted_url, pending) = service.start_owlauth(&input).await?;
    let mut headers = HeaderMap::new();
    set_cookie(
        &mut headers,
        OWLAUTH_PENDING,
        &pending,
        PENDING_COOKIE_MAX_AGE,
    )?;
    Ok((headers, Json(OwlAuthLogin { hosted_url })))
}

async fn owlauth_callback(
    State(service): State<AuthService>,
    headers: HeaderMap,
    source: Source,
    RawQuery(query): RawQuery,
) -> Response {
    let admission = service
        .state
        .limiter
        .check("owlauth-callback", source.0, 60);
    if let Err(error @ AuthError::RateLimited) = admission {
        return error.into_response();
    }
    let finish = async {
        admission.map_err(|_| CallbackFailure::Unrelated)?;
        let pending = cookie(&headers, OWLAUTH_PENDING).ok_or(CallbackFailure::Unrelated)?;
        let login =
            service.validate_owlauth_callback(pending, query.as_deref().unwrap_or_default())?;
        let prior = service.replaced_session(&headers).await?;
        login.ensure_fresh()?;
        let (secret, account_id, expires_at, return_to) =
            service.finish_owlauth(login, prior).await?;
        let mut response = Redirect::to(&return_to).into_response();
        set_login_cookies(
            &mut response,
            &secret,
            account_id,
            session_cookie_age(expires_at),
            SessionAuthMethod::OwlAuth,
        )?;
        Ok::<_, CallbackFailure>(response)
    }
    .await;
    let (mut response, clear_pending) = match finish {
        Ok(response) => (response, true),
        Err(failure) => (
            Redirect::to(&format!(
                "{}login?auth_error={}",
                service.state.base_path,
                failure.code()
            ))
            .into_response(),
            failure.clear_pending(),
        ),
    };
    if clear_pending {
        let _ = set_cookie(response.headers_mut(), OWLAUTH_PENDING, "", 0);
    }
    response
}

async fn webhook(
    State(service): State<AuthService>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response> {
    service.accept_webhook(&headers, &body).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn revocation_response(value: impl IntoResponse) -> Response {
    let mut response = value.into_response();
    crate::record_next_wake_at(&mut response, time::OffsetDateTime::now_utc());
    response
}
