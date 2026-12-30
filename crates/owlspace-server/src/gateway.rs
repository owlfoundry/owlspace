//! Thin Rust WebSocket carrier and streaming reverse proxy.

use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, HttpBody as _},
    extract::{
        Query, Request, State, WebSocketUpgrade,
        rejection::JsonRejection,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{StreamExt as _, stream};
use owlspace_types::ws::{
    BROWSER_WS_PATH, CarrierKind, GatewayPushRequest, GatewayPushResponse, GatewayUnavailable,
    GatewayUnavailableReason, MACHINE_CARRIER_EPOCH_HEADER, MACHINE_WS_PATH, WsAuthRequest,
    WsCarrier,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::sync::{mpsc, oneshot};
use tower::ServiceExt as _;
use url::Url;
use uuid::Uuid;

use crate::{
    NEXT_WAKE_AT_HEADER,
    config::{ConfigError, SecretValue},
    jobs::private_routes,
};

const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);
const FRAME_LIMIT: usize = 16 * 1024;
const PENDING_FRAMES: usize = 8;

#[derive(Clone)]
pub(crate) enum CoreTarget {
    Local(Router),
    Remote {
        client: reqwest::Client,
        origin: Url,
    },
}

impl CoreTarget {
    pub(crate) async fn call(&self, request: Request) -> Response {
        match self {
            Self::Local(router) => router
                .clone()
                .oneshot(request)
                .await
                .expect("Axum Router is infallible"),
            Self::Remote { client, origin } => proxy(client, origin, request).await,
        }
    }
}

pub(crate) fn origin(value: &str, setting: &'static str) -> Result<Url, ConfigError> {
    let url = Url::parse(value).map_err(|_| ConfigError::InvalidEnv(setting))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ConfigError::InvalidEnv(setting));
    }
    Ok(url)
}

pub(crate) fn http_client() -> Result<reqwest::Client, ConfigError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(CONTROL_TIMEOUT)
        .build()
        .map_err(|_| ConfigError::Auth("cannot build internal HTTP client"))
}

#[derive(Clone, Default)]
pub(crate) struct Sockets(Arc<Mutex<SocketIndex>>);

#[derive(Default)]
struct SocketIndex {
    by_epoch: HashMap<i64, SocketEntry>,
    machines: HashMap<String, HashMap<String, MachineSockets>>,
}

#[derive(Default)]
struct MachineSockets {
    count: usize,
    open: BTreeSet<i64>,
}

impl SocketIndex {
    fn remove(&mut self, epoch: i64) -> Option<SocketEntry> {
        let entry = self.by_epoch.remove(&epoch)?;
        if let Some(machine) = &entry.carrier.machine_id {
            let workspace = self
                .machines
                .get_mut(&entry.carrier.workspace_id)
                .expect("indexed Workspace sockets");
            let scope = workspace.get_mut(machine).expect("indexed machine socket");
            scope.count -= 1;
            scope.open.remove(&epoch);
            if scope.count == 0 {
                workspace.remove(machine);
            }
            if workspace.is_empty() {
                self.machines.remove(&entry.carrier.workspace_id);
            }
        }
        Some(entry)
    }
}

struct SocketEntry {
    carrier: WsCarrier,
    open: bool,
    send: mpsc::Sender<Write>,
    close: oneshot::Sender<()>,
}

struct Write {
    frame: String,
    delivered: oneshot::Sender<bool>,
}

impl Sockets {
    fn install(
        &self,
        carrier: WsCarrier,
    ) -> Option<(mpsc::Receiver<Write>, oneshot::Receiver<()>)> {
        use std::collections::hash_map::Entry;
        let mut sockets = self.0.lock().expect("socket map");
        let Entry::Vacant(entry) = sockets.by_epoch.entry(carrier.epoch) else {
            return None;
        };
        let (send, writes) = mpsc::channel(32);
        let (close, closed) = oneshot::channel();
        let scope = carrier
            .machine_id
            .clone()
            .map(|id| (carrier.workspace_id.clone(), id));
        entry.insert(SocketEntry {
            carrier,
            open: false,
            send,
            close,
        });
        if let Some((workspace, machine)) = scope {
            sockets
                .machines
                .entry(workspace)
                .or_default()
                .entry(machine)
                .or_default()
                .count += 1;
        }
        Some((writes, closed))
    }

