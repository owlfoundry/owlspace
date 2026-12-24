use std::{collections::BTreeMap, future::Future, io::ErrorKind, path::Path, time::Duration};

use futures_util::{SinkExt, StreamExt};
use owlspace_client::{
    AgentCredential, ChatFileUpload, ChatUploadTarget, ClientError, ConnectorListOptions,
    DeliveryInputQuery, MachineCredential, MachineWsClientMessage, MachineWsEvent,
    MachineWsServerMessage, OwlSpaceClient, SpaceFileList, SpaceFileUpload,
};
use owlspace_types::{
    auth::PatExchange, channels::MessageUploadTarget, files::SpaceFileVersion,
    fleet::EnrollmentRedemption, ws::MACHINE_CARRIER_EPOCH_HEADER,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        http::HeaderValue,
    },
};
use uuid::Uuid;

const DIGEST: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const SIGNED_DIGEST: &str = "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=";
const ORG: Uuid = Uuid::from_u128(1);
const WS: Uuid = Uuid::from_u128(2);
const INTENT: Uuid = Uuid::from_u128(3);

struct Captured {
    line: String,
    headers: BTreeMap<String, String>,
    bytes: Vec<u8>,
}

impl Captured {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).expect("request JSON")
    }
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

const IO_TIMEOUT: Duration = Duration::from_secs(5);

async fn socket_io<F: Future>(step: &str, future: F) -> F::Output {
    timeout(IO_TIMEOUT, future).await.expect(step)
}

async fn accept(listener: &TcpListener) -> TcpStream {
    socket_io("client connected to the mock", listener.accept())
        .await
        .expect("accept client connection")
        .0
}

fn assert_no_connection(listener: TcpListener) {
    let listener = listener.into_std().unwrap();
    match listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        result => panic!("unexpected connection after the client call settled: {result:?}"),
    }
}

async fn capture(socket: &mut TcpStream) -> Captured {
    socket_io("complete client HTTP request", capture_request(socket)).await
}

async fn capture_request(socket: &mut TcpStream) -> Captured {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(socket.read_u8().await.expect("request head"));
    }
    let head = String::from_utf8(head).expect("UTF-8 header");
    let mut lines = head.trim_end().split("\r\n");
    let line = lines.next().expect("request line").to_owned();
    let headers: BTreeMap<_, _> = lines
        .map(|line| {
            let (name, value) = line.split_once(':').expect("header pair");
            (name.to_ascii_lowercase(), value.trim().to_owned())
        })
        .collect();
    let mut bytes = vec![
        0;
        headers
            .get("content-length")
            .map_or(0, |length| length.parse().expect("content length"))
    ];
    socket.read_exact(&mut bytes).await.expect("request bytes");
    Captured {
        line,
        headers,
        bytes,
    }
}

struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl Reply {
    fn json(status: u16, body: &Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type", "application/json".into())],
            body: body.to_string(),
        }
    }
    fn bytes(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }
}

async fn mock_http(
    count: usize,
    handler: impl Fn(usize, Captured) -> Option<Reply> + Send + 'static,
) -> (String, JoinHandle<TcpListener>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let origin = format!("http://{}", listener.local_addr().expect("mock address"));
    let mock = tokio::spawn(async move {
        for index in 0..count {
            let mut socket = accept(&listener).await;
            let request = capture(&mut socket).await;
            if let Some(response) = handler(index, request) {
                let mut header = format!(
                    "HTTP/1.1 {} mock\r\nContent-Length: {}\r\nConnection: close\r\n",
                    response.status,
                    response.body.len()
                );
                for (name, value) in response.headers {
                    use std::fmt::Write;
                    let _ = write!(&mut header, "{name}: {value}\r\n");
                }
                socket
                    .write_all(header.as_bytes())
                    .await
                    .expect("mock headers");
                socket.write_all(b"\r\n").await.expect("header terminator");
                // The client can reject an oversized response from Content-Length alone.
                if let Err(error) = socket.write_all(response.body.as_bytes()).await {
                    assert!(
                        matches!(
                            error.kind(),
                            ErrorKind::BrokenPipe
                                | ErrorKind::ConnectionReset
                                | ErrorKind::ConnectionAborted
                        ),
                        "mock body: {error}"
                    );
                }
            }
        }
        listener
    });
    (origin, mock)
}

