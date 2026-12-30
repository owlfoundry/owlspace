use std::collections::{BTreeMap, BTreeSet};

use axum::Router;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_server::{
    SchedulerMode, ServerBuilder, ServerConfig, ServerMode,
    config::{OwlAuthConfig, PayloadStorage},
};
use owlspace_types::{
    browser_openapi_json, internal_openapi_json, machine_openapi_json, webhook_openapi_json,
    ws::{BROWSER_WS_PATH, MACHINE_WS_PATH},
};
use uuid::Uuid;

use super::common::{auth::secret, postgres_migrated};

type Route = (String, String);
const METHODS: [&str; 9] = [
    "get", "head", "delete", "options", "patch", "post", "put", "trace", "connect",
];

fn pairs(values: &[(&str, &str)]) -> BTreeSet<Route> {
    values
        .iter()
        .map(|(path, method)| ((*path).into(), (*method).into()))
        .collect()
}

// Axum exposes no route iterator. Inspect the actual mounted PathRouter in tests only.
// The separate fallback table contains the PWA and the Gateway's generic HTTP proxy;
// neither declares HTTP operations. Join the path and method tables by RouteId.
fn mounted(app: &Router) -> BTreeSet<Route> {
    let debug = format!("{app:?}");
    let (routes, rest) = debug
        .strip_prefix("Router { path_router: PathRouter { routes: {")
        .and_then(|table| table.split_once("}, node: Node { paths: {"))
        .expect("Axum path-router debug layout changed");
    let (paths, _) = rest
        .split_once("} } }, fallback_router:")
        .expect("Axum route debug layout changed");
    let paths: BTreeMap<_, String> = paths
        .split(", ")
        .map(|entry| {
            let (id, template) = entry.split_once(": ").expect("route ID and template");
            (
                id,
                serde_json::from_str(template).expect("quoted Axum route template"),
            )
        })
        .collect();
    let mut by_id = BTreeMap::new();
    for entry in routes.split("RouteId(").skip(1) {
        let (id, slots) = entry
            .split_once("): MethodRouter(MethodRouter { ")
            .expect("mounted path must have a MethodRouter");
        let (slots, _) = slots.split_once(", fallback: ").expect("Axum method slots");
        let methods: BTreeMap<_, _> = slots
            .split(", ")
            .map(|slot| slot.split_once(": ").unwrap())
            .collect();
        assert_eq!(methods.len(), METHODS.len());
        assert!(by_id.insert(format!("RouteId({id})"), methods).is_none());
    }
    assert_eq!(paths.len(), by_id.len(), "unpaired Axum routes");
    let mut result = BTreeSet::new();
    for (id, path) in paths {
        let methods = &by_id[id];
        for method in METHODS {
            match methods[method] {
                "None" => (), // Axum's implicit GET -> HEAD does not create a slot.
                "Route" | "BoxedHandler" => assert!(result.insert((path.clone(), method.into()))),
                other => panic!("unknown Axum method slot {other} for {path} {method}"),
            }
        }
    }
    result
}

fn same_routes(name: &str, actual: &BTreeSet<Route>, expected: &BTreeSet<Route>) {
    assert!(
        actual == expected,
        "{name}: documented but not mounted: {:#?}\nmounted but not documented: {:#?}",
        expected.difference(actual).collect::<Vec<_>>(),
        actual.difference(expected).collect::<Vec<_>>(),
    );
}

#[test]
fn inventories_exact_axum_routes_without_implicit_methods_or_fallbacks() {
    use axum::{http::StatusCode, routing::get};

    let router = Router::new()
        .nest(
            "/api",
            Router::new().route("/things/{id}", get(|| async {}).delete(|| async {})),
        )
        .merge(Router::new().route(
            "/ping",
            get(|| async {}).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        ))
        .fallback(|| async { StatusCode::NOT_FOUND });
    same_routes(
        "fixture",
        &mounted(&router),
        &pairs(&[
            ("/api/things/{id}", "get"),
            ("/api/things/{id}", "delete"),
            ("/ping", "get"),
            ("/ping", "head"),
        ]),
    );
}