    fn opened(&self, epoch: i64) -> bool {
        let mut sockets = self.0.lock().expect("socket map");
        if let Some(socket) = sockets.by_epoch.get_mut(&epoch) {
            socket.open = true;
            if let Some(machine) = &socket.carrier.machine_id {
                let workspace = socket.carrier.workspace_id.clone();
                let machine = machine.clone();
                sockets
                    .machines
                    .get_mut(&workspace)
                    .and_then(|entries| entries.get_mut(&machine))
                    .expect("indexed machine socket")
                    .open
                    .insert(epoch);
            }
            true
        } else {
            false
        }
    }

    fn remove(&self, epoch: i64) {
        self.0.lock().expect("socket map").remove(epoch);
    }

    pub(crate) fn kick(&self, carrier: &WsCarrier) -> bool {
        let mut sockets = self.0.lock().expect("socket map");
        if !sockets
            .by_epoch
            .get(&carrier.epoch)
            .is_some_and(|entry| entry.carrier == *carrier)
        {
            return false;
        }
        if let Some(entry) = sockets.remove(carrier.epoch) {
            let _ = entry.close.send(());
        }
        true
    }

    fn targets(&self, push: &GatewayPushRequest) -> (Vec<mpsc::Sender<Write>>, bool, bool) {
        let sockets = self.0.lock().expect("socket map");
        let mut pending = false;
        let mut stale = false;
        let mut targets = Vec::new();
        match push {
            GatewayPushRequest::Machine {
                workspace_id,
                machine_id,
                epoch,
                ..
            } => {
                if let Some(scope) = sockets
                    .machines
                    .get(workspace_id)
                    .and_then(|entries| entries.get(machine_id))
                {
                    if scope.open.last().is_some_and(|open| open > epoch) {
                        return (Vec::new(), false, true);
                    }
                    let exact = sockets.by_epoch.get(epoch).filter(|entry| {
                        entry.carrier.workspace_id == *workspace_id
                            && entry.carrier.machine_id.as_ref() == Some(machine_id)
                    });
                    stale = scope.count > usize::from(exact.is_some());
                    if let Some(entry) = exact {
                        if entry.open {
                            targets.push(entry.send.clone());
                        } else {
                            pending = true;
                        }
                    }
                }
            }
            GatewayPushRequest::Browser {
                workspace_id,
                member_ids,
                epochs,
                ..
            } => {
                let member_ids: HashSet<_> = member_ids.iter().collect();
                let epochs: HashSet<_> = epochs.iter().collect();
                for entry in epochs
                    .into_iter()
                    .filter_map(|epoch| sockets.by_epoch.get(epoch))
                    .filter(|entry| {
                        entry.carrier.kind == CarrierKind::Browser
                            && entry.carrier.workspace_id == *workspace_id
                            && member_ids.contains(&entry.carrier.principal_id)
                    })
                {
                    if entry.open {
                        targets.push(entry.send.clone());
                    } else {
                        pending = true;
                    }
                }
            }
        }
        (targets, pending, stale)
    }