fn agent(origin: &str) -> owlspace_client::WorkspaceClient<AgentCredential> {
    OwlSpaceClient::new(origin)
        .expect("client")
        .workspace_agent(
            ORG,
            WS,
            AgentCredential::new("agent-secret").expect("credential"),
        )
}

#[tokio::test]
async fn fenced_delivery_input_requires_exact_ok_status() {
    let (origin, server) = mock_http(2, |index, request| {
        assert!(
            request
                .line
                .contains("/deliveries/00000000-0000-0000-0000-000000000003/input?")
        );
        assert!(request.line.contains("attempt_generation=1"));
        assert!(
            request
                .line
                .contains("claim_generation=00000000-0000-0000-0000-000000000001")
        );
        assert!(request.line.contains("carrier_epoch=2"));
        assert_eq!(request.header("authorization"), Some("Bearer agent-secret"));
        Some(Reply::json(
            if index == 0 { 206 } else { 200 },
            &json!({
                "kind":"automation","schedule_id":ORG,"schedule_run_id":WS,
                "scheduled_for":"2026-01-01T00:00:00Z","config_revision":1,"prompt":"fixture"
            }),
        ))
    })
    .await;
    let client = agent(&origin);
    let query = DeliveryInputQuery {
        attempt_generation: 1,
        claim_generation: ORG,
        carrier_epoch: 2,
        cursor: None,
    };
    assert!(matches!(
        client.delivery_input(INTENT, &query).await,
        Err(ClientError::Protocol)
    ));
    assert!(client.delivery_input(INTENT, &query).await.is_ok());
    server.await.unwrap();
}

#[test]
fn validates_origins_and_redacts_credentials() {
    for origin in [
        "http://localhost",
        "http://127.0.0.1:1234/",
        "http://[::1]:9",
        "https://example.com:1234/",
    ] {
        assert!(OwlSpaceClient::new(origin).is_ok(), "{origin}");
    }
    for origin in [
        "http://127.1",
        "http://127.0.0.2",
        "http://example.com",
        "http://2130706433",
        "https://secret@example.com",
        "https://example.com/extra",
        "https://example.com/?sig=example-secret",
        "https://example.com/#example-secret",
    ] {
        let Err(error) = OwlSpaceClient::new(origin) else {
            panic!("accepted invalid origin");
        };
        assert_eq!(format!("{error:?}"), "InvalidUrl");
    }
    assert!(
        !format!("{:?}", MachineCredential::new("machine-secret").unwrap())
            .contains("machine-secret")
    );
    assert!(
        !format!("{:?}", AgentCredential::new("agent-secret").unwrap()).contains("agent-secret")
    );
}

#[tokio::test]
async fn redirects_are_not_followed_and_pat_exchange_is_anonymous() {
    let sink = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let destination = format!(
        "http://{}/target?sig=query-secret",
        sink.local_addr().unwrap()
    );
    let (origin, mock) = mock_http(1, move |_, request| {
        assert_eq!(request.line, "POST /api/machine/pat-exchange HTTP/1.1");
        assert_eq!(request.header("authorization"), None);
        assert_eq!(request.json()["code"], "exchange-secret");
        Some(Reply {
            headers: vec![("Location", destination.clone())],
            ..Reply::bytes(307, "exchange-secret")
        })
    })
    .await;
    let error = OwlSpaceClient::new(&origin)
        .unwrap()
        .exchange_pat_code(&PatExchange {
            code: "exchange-secret".into(),
        })
        .await
        .err()
        .unwrap();
    assert!(matches!(error, ClientError::HttpStatus(status) if status.as_u16() == 307));
    assert!(!format!("{error:?} {error}").contains("secret"));
    assert_no_connection(sink);
    mock.await.unwrap();
}