async fn core_routers(url: String, storage: &std::path::Path) -> [Router; 2] {
    let core_config = ServerConfig {
        mode: ServerMode::Core,
        scheduler: SchedulerMode::External,
        database_url: Some(secret(url)),
        gateway_url: Some("http://127.0.0.1:3001".into()),
        internal_shared_secret: Some(secret("route-parity-test")),
        storage: Some(PayloadStorage::Local(storage.into())),
        ..ServerConfig::default()
    };
    let single = ServerBuilder::single_organization(core_config.clone())
        .build()
        .await
        .unwrap();
    let uuid = Uuid::nil().to_string();
    let multi = ServerBuilder::multi_organization(ServerConfig {
        auth_local_password_enabled: false,
        auth_owlauth_enabled: true,
        owlauth: OwlAuthConfig {
            origin: Some("https://identity.example".into()),
            project_id: Some(uuid.clone()),
            project_public_id: Some("parity-project".into()),
            application_id: Some(uuid),
            app_id: Some("parity-app".into()),
            publishable_key: Some(secret("parity-publishable")),
            server_key: Some(secret("parity-server")),
            encryption_key: Some(secret(URL_SAFE_NO_PAD.encode([1; 32]))),
            webhook_secret: Some(secret(URL_SAFE_NO_PAD.encode([2; 32]))),
            avatar_allowed_hosts: Some(String::new()),
            ..OwlAuthConfig::default()
        },
        ..core_config
    })
    .build()
    .await
    .unwrap();
    [single, multi]
}

#[tokio::test]
async fn mounted_browser_machine_internal_and_webhook_routes_match_openapi() {
    let Some((_db, url, _pool)) = postgres_migrated().await else {
        return;
    };
    let local_storage = tempfile::tempdir().unwrap();
    let [single, multi] = core_routers(url, local_storage.path()).await;
    let gateway = ServerBuilder::single_organization(ServerConfig {
        mode: ServerMode::Gateway,
        core_url: Some("http://127.0.0.1:3002".into()),
        internal_shared_secret: Some(secret("route-parity-test")),
        ..ServerConfig::default()
    })
    .build_server()
    .await
    .unwrap();
    let public = mounted(&gateway.router);
    let private = mounted(&gateway.private_router.unwrap());
    same_routes(
        "Gateway public listener",
        &public,
        &pairs(&[
            ("/healthz", "get"),
            ("/readyz", "get"),
            (BROWSER_WS_PATH, "get"),
            (MACHINE_WS_PATH, "get"),
        ]),
    );
    same_routes(
        "Gateway private listener",
        &private,
        &pairs(&[("/internal/ws/push", "post"), ("/internal/ws/kick", "post")]),
    );

    let mut core = mounted(&single);
    core.extend(mounted(&multi));
    for route in public
        .iter()
        .chain(&private)
        .filter(|(path, _)| path != "/healthz" && path != "/readyz")
    {
        assert!(
            !core.contains(route),
            "Gateway route mounted on Core: {route:?}"
        );
    }
    core.extend(public);
    core.extend(private);
    for route in pairs(&[
        // The deployment readiness probe and independently specified Remote MCP/OAuth surface.
        ("/readyz", "get"),
        ("/api/mcp", "post"),
        ("/.well-known/oauth-protected-resource/api/mcp", "get"),
        ("/.well-known/oauth-protected-resource", "get"),
        ("/.well-known/oauth-authorization-server", "get"),
        ("/oauth/authorize", "get"),
        ("/api/oauth/register", "post"),
        ("/api/oauth/token", "post"),
        ("/api/oauth/revoke", "post"),
        // Explicit 405 handlers prevent Axum from dispatching HEAD as a state-changing GET.
        (
            "/api/browser/connectors/oauth/callback/{issuer_hash}",
            "head",
        ),
        ("/api/browser/connectors/composio/callback", "head"),
    ]) {
        assert!(
            core.remove(&route),
            "missing explicitly excluded route: {route:?}"
        );
    }

    let mut documented = BTreeSet::new();
    for doc in [
        browser_openapi_json(),
        machine_openapi_json(),
        internal_openapi_json(),
        webhook_openapi_json(),
    ] {
        for (path, item) in doc["paths"].as_object().expect("OpenAPI path map") {
            for method in METHODS
                .into_iter()
                .filter(|method| item.get(method).is_some())
            {
                assert!(
                    documented.insert((path.clone(), method.into())),
                    "duplicate OpenAPI operation: {path} {method}"
                );
            }
        }
    }
    same_routes("OwlSpace OpenAPI", &core, &documented);
}