    pub(crate) async fn push(
        &self,
        push: GatewayPushRequest,
    ) -> (StatusCode, Result<GatewayPushResponse, GatewayUnavailable>) {
        if let GatewayPushRequest::Browser { epochs, hint, .. } = &push
            && (epochs.is_empty() || (hint.scope == "inbox" && hint.seq.is_some()))
        {
            return (
                StatusCode::BAD_REQUEST,
                Err(GatewayUnavailable {
                    reason: GatewayUnavailableReason::NotConnected,
                }),
            );
        }
        let (targets, pending, stale) = self.targets(&push);
        let frame = match push {
            GatewayPushRequest::Machine { frame, .. } => serde_json::to_string(&frame),
            GatewayPushRequest::Browser { hint, .. } => serde_json::to_string(&hint),
        }
        .expect("concrete frame is serializable");
        let attempts = stream::iter(targets)
            .map(|send| {
                let frame = frame.clone();
                async move {
                    let (delivered, receipt) = oneshot::channel();
                    match send.try_send(Write { frame, delivered }) {
                        Ok(()) => match tokio::time::timeout(CONTROL_TIMEOUT, receipt).await {
                            Ok(Ok(true)) => (1, false),
                            Err(_) => (0, true),
                            _ => (0, false),
                        },
                        Err(mpsc::error::TrySendError::Full(_)) => (0, true),
                        Err(mpsc::error::TrySendError::Closed(_)) => (0, false),
                    }
                }
            })
            .buffer_unordered(64);
        let (delivered, retry) = attempts
            .fold((0u32, pending), |(count, retry), (n, busy)| async move {
                (count + n, retry || busy)
            })
            .await;
        if delivered != 0 {
            return (StatusCode::OK, Ok(GatewayPushResponse { delivered }));
        }
        let (status, reason) = if retry {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                GatewayUnavailableReason::PendingOpen,
            )
        } else if stale {
            (StatusCode::GONE, GatewayUnavailableReason::EpochMismatch)
        } else {
            (StatusCode::GONE, GatewayUnavailableReason::NotConnected)
        };
        (status, Err(GatewayUnavailable { reason }))
    }
}

// Serialize the same internal event envelope without deserializing Machine business data.
#[derive(Serialize)]
struct GatewayEventRequest<'a> {
    carrier: &'a WsCarrier,
    event: GatewayEvent<'a>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum GatewayEvent<'a> {
    WsOpen,
    WsClosed,
    MachineFrame { frame: &'a RawValue },
}

#[derive(Clone)]
struct Gateway {
    core: Option<CoreTarget>,
    secret: Option<SecretValue>,
    sockets: Sockets,
}

pub(crate) fn routes(
    base: Router,
    core: Option<CoreTarget>,
    secret: Option<SecretValue>,
    sockets: Sockets,
) -> Router {
    base.merge(
        Router::new()
            .route(BROWSER_WS_PATH, get(browser))
            .route(MACHINE_WS_PATH, get(machine))
            .fallback(forward)
            .with_state(Gateway {
                core,
                secret,
                sockets,
            }),
    )
}

pub(crate) fn internal_routes(sockets: Sockets, secret: &SecretValue) -> Router {
    private_routes(
        Router::new()
            .route("/internal/ws/push", post(push))
            .route("/internal/ws/kick", post(kick))
            .with_state(sockets),
        secret,
    )
}

async fn push(
    State(sockets): State<Sockets>,
    input: Result<Json<GatewayPushRequest>, JsonRejection>,
) -> Response {
    let Json(mut body) = match input {
        Ok(body) => body,
        Err(JsonRejection::JsonDataError(_)) => return StatusCode::BAD_REQUEST.into_response(),
        Err(error) => return error.into_response(),
    };
    let workspace_id = match &mut body {
        GatewayPushRequest::Browser { workspace_id, .. }
        | GatewayPushRequest::Machine { workspace_id, .. } => workspace_id,
    };
    if normalize_workspace(workspace_id).is_none() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let (status, result) = sockets.push(body).await;
    if status == StatusCode::BAD_REQUEST {
        return status.into_response();
    }
    match result {
        Ok(delivered) => (status, Json(delivered)).into_response(),
        Err(reason) => (status, Json(reason)).into_response(),
    }
}

async fn kick(State(sockets): State<Sockets>, Json(mut carrier): Json<WsCarrier>) -> Response {
    if normalize_workspace(&mut carrier.workspace_id).is_none() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    Json(GatewayPushResponse {
        delivered: u32::from(sockets.kick(&carrier)),
    })
    .into_response()
}

#[derive(Deserialize)]
struct WorkspaceQuery {
    workspace_id: String,
}

#[derive(Deserialize)]
struct MachineQuery {
    workspace_id: String,
    generation: String,
}

async fn browser(
    State(gateway): State<Gateway>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    gateway
        .upgrade(
            upgrade,
            WsAuthRequest::Browser {
                workspace_id: query.workspace_id,
            },
            headers,
        )
        .await
}

async fn machine(
    State(gateway): State<Gateway>,
    Query(query): Query<MachineQuery>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let mut values = headers.get_all(header::AUTHORIZATION).iter();
    let token = values
        .next()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, token)| {
            scheme.eq_ignore_ascii_case("bearer")
                && !token.is_empty()
                && !token.contains(char::is_whitespace)
        });
    let Some((_, token)) = token.filter(|_| values.next().is_none()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    gateway
        .upgrade(
            upgrade,
            WsAuthRequest::Machine {
                workspace_id: query.workspace_id,
                generation: query.generation,
                token: token.to_owned(),
            },
            HeaderMap::new(),
        )
        .await
}