#[tokio::test]
async fn classifies_wire_conflicts_quota_and_unknown_commit_without_retry() {
    let (origin, mock) = mock_http(3, |index, request| match index {
        0 => {
            assert!(request.line.ends_with("/cards/9/comments/00000000-0000-0000-0000-000000000003?expected_revision=17 HTTP/1.1"));
            assert_eq!(request.header("authorization"), Some("Bearer agent-secret"));
            Some(Reply::json(409, &json!({"code":"stale_revision", "current_revision":21, "message":"agent-secret"})))
        }
        1 => Some(Reply::json(409, &json!({"code":"quota_exceeded", "scope":"workspace", "metric":"bytes", "limit":10, "current":9, "manage_url":"https://example.com/upgrade?sig=query-secret"}))),
        _ => {
            assert_eq!(request.line, "POST /api/machine/enrollments/redeem HTTP/1.1");
            assert_eq!(request.json()["code"], "enrollment-secret");
            None
        }
    }).await;
    let client = agent(&origin);
    let conflict = client
        .delete_card_comment("9", INTENT, 17)
        .await
        .unwrap_err();
    assert!(!format!("{conflict:?} {conflict}").contains("agent-secret"));
    let ClientError::KanbanConflict(conflict) = conflict else {
        panic!("wrong conflict type");
    };
    assert_eq!(
        (conflict.code(), conflict.current_revision),
        (Some("stale_revision"), Some(21))
    );
    let quota = client
        .list_space_files(&SpaceFileList::default())
        .await
        .unwrap_err();
    assert!(!format!("{quota:?} {quota}").contains("query-secret"));
    let ClientError::QuotaExceeded(quota) = quota else {
        panic!("missing quota");
    };
    assert_eq!(
        quota.manage_url.as_deref(),
        Some("https://example.com/upgrade")
    );
    assert_eq!((quota.limit, quota.current), (10, Some(9)));
    let enrollment_client = OwlSpaceClient::new(&origin).unwrap();
    let result = timeout(
        IO_TIMEOUT,
        enrollment_client.redeem_enrollment(&EnrollmentRedemption {
            code: "enrollment-secret".into(),
            organization_id: ORG,
            machine_id: INTENT,
            installation_id: WS,
            name: "test".into(),
        }),
    )
    .await
    .expect("redemption settles without retrying an unknown commit");
    assert!(matches!(result, Err(ClientError::UnknownCommit)));
    assert_no_connection(mock.await.unwrap());
}

async fn ws_frame(stream: &mut WebSocketStream<TcpStream>) -> Message {
    socket_io("client WebSocket frame", stream.next())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn websocket_requires_one_positive_epoch_and_roundtrips_typed_frames() {
    for values in [
        vec![],
        vec!["0"],
        vec!["-4"],
        vec!["3, 4"],
        vec!["3", "4"],
        vec!["9223372036854775808"],
        vec!["13"],
    ] {
        let valid = values == ["13"];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let socket = accept(&listener).await;
            let mut stream = socket_io(
                "WebSocket upgrade deadline",
                accept_hdr_async(socket, |request: &Request, mut response: Response| {
                    assert_eq!(request.uri().path(), "/api/machine/ws");
                    assert_eq!(
                        request.uri().query(),
                        Some(format!("workspace_id={WS}&generation={INTENT}").as_str())
                    );
                    assert_eq!(request.headers()["authorization"], "Bearer machine-secret");
                    for value in values {
                        response.headers_mut().append(
                            MACHINE_CARRIER_EPOCH_HEADER,
                            HeaderValue::from_static(value),
                        );
                    }
                    Ok(response)
                }),
            )
            .await
            .unwrap();
            if valid {
                let txt = ws_frame(&mut stream).await.into_text().unwrap();
                assert_eq!(
                    serde_json::from_str::<MachineWsClientMessage>(&txt).unwrap(),
                    MachineWsClientMessage::BindingAck {
                        binding_version: 42
                    }
                );
                assert_eq!(ws_frame(&mut stream).await.into_text().unwrap(), "ping");
                stream.send(Message::Text("pong".into())).await.unwrap();
                stream.send(Message::Ping(vec![1, 2].into())).await.unwrap();
                stream
                    .send(Message::Text(
                        r#"{"type":"bindings_changed","binding_version":43}"#.into(),
                    ))
                    .await
                    .unwrap();
                assert!(matches!(ws_frame(&mut stream).await, Message::Pong(_)));
                stream.send(Message::Close(None)).await.unwrap();
            }
        });
        let client = OwlSpaceClient::new(&origin)
            .unwrap()
            .machine(MachineCredential::new("machine-secret").unwrap());
        let result = socket_io(
            "client WebSocket handshake deadline",
            client.connect_ws(WS, INTENT),
        )
        .await;
        if valid {
            let (mut stream, epoch) = result.unwrap();
            assert_eq!(epoch, 13);
            stream
                .send(&MachineWsClientMessage::BindingAck {
                    binding_version: 42,
                })
                .await
                .unwrap();
            stream.ping_gateway().await.unwrap();
            assert_eq!(
                socket_io("gateway pong deadline", stream.receive_event())
                    .await
                    .unwrap(),
                Some(MachineWsEvent::GatewayPong)
            );
            assert_eq!(
                socket_io("server WebSocket frame deadline", stream.receive())
                    .await
                    .unwrap(),
                Some(MachineWsServerMessage::BindingsChanged {
                    binding_version: 43
                })
            );
            assert_eq!(
                socket_io("server WebSocket frame deadline", stream.receive())
                    .await
                    .unwrap(),
                None
            );
        } else {
            assert!(matches!(result, Err(ClientError::Protocol)));
        }
        peer.await.unwrap();
    }
}

