use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use owlspace_types::ws::{MACHINE_CARRIER_EPOCH_HEADER, MACHINE_WS_PATH};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{
        Error, Message,
        client::IntoClientRequest,
        http::{HeaderMap, header::AUTHORIZATION},
    },
};
use uuid::Uuid;

use crate::{
    ClientError, MachineClient,
    error::{Surface, status_error},
};

pub use owlspace_types::ws::{
    GatewayMachineFrame as MachineWsServerMessage, MachineWsFrame as MachineWsClientMessage,
};

/// Authenticated Machine carrier using the protocol's text-JSON frames.
pub struct MachineWsStream(WebSocketStream<MaybeTlsStream<TcpStream>>);

/// One application-level event from the Gateway.
#[derive(Debug, PartialEq, Eq)]
pub enum MachineWsEvent {
    Frame(MachineWsServerMessage),
    GatewayPong,
}

fn epoch(headers: &HeaderMap) -> Result<i64, ClientError> {
    let values = headers.get_all(MACHINE_CARRIER_EPOCH_HEADER);
    let mut values = values.iter();
    let epoch = values
        .next()
        .and_then(|header| header.to_str().ok())
        .and_then(|value| {
            value
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| value.parse::<i64>().ok())
                .flatten()
        });
    match epoch {
        Some(value) if value > 0 && values.next().is_none() => Ok(value),
        _ => Err(ClientError::Protocol),
    }
}

impl MachineClient {
    /// Open a single Machine carrier and return its assigned positive epoch.
    /// Tungstenite performs one handshake and does not follow redirect responses.
    /// # Errors
    /// Rejects authorization/transport failures and absent, duplicate or invalid epochs.
    pub async fn connect_ws(
        &self,
        workspace_id: Uuid,
        generation: Uuid,
    ) -> Result<(MachineWsStream, i64), ClientError> {
        let mut url = self.base.origin.clone();
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme)
            .map_err(|()| ClientError::InvalidUrl)?;
        url.set_path(MACHINE_WS_PATH);
        url.query_pairs_mut()
            .append_pair("workspace_id", &workspace_id.to_string())
            .append_pair("generation", &generation.to_string());
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| ClientError::Protocol)?;
        request
            .headers_mut()
            .insert(AUTHORIZATION, self.credential.0.clone());
        let (stream, response) =
            tokio::time::timeout(Duration::from_secs(15), connect_async(request))
                .await
                .map_err(|_| ClientError::Transport)?
                .map_err(|error| match error {
                    Error::Http(response) => status_error(response.status(), &[], Surface::General),
                    _ => ClientError::Transport,
                })?;
        Ok((MachineWsStream(stream), epoch(response.headers())?))
    }
}

impl MachineWsStream {
    /// Send a typed Machine frame.
    /// # Errors
    /// Returns serialization or WebSocket transport failures.
    pub async fn send(&mut self, frame: &MachineWsClientMessage) -> Result<(), ClientError> {
        let frame = serde_json::to_string(frame).map_err(|_| ClientError::Protocol)?;
        self.0
            .send(Message::Text(frame.into()))
            .await
            .map_err(|_| ClientError::Transport)
    }

    /// Send the Gateway's local keepalive probe, without calling Core.
    /// # Errors
    /// Returns a WebSocket transport failure if the probe cannot be sent.
    pub async fn ping_gateway(&mut self) -> Result<(), ClientError> {
        self.0
            .send(Message::Text("ping".into()))
            .await
            .map_err(|_| ClientError::Transport)
    }

    /// Receive the next business frame, or `None` on close. Gateway pongs are consumed.
    /// # Errors
    /// Returns a protocol error for invalid frames and transport errors for failed reads.
    pub async fn receive(&mut self) -> Result<Option<MachineWsServerMessage>, ClientError> {
        while let Some(event) = self.receive_event().await? {
            if let MachineWsEvent::Frame(frame) = event {
                return Ok(Some(frame));
            }
        }
        Ok(None)
    }

    /// Receive a business frame or a Gateway pong, in wire order, or `None` on close.
    /// # Errors
    /// Returns a protocol error for invalid frames and transport errors for failed reads.
    pub async fn receive_event(&mut self) -> Result<Option<MachineWsEvent>, ClientError> {
        while let Some(message) = self.0.next().await {
            match message.map_err(|_| ClientError::Transport)? {
                Message::Text(text) if text == "pong" => {
                    return Ok(Some(MachineWsEvent::GatewayPong));
                }
                Message::Text(text) => {
                    return serde_json::from_str(&text)
                        .map(|frame| Some(MachineWsEvent::Frame(frame)))
                        .map_err(|_| ClientError::Protocol);
                }
                Message::Close(_) => return Ok(None),
                Message::Ping(_) => self.0.flush().await.map_err(|_| ClientError::Transport)?,
                Message::Pong(_) => (),
                _ => return Err(ClientError::Protocol),
            }
        }
        Ok(None)
    }

    /// Initiate a WebSocket close handshake.
    /// # Errors
    /// Returns a transport error if the close frame cannot be sent.
    pub async fn close(mut self) -> Result<(), ClientError> {
        self.0.close(None).await.map_err(|_| ClientError::Transport)
    }
}
