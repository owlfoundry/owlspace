use super::*;
use sha2::{Digest, Sha256};

async fn image(app: &Router, href: &str, browser: &Browser, etag: Option<&str>) -> Response {
    let mut request = Request::get(href).header(header::COOKIE, &browser.cookie);
    if let Some(etag) = etag {
        request = request.header(header::IF_NONE_MATCH, etag);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn avatar_revalidates_authority_before_a_conditional_response() {
    let Some((_db, url, pool)) = common::postgres_migrated().await else {
        return;
    };
    let f = fixture(url, &pool).await;
    let reader = signup_without_workspace_membership(&f, "avatar-reader@example.test").await;
    let reader_id = reader.caller.account_id;
    let target = f.caller.account_id;
    let bytes = b"\x89PNG\r\n\x1a\n";
    let hash = Sha256::digest(bytes);
    let etag = "\"4c4b6a3be1314ab86138bef4314dde022e600960d8689a2c8f8631802d20dab6\"";
    sqlx::query("UPDATE accounts SET avatar_bytes=$2, avatar_mime='image/png', avatar_sha256=$3 WHERE id=$1")
        .bind(target).bind(bytes.as_slice()).bind(hash.as_slice()).execute(&pool).await.unwrap();

    let profile = expect(
        call(
            &f.app,
            Method::GET,
            &format!("{BROWSER}/auth/session"),
            Value::Null,
            Some(&f.owner),
        )
        .await,
        S::OK,
    )
    .await;
    let href = text(&profile, "avatar_url");
    assert_eq!(
        href,
        format!("{BROWSER}/accounts/{target}/avatar?v={}", &etag[1..17])
    );
    let response = image(&f.app, href, &reader.owner, None).await;
    assert_eq!(response.status(), S::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(response.headers()[header::ETAG], etag);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-cache"
    );
    assert_eq!(
        response.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
    assert_eq!(
        axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap()
            .as_ref(),
        bytes
    );
    let unchanged = image(&f.app, href, &reader.owner, Some(&format!("W/{etag}"))).await;
    assert_eq!(unchanged.status(), S::NOT_MODIFIED);
    assert_eq!(unchanged.headers()[header::ETAG], etag);
    assert_eq!(
        unchanged.headers()[header::CACHE_CONTROL],
        "private, no-cache"
    );
    assert_eq!(
        unchanged.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert!(
        axum::body::to_bytes(unchanged.into_body(), 1024)
            .await
            .unwrap()
            .is_empty()
    );

    sqlx::query("UPDATE workspaces SET default_access='none' WHERE (organization_id,id)=($1,$2)")
        .bind(f.scope.organization_id)
        .bind(f.scope.workspace_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_no_local_member(&pool, f.scope, reader_id).await;
    let hidden = image(&f.app, href, &reader.owner, Some(etag)).await;
    assert_eq!(hidden.status(), S::NOT_FOUND);
    assert_eq!(hidden.headers()[header::CACHE_CONTROL], "no-store");
    assert!(!hidden.headers().contains_key(header::ETAG));
    assert_eq!(
        image(&f.app, href, &f.owner, Some(etag)).await.status(),
        S::NOT_MODIFIED
    );

    sqlx::query(
        "UPDATE organization_members SET role='admin' WHERE (organization_id,account_id)=($1,$2)",
    )
    .bind(f.scope.organization_id)
    .bind(reader_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        image(&f.app, href, &reader.owner, Some(etag))
            .await
            .status(),
        S::NOT_MODIFIED
    );
    sqlx::query("UPDATE accounts SET status='disabled' WHERE id=$1")
        .bind(target)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        image(&f.app, href, &reader.owner, Some(etag))
            .await
            .status(),
        S::NOT_FOUND
    );
}