fn version() -> SpaceFileVersion {
    SpaceFileVersion {
        path_id: ORG,
        version_id: WS,
        size_bytes: 3,
        sha256: DIGEST.into(),
        content_type: "text/plain".into(),
    }
}

fn options() -> SpaceFileUpload<'static> {
    SpaceFileUpload {
        path: "dir/a.txt",
        expected_revision: 7,
        operation_id: "operation-1",
        content_type: "text/plain",
    }
}

#[tokio::test]
async fn space_file_local_upload_and_cookieless_download() {
    let (origin, mock) = mock_http(5, |index, request| {
        let prefix = format!("/api/machine/organizations/{ORG}/workspaces/{WS}/space-files");
        let local = format!("{prefix}/upload-intents/{INTENT}/content");
        Some(match index {
            0 => {
                assert_eq!(request.line, format!("POST {prefix}/upload-intents HTTP/1.1"));
                assert_eq!(request.json(), json!({"path":"dir/a.txt", "operation_id":"operation-1", "expected_revision":7, "declared_size_bytes":3, "sha256":DIGEST, "content_type":"text/plain"}));
                Reply::json(201, &json!({"intent_id":INTENT, "expires_at":"test", "upload":{"kind":"local", "url":local}}))
            }
            1 => {
                assert_eq!(request.line, format!("PUT {local} HTTP/1.1"));
                assert_eq!(request.header("authorization"), Some("Bearer agent-secret"));
                assert_eq!(request.bytes, b"abc");
                Reply::bytes(204, "")
            }
            2 => {
                assert_eq!(request.line, format!("POST {prefix}/upload-intents/{INTENT}/publish HTTP/1.1"));
                Reply::json(200, &serde_json::to_value(version()).unwrap())
            }
            3 => {
                assert_eq!(request.line, format!("POST {prefix}/{ORG}/versions/{WS}/download HTTP/1.1"));
                assert_eq!(request.header("authorization"), Some("Bearer agent-secret"));
                Reply::json(200, &json!({"url":"/downloads/capability-secret", "expires_at":"test"}))
            }
            _ => {
                assert_eq!(request.line, "GET /downloads/capability-secret HTTP/1.1");
                assert_eq!(request.header("authorization"), None);
                Reply::bytes(200, "abc")
            }
        })
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    let output = dir.path().canonicalize().unwrap().join("output");
    std::fs::write(&source, "abc").unwrap();
    let client = agent(&origin);
    let version = client.upload_space_file(&source, &options()).await.unwrap();
    client
        .pull_space_file(&version, &output, false)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), b"abc");
    client
        .pull_space_file(&version, &output, false)
        .await
        .unwrap();
    mock.await.unwrap();
}