fn normalize_workspace(value: &mut String) -> Option<Uuid> {
    let id = Uuid::parse_str(value).ok()?;
    *value = id.to_string();
    Some(id)
}

impl Gateway {
    async fn upgrade(
        self,
        upgrade: WebSocketUpgrade,
        mut input: WsAuthRequest,
        headers: HeaderMap,
    ) -> Response {
        let (kind, workspace) = match &mut input {
            WsAuthRequest::Browser { workspace_id } => (CarrierKind::Browser, workspace_id),
            WsAuthRequest::Machine { workspace_id, .. } => (CarrierKind::Machine, workspace_id),
        };
        let Some(workspace) = normalize_workspace(workspace) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let Ok(reply) = self.control("/internal/ws/auth", &input, headers).await else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        if !reply.status().is_success() {
            return reply.status().into_response();
        }
        let Ok(bytes) = axum::body::to_bytes(reply.into_body(), 2048).await else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        let Ok(mut carrier) = serde_json::from_slice::<WsCarrier>(&bytes) else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        if carrier.kind != kind
            || normalize_workspace(&mut carrier.workspace_id) != Some(workspace)
            || carrier.epoch <= 0
            || (carrier.machine_id.is_some() != (carrier.kind == CarrierKind::Machine))
        {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        let epoch = (carrier.kind == CarrierKind::Machine).then_some(carrier.epoch);
        let mut response = upgrade
            .max_frame_size(FRAME_LIMIT)
            .max_message_size(FRAME_LIMIT)
            .on_upgrade(move |ws| async move { self.socket(ws, carrier).await });
        if let Some(epoch) = epoch {
            response
                .headers_mut()
                .insert(MACHINE_CARRIER_EPOCH_HEADER, HeaderValue::from(epoch));
        }
        response
    }

    async fn control(
        &self,
        path: &'static str,
        body: &impl serde::Serialize,
        headers: HeaderMap,
    ) -> Result<Response, ()> {
        let (Some(core), Some(secret)) = (&self.core, &self.secret) else {
            return Err(());
        };
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", secret.expose()))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::to_vec(body).expect("concrete request is serializable"),
            ))
            .expect("valid internal request");
        for name in [header::ORIGIN, header::COOKIE] {
            for value in headers.get_all(&name) {
                request.headers_mut().append(name.clone(), value.clone());
            }
        }
        tokio::time::timeout(CONTROL_TIMEOUT, core.call(request))
            .await
            .map_err(|_| ())
    }

    async fn event(&self, carrier: &WsCarrier, event: GatewayEvent<'_>) -> StatusCode {
        self.control(
            "/internal/ws/event",
            &GatewayEventRequest { carrier, event },
            HeaderMap::new(),
        )
        .await
        .map_or(StatusCode::SERVICE_UNAVAILABLE, |reply| reply.status())
    }

    async fn socket(&self, mut socket: WebSocket, carrier: WsCarrier) {
        let Some((mut writes, mut close)) = self.sockets.install(carrier.clone()) else {
            return;
        };
        let opened = tokio::select! {
            biased;
            _ = &mut close => false,
            status = self.event(&carrier, GatewayEvent::WsOpen) => status.is_success() && self.sockets.opened(carrier.epoch),
        };
        if opened {
            self.exchange(&mut socket, &carrier, &mut writes, &mut close)
                .await;
        }
        self.sockets.remove(carrier.epoch);
        let _ = tokio::time::timeout(CONTROL_TIMEOUT, socket.send(Message::Close(None))).await;
        self.event(&carrier, GatewayEvent::WsClosed).await;
    }

    async fn exchange(
        &self,
        socket: &mut WebSocket,
        carrier: &WsCarrier,
        writes: &mut mpsc::Receiver<Write>,
        close: &mut oneshot::Receiver<()>,
    ) {
        // Forward one Machine event at a time. Keep local pings and writes live during
        // ordinary bursts; apply TCP backpressure when the bounded frame queue fills.
        let mut event_task: Option<Pin<Box<dyn Future<Output = StatusCode> + Send + '_>>> = None;
        let mut queued: VecDeque<Box<RawValue>> = VecDeque::new();
        loop {
            tokio::select! {
                biased;
                _ = &mut *close => break,
                result = async { event_task.as_mut().expect("in-flight event").await }, if event_task.is_some() => {
                    if matches!(result, StatusCode::GONE | StatusCode::UNAUTHORIZED) { break; }
                    event_task = queued.pop_front().map(|frame| {
                        let task: Pin<Box<dyn Future<Output = StatusCode> + Send>> =
                            Box::pin(async move { self.event(carrier, GatewayEvent::MachineFrame { frame: &frame }).await });
                        task
                    });
                }
                Some(write) = writes.recv() => {
                    if write.delivered.is_closed() { continue; }
                    let delivered = send(socket, Message::Text(write.frame.into())).await;
                    let _ = write.delivered.send(delivered);
                    if !delivered { break; }
                }
                incoming = socket.recv(), if queued.len() < PENDING_FRAMES => match incoming {
                    Some(Ok(Message::Text(text))) if text == "ping" => {
                        if !send(socket, Message::Text("pong".into())).await { break; }
                    }
                    Some(Ok(Message::Text(text))) if carrier.kind == CarrierKind::Machine => {
                        let Some(frame) = parse_machine_frame(text.as_str()) else { continue; };
                        if event_task.is_some() {
                            queued.push_back(frame);
                        } else {
                            event_task = Some(Box::pin(async move { self.event(carrier, GatewayEvent::MachineFrame { frame: &frame }).await }));
                        }
                    }
                    None | Some(Err(_) | Ok(Message::Close(_))) => break,
                    _ => (), // Tungstenite handles control pings; Browsers have no command lane.
                }
            }
        }
    }
}