#[tokio::test]
async fn chat_s3_upload_retains_signed_headers_even_at_deployment_origin_without_bearer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let signed_url = format!("{origin}/payload?X-Amz-Signature=a%2Fb%2Bsecret");
    let peer = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        let request = capture(&mut socket).await;
        assert_eq!(
            request.header("idempotency-key"),
            Some("Caller:original-Key")
        );
        assert_eq!(request.json()["sha256"], DIGEST);
        assert_eq!(request.json()["expected_thread_epoch"], 19);
        let reply = json!({"intent_id":INTENT, "expires_at":"test", "upload":{"kind":"s3", "url":signed_url, "content_length":3, "checksum_sha256":SIGNED_DIGEST}}).to_string();
        socket.write_all(format!("HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes()).await.unwrap();
        let mut socket = accept(&listener).await;
        let request = capture(&mut socket).await;
        assert_eq!(
            request.line,
            "PUT /payload?X-Amz-Signature=a%2Fb%2Bsecret HTTP/1.1"
        );
        assert_eq!(request.header("authorization"), None);
        assert_eq!(request.header("content-length"), Some("3"));
        assert_eq!(request.header("x-amz-checksum-sha256"), Some(SIGNED_DIGEST));
        assert_eq!(request.bytes, b"abc");
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upload");
    std::fs::write(&path, "abc").unwrap();
    let uploaded = agent(&origin)
        .upload_chat_file(
            &path,
            &ChatFileUpload {
                target: ChatUploadTarget::Message {
                    channel: INTENT,
                    target: MessageUploadTarget::Append {
                        expected_thread_epoch: 19,
                    },
                },
                idempotency_key: "Caller:original-Key",
                operation_id: "chat-operation",
                content_type: "text/plain",
            },
        )
        .await
        .unwrap();
    assert_eq!(uploaded.intent_id, INTENT);
    peer.await.unwrap();
}

#[tokio::test]
async fn local_upload_target_must_match_full_scoped_path() {
    let (origin, mock) = mock_http(1, |_, _| Some(Reply::json(201, &json!({"intent_id":INTENT, "expires_at":"test", "upload":{"kind":"local", "url":"/api/machine/bindings"}})))).await;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    std::fs::write(&source, "abc").unwrap();
    assert!(matches!(
        agent(&origin).upload_space_file(&source, &options()).await,
        Err(ClientError::InvalidTransferUrl)
    ));
    mock.await.unwrap();
}

async fn download_at(
    target: &Path,
    concurrent_create: bool,
    body: &'static str,
    force: bool,
) -> Result<(), ClientError> {
    let file = target.to_path_buf();
    let (origin, mock) = mock_http(2, move |index, _| {
        Some(if index == 0 {
            Reply::json(
                200,
                &json!({"url":"/downloads/capability", "expires_at":"test"}),
            )
        } else {
            if concurrent_create {
                std::fs::write(&file, "raced").unwrap();
            }
            Reply::bytes(200, body)
        })
    })
    .await;
    let result = agent(&origin)
        .pull_space_file(&version(), target, force)
        .await;
    mock.await.unwrap();
    result
}

#[tokio::test]
async fn download_checks_integrity_and_does_not_clobber_concurrent_creation() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().canonicalize().unwrap().join("output");
    assert!(matches!(
        download_at(&target, true, "abc", false).await,
        Err(ClientError::TargetExists)
    ));
    assert_eq!(std::fs::read(&target).unwrap(), b"raced");
    assert!(matches!(
        download_at(&target, false, "bad", true).await,
        Err(ClientError::FileIntegrity)
    ));
    assert_eq!(std::fs::read(&target).unwrap(), b"raced");
    download_at(&target, false, "abc", true).await.unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"abc");
}

#[cfg(unix)]
#[tokio::test]
async fn download_refuses_a_parent_symlink_before_requesting_a_capability() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let link = root.join("link");
    std::os::unix::fs::symlink(outside.path(), &link).unwrap();
    let target = link.join("output");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = agent(&format!("http://{}", listener.local_addr().unwrap()));
    let version = version();
    let result = socket_io(
        "unsafe destination rejected before requesting a download capability",
        client.pull_space_file(&version, &target, true),
    )
    .await;
    assert!(matches!(result, Err(ClientError::UnsafeFilePath)));
    assert!(outside.path().read_dir().unwrap().next().is_none());
    assert_no_connection(listener);
}

#[tokio::test]
async fn websocket_does_not_follow_handshake_redirects() {
    let sink = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let destination = format!(
        "ws://{}/redirect?sig=query-secret",
        sink.local_addr().unwrap()
    );
    let (origin, mock) = mock_http(1, move |_, request| {
        assert_eq!(
            request.header("authorization"),
            Some("Bearer machine-secret")
        );
        Some(Reply {
            headers: vec![("Location", destination.clone())],
            ..Reply::bytes(302, "untrusted query-secret")
        })
    })
    .await;
    let client = OwlSpaceClient::new(&origin)
        .unwrap()
        .machine(MachineCredential::new("machine-secret").unwrap());
    let Err(error) = client.connect_ws(WS, INTENT).await else {
        panic!("unexpected redirected handshake");
    };
    assert!(matches!(error, ClientError::HttpStatus(status) if status.as_u16() == 302));
    assert!(!format!("{error:?} {error}").contains("secret"));
    assert_no_connection(sink);
    mock.await.unwrap();
}

#[tokio::test]
async fn scoped_pat_requires_all_surface_and_issued_workspace() {
    use owlspace_client::ScopedPat;
    use owlspace_types::auth::{PatMetadata, PatScope, PatSurface, PatWorkspace};

    let (origin, mock) = mock_http(1, |_, request| {
        assert_eq!(
            request.line,
            format!("GET /api/machine/organizations/{ORG}/workspaces/{WS}/instructions HTTP/1.1")
        );
        assert_eq!(request.header("authorization"), Some("Bearer pat-secret"));
        Some(Reply::json(200, &json!({"instructions":"test"})))
    })
    .await;
    let client = OwlSpaceClient::new(&origin).unwrap();
    let metadata = PatMetadata {
        id: INTENT,
        organization_id: ORG,
        workspaces: vec![PatWorkspace {
            workspace_id: WS,
            scope: PatScope::Read,
        }],
        label: "test".into(),
        surface: PatSurface::McpOnly,
        expires_at: None,
        setup_id: None,
    };
    assert!(matches!(
        ScopedPat::new("pat-secret", &metadata),
        Err(ClientError::CredentialScope)
    ));
    let metadata = PatMetadata {
        surface: PatSurface::All,
        ..metadata
    };
    let pat = ScopedPat::new("pat-secret", &metadata).unwrap();
    assert!(!format!("{pat:?}").contains("pat-secret"));
    assert!(matches!(
        client.workspace_pat(ORG, INTENT, pat.clone()),
        Err(ClientError::CredentialScope)
    ));
    assert!(matches!(
        client.workspace_pat(INTENT, WS, pat.clone()),
        Err(ClientError::CredentialScope)
    ));
    assert_eq!(
        client
            .workspace_pat(ORG, WS, pat)
            .unwrap()
            .workspace_instructions()
            .await
            .unwrap()
            .instructions,
        "test"
    );
    mock.await.unwrap();
}