fn parse_machine_frame(text: &str) -> Option<Box<RawValue>> {
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(rename = "type")]
        kind: String,
        delivery_id: Option<Uuid>,
    }

    if text.len() > FRAME_LIMIT || !text.trim_start().starts_with('{') {
        return None;
    }
    let envelope: Envelope = serde_json::from_str(text).ok()?;
    if envelope.kind != "binding_ack" && envelope.delivery_id.is_none() {
        return None;
    }
    RawValue::from_string(text.to_owned()).ok()
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    tokio::time::timeout(CONTROL_TIMEOUT, socket.send(message))
        .await
        .is_ok_and(|result| result.is_ok())
}

async fn forward(State(state): State<Gateway>, mut request: Request) -> Response {
    let path = request.uri().path();
    if internal_path(path)
        || Url::parse(&format!("http://gateway.invalid{path}"))
            .is_ok_and(|url| internal_path(url.path()))
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mcp = path == crate::auth::MCP_PATH;
    let authorized_mcp = mcp && request.headers().contains_key(header::AUTHORIZATION);
    let Some(core) = state.core else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let public_host = if mcp {
        // Preserve the facts Core needs to validate ingress authority and Origin.
        let Ok(host) = crate::mcp::ingress_authority(&request) else {
            return StatusCode::FORBIDDEN.into_response();
        };
        if named_hop_headers(request.headers()).any(|name| name == header::ORIGIN) {
            return StatusCode::FORBIDDEN.into_response();
        }
        Some(host)
    } else {
        request
            .uri()
            .authority()
            .and_then(|authority| HeaderValue::from_str(authority.as_str()).ok())
            .or_else(|| request.headers().get(header::HOST).cloned())
    };
    let headers = request.headers_mut();
    strip_untrusted(headers);
    strip_hop_headers(headers);
    if let Some(host) = public_host {
        headers.insert(crate::mcp::PUBLIC_HOST, host);
    }
    if mcp {
        match &core {
            CoreTarget::Local(_) => {
                request.extensions_mut().insert(crate::mcp::LocalProxy);
            }
            CoreTarget::Remote { .. } => {
                if let Some(secret) = &state.secret {
                    let mut proof =
                        HeaderValue::from_str(secret.expose()).expect("validated internal secret");
                    proof.set_sensitive(true);
                    request.headers_mut().insert(crate::mcp::PROXY_PROOF, proof);
                }
            }
        }
    }
    let mut response = core.call(request).await;
    response.headers_mut().remove(NEXT_WAKE_AT_HEADER);
    if authorized_mcp {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            "private, no-store".parse().expect("static header"),
        );
    }
    response
}