#[tokio::test]
async fn skill_reads_use_scoped_machine_routes_and_optional_delivery_queries() {
    use owlspace_types::skills::{SkillFilter, SkillScope};

    let delivery = Uuid::from_u128(5);
    let skill = Uuid::from_u128(6);
    let (origin, server) = mock_http(3, move |index, request| {
        let path = format!("/api/machine/organizations/{ORG}/workspaces/{WS}/skills");
        let tail = match index {
            0 => format!("?scope=personal&delivery_id={delivery}"),
            1 => format!("/{skill}?delivery_id={delivery}"),
            _ => String::new(),
        };
        assert_eq!(request.line, format!("GET {path}{tail} HTTP/1.1"));
        let token = if index < 2 {
            "owls_agent_fixture"
        } else {
            "owls_machine_fixture"
        };
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {token}").as_str())
        );
        let item = json!({"id":skill,"scope":"personal","slug":"fixture","description":"Skill",
            "revision":1,"digest":DIGEST,"total_bytes":4,"file_count":1,
            "created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"});
        Some(Reply::json(
            200,
            &if index == 1 {
                let mut detail = item;
                detail["files"] = json!([{"path":"SKILL.md","encoding":"utf8","content":"test"}]);
                detail
            } else {
                json!({"items":[item]})
            },
        ))
    })
    .await;
    let client = OwlSpaceClient::new(&origin).unwrap();
    let list = client
        .list_skills(
            ORG,
            WS,
            "owls_agent_fixture",
            Some(SkillFilter::Personal),
            Some(delivery),
        )
        .await
        .unwrap();
    assert_eq!(list.items[0].scope, SkillScope::Personal);
    let detail = client
        .get_skill(ORG, WS, skill, "owls_agent_fixture", Some(delivery))
        .await
        .unwrap();
    assert_eq!(detail.summary.id, skill);
    assert_eq!(detail.files[0].content, "test");
    client
        .list_skills(ORG, WS, "owls_machine_fixture", None, None)
        .await
        .unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn connector_mcp_accepts_json_and_sse_and_preserves_tool_failures() {
    use owlspace_client::{ConnectorToolQuery, ConnectorToolSelector};
    use owlspace_types::connectors::{ConnectorFilter, ConnectorScope};

    let names = [
        "list_connectors",
        "list_connector_tools",
        "discover_connector_tools",
        "describe_connector_tool",
        "call_tool",
        "call_tool",
        "call_tool",
    ];
    let outcomes = ["needs_auth", "outcome_unknown", "response_too_large"];
    let (origin, mock) = mock_http(names.len(), move |index, request| {
        assert_eq!(request.line, "POST /api/mcp HTTP/1.1");
        assert_eq!(request.header("authorization"), Some("Bearer agent-secret"));
        assert_eq!(request.header("content-type"), Some("application/json"));
        assert_eq!(request.header("accept"), Some("application/json, text/event-stream"));
        assert_eq!(request.header("mcp-protocol-version"), Some("2025-11-25"));
        let body = request.json();
        assert_eq!(body["jsonrpc"], "2.0");
        assert_eq!(body["method"], "tools/call");
        let expected_meta = if index < 4 { "call_read_tool" } else { "call_write_tool" };
        assert_eq!(body["params"]["name"], expected_meta);
        let envelope = &body["params"]["arguments"];
        assert_eq!(envelope["tool"], format!("connectors.{}", names[index]));
        assert_eq!(envelope["workspace_id"], json!(WS));
        let args = &envelope["arguments"];
        assert!(args.get("workspace_id").is_none());
        assert_eq!(args["delivery_id"], json!(INTENT));
        assert_eq!(args["scope"], "personal");
        if index == 0 {
            assert_eq!(args["offset"], 7);
            assert_eq!(args["limit"], 5);
        }
        if index == 2 {
            assert_eq!(args["query"], "inspect");
        }
        if index >= 3 {
            assert_eq!(args["connector"], "test");
            assert_eq!(args["tool"], "inspect");
        }
        let structured = if index >= 4 {
            assert_eq!(args["arguments"], json!({"input": true}));
            json!({"code":outcomes[index - 4], "outcome_unknown":index == 5})
        } else {
            json!({"items": []})
        };
        let result = json!({"jsonrpc":"2.0", "id":body["id"], "result": {
            "content": [{"type":"text", "text":"fixture"}],
            "structuredContent":structured, "isError":index >= 4,
        }});
        if index % 2 == 0 {
            Some(Reply::json(200, &result))
        } else {
            let suffix = result.to_string();
            Some(Reply {
                status: 200,
                headers: vec![("Content-Type", "text/event-stream; charset=utf-8".into())],
                body: format!("\u{feff}: primed\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\r\n\r\ndata: {{\r\ndata: {}\r\n\r\n", &suffix[1..]),
            })
        }
    }).await;
    let client = agent(&origin);
    let query = ConnectorToolQuery {
        scope: ConnectorFilter::Personal,
        delivery_id: Some(INTENT),
        ..Default::default()
    };
    let selector = ConnectorToolSelector {
        scope: ConnectorScope::Personal,
        connector: "test",
        tool: "inspect",
        delivery_id: Some(INTENT),
    };
    for result in [
        client
            .list_connectors(ConnectorListOptions {
                scope: query.scope,
                delivery_id: query.delivery_id,
                offset: 7,
                limit: Some(5),
            })
            .await,
        client.list_connector_tools(query).await,
        client.discover_connector_tools("inspect", query).await,
        client.describe_connector_tool(selector).await,
    ] {
        let result = result.unwrap();
        assert!(!result.is_error);
        assert_eq!(result.structured_content, Some(json!({"items":[]})));
    }
    for outcome in outcomes {
        let args = serde_json::from_value(json!({"input":true})).unwrap();
        let result = client.call_connector_tool(selector, args).await.unwrap();
        assert!(result.is_error);
        assert_eq!(result.structured_content.unwrap()["code"], outcome);
        assert_eq!(result.content[0]["text"], "fixture");
    }
    assert_no_connection(mock.await.unwrap());
}

#[tokio::test]
async fn connector_mcp_does_not_follow_redirects_and_cannot_confirm_a_failed_call() {
    use owlspace_client::ConnectorToolSelector;
    use owlspace_types::connectors::ConnectorScope;

    let redirect_target = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target = format!("http://{}", redirect_target.local_addr().unwrap());
    let (origin, mock) = mock_http(3, move |index, _| {
        Some(match index {
            0 => Reply {
                status: 307,
                headers: vec![("Location", target.clone())],
                body: String::new(),
            },
            1 => Reply::bytes(504, "gateway timeout"),
            _ => Reply::json(200, &json!("x".repeat(2 * 1024 * 1024))),
        })
    })
    .await;
    let client = agent(&origin);
    let selector = ConnectorToolSelector {
        scope: ConnectorScope::Workspace,
        connector: "test",
        tool: "inspect",
        delivery_id: None,
    };
    assert!(
        client
            .list_connectors(ConnectorListOptions::default())
            .await
            .is_err()
    );
    assert!(matches!(
        client
            .call_connector_tool(selector, serde_json::Map::new())
            .await,
        Err(ClientError::UnknownCommit)
    ));
    assert!(matches!(
        client
            .list_connectors(ConnectorListOptions::default())
            .await,
        Err(ClientError::Protocol)
    ));
    assert_no_connection(redirect_target);
    assert_no_connection(mock.await.unwrap());
}

#[tokio::test]
async fn connector_mcp_trusts_only_the_exact_admission_response() {
    use owlspace_client::ConnectorToolSelector;
    use owlspace_types::{connectors::ConnectorScope, mcp::MCP_ADMISSION_HEADER};

    let admission = r#"{"code":"mcp_admission_rejected","executed":false}"#;
    let (origin, mock) = mock_http(8, move |index, _| {
        let mut reply = Reply::bytes(503, admission);
        if index != 1 {
            reply
                .headers
                .push((MCP_ADMISSION_HEADER, "rejected".into()));
        }
        match index {
            2 => reply.body = r#"{"code":"mcp_admission_rejected","executed":true}"#.into(),
            3 => reply.body = admission[..admission.len() - 1].into(),
            4 => reply.body.push_str(&" ".repeat(1024)),
            5 => reply
                .headers
                .push((MCP_ADMISSION_HEADER, "rejected".into())),
            6 => {
                reply.body =
                    r#"{"code":"mcp_admission_rejected","executed":false,"extra":null}"#.into();
            }
            7 => reply.status = 502,
            _ => (),
        }
        Some(reply)
    })
    .await;
    let client = agent(&origin);
    let selector = ConnectorToolSelector {
        scope: ConnectorScope::Workspace,
        connector: "test",
        tool: "inspect",
        delivery_id: None,
    };
    for index in 0..8 {
        let error = client
            .call_connector_tool(selector, serde_json::Map::new())
            .await
            .unwrap_err();
        if index == 0 {
            assert!(matches!(error, ClientError::McpAdmissionRejected));
        } else {
            assert!(
                matches!(error, ClientError::UnknownCommit),
                "{index}: {error:?}"
            );
        }
    }
    assert_no_connection(mock.await.unwrap());
}

#[tokio::test]
async fn connector_mcp_checks_final_serialized_bytes_before_network() {
    use owlspace_client::ConnectorToolSelector;
    use owlspace_types::{connectors::ConnectorScope, mcp::MAX_MCP_REQUEST_BYTES};

    let (origin, mock) = mock_http(1, |_, request| {
        assert_eq!(request.line, "POST /api/mcp HTTP/1.1");
        assert_eq!(request.bytes.len(), MAX_MCP_REQUEST_BYTES);
        Some(Reply::json(
            200,
            &json!({"jsonrpc":"2.0","id":1,"result":{"content":[]}}),
        ))
    })
    .await;
    let client = agent(&origin);
    let selector = ConnectorToolSelector {
        scope: ConnectorScope::Workspace,
        connector: "test",
        tool: "inspect",
        delivery_id: None,
    };
    let base = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":"call_write_tool","arguments":{
            "tool":"connectors.call_tool","workspace_id":WS,"arguments":{
                "scope":"workspace","connector":"test","tool":"inspect","delivery_id":null,
                "arguments":{"text":""},
            },
        }
    }})
    .to_string()
    .len();
    let padding = MAX_MCP_REQUEST_BYTES - base;
    let mut equal = "\u{1}".repeat(padding / 6);
    equal.push_str(&"x".repeat(padding % 6));
    let arguments = json!({"text": equal});
    client
        .call_connector_tool(selector, arguments.as_object().unwrap().clone())
        .await
        .unwrap();
    let listener = mock.await.unwrap();
    equal.push('x');
    let arguments = json!({"text": equal});
    assert!(matches!(
        client
            .call_connector_tool(selector, arguments.as_object().unwrap().clone())
            .await,
        Err(ClientError::McpRequestTooLarge)
    ));
    assert_no_connection(listener);
}