fn internal_path(path: &str) -> bool {
    path == "/internal" || path.starts_with("/internal/")
}

fn strip_untrusted(headers: &mut HeaderMap) {
    let names: Vec<_> = headers
        .keys()
        .filter(|name| {
            name.as_str().starts_with("x-owlspace-internal-")
                || name.as_str() == NEXT_WAKE_AT_HEADER
                || matches!(name.as_str(), "forwarded" | "x-forwarded-host")
        })
        .cloned()
        .collect();
    for name in names {
        headers.remove(name);
    }
}

fn named_hop_headers(headers: &HeaderMap) -> impl Iterator<Item = header::HeaderName> {
    headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| header::HeaderName::from_bytes(name.trim().as_bytes()).ok())
}

fn strip_hop_headers(headers: &mut HeaderMap) {
    let named: Vec<_> = named_hop_headers(headers).collect();
    for name in named {
        headers.remove(name);
    }
    for name in [
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

async fn proxy(client: &reqwest::Client, origin: &Url, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    strip_hop_headers(&mut parts.headers);
    parts.headers.remove(header::HOST);
    let mut url = origin.clone();
    set_path(&mut url, &parts.uri);
    let mut upstream = client.request(parts.method, url).headers(parts.headers);
    if body.size_hint().exact() != Some(0) {
        upstream = upstream.body(reqwest::Body::wrap_stream(body.into_data_stream()));
    }
    let Ok(upstream) = upstream.send().await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let status = upstream.status();
    let mut headers = upstream.headers().clone();
    strip_hop_headers(&mut headers);
    let mut response = Response::new(Body::from_stream(upstream.bytes_stream()));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

fn set_path(url: &mut Url, uri: &Uri) {
    url.set_path(uri.path());
    url.set_query(uri.query());
}

#[cfg(test)]
mod tests {
    use super::{FRAME_LIMIT, parse_machine_frame};

    #[test]
    fn machine_frames_are_bounded_transport_envelopes() {
        for invalid in [
            "{",
            "null",
            "[]",
            r#"{"type":1}"#,
            r#"{"type":"receipt"}"#,
            r#"{"type":"receipt","delivery_id":"invalid"}"#,
        ] {
            assert!(parse_machine_frame(invalid).is_none(), "{invalid}");
        }
        let raw = r#"{"type":"future_frame","delivery_id":"57000000000040008000000000000007","n":9223372036854775807}"#;
        assert_eq!(parse_machine_frame(raw).unwrap().get(), raw);
        assert!(parse_machine_frame(&format!("{raw}{}", " ".repeat(FRAME_LIMIT))).is_none());
        assert!(
            parse_machine_frame(r#"{"type":"binding_ack","binding_version":"Core checks this"}"#)
                .is_some()
        );
    }
}
