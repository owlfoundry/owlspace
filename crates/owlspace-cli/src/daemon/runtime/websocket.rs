use std::{
    io,
    net::{Ipv4Addr, SocketAddrV4},
};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::{net::TcpStream, time};
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use super::{
    NATIVE_INPUT_FRAME_BYTES,
    native::invalid,
    stdio::{WRITE, encode},
};

const MAX_MESSAGE: usize = 1024 * 1024;

pub(super) struct Ws(WebSocketStream<TcpStream>);

impl Ws {
    // No configurable host, DNS, proxy, authentication header, or redirects.
    pub(super) async fn connect(port: u16, owner: u32) -> io::Result<Self> {
        if port == 0 {
            return Err(invalid());
        }
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let stream = TcpStream::connect(address).await?;
        verify_owner(&stream, port, owner).await?;
        Self::upgrade(stream, address).await
    }

    #[cfg(test)]
    pub(super) async fn loopback_fixture(port: u16) -> io::Result<Self> {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        Self::upgrade(TcpStream::connect(address).await?, address).await
    }

    async fn upgrade(stream: TcpStream, address: SocketAddrV4) -> io::Result<Self> {
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE))
            .max_write_buffer_size(2 * MAX_MESSAGE);
        let (socket, _) =
            client_async_with_config(format!("ws://{address}/"), stream, Some(limits))
                .await
                .map_err(|_| invalid())?;
        Ok(Self(socket))
    }

    pub(super) async fn send(&mut self, frame: &Value) -> io::Result<()> {
        let mut message = encode(frame, NATIVE_INPUT_FRAME_BYTES)?;
        message.pop();
        let text = String::from_utf8(message).map_err(|_| invalid())?;
        time::timeout(WRITE, self.0.send(Message::text(text)))
            .await?
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub(super) async fn next(&mut self) -> io::Result<Value> {
        loop {
            let message = self
                .0
                .next()
                .await
                .ok_or(io::ErrorKind::UnexpectedEof)?
                .map_err(|_| invalid())?;
            match message {
                Message::Text(text) => {
                    return serde_json::from_str(text.as_str()).map_err(|_| invalid());
                }
                Message::Ping(_) => time::timeout(WRITE, self.0.flush())
                    .await?
                    .map_err(|_| io::ErrorKind::BrokenPipe)?,
                Message::Pong(_) => (),
                Message::Close(_) => return Err(io::ErrorKind::UnexpectedEof.into()),
                _ => return Err(invalid()),
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn verify_owner(_: &TcpStream, _: u16, _: u32) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(target_os = "linux")]
async fn verify_owner(stream: &TcpStream, port: u16, owner: u32) -> io::Result<()> {
    use std::{
        fs,
        io::{BufRead, BufReader, Read},
        time::Duration,
    };

    let loopback = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
    let local = format!("{loopback:08X}:{port:04X}");
    let remote = format!("{loopback:08X}:{:04X}", stream.local_addr()?.port());
    let fds = format!("/proc/{owner}/fd");
    // Check the *accepted* socket, not just the listener. A fresh port is not
    // proof of ownership. No HTTP upgrade or secret may cross this socket until
    // the kernel identifies its exact peer as the unreaped child we spawned.
    for _ in 0..20 {
        let fd_names = fs::read_dir(&fds)?;
        let tcp = BufReader::new(fs::File::open("/proc/net/tcp")?.take(4 * 1024 * 1024));
        for row in tcp.lines() {
            let row = row?;
            let mut fields = row.split_ascii_whitespace();
            if fields.nth(1) != Some(local.as_str())
                || fields.next() != Some(remote.as_str())
                || fields.next() != Some("01")
            {
                continue;
            }
            let Some(inode) = fields.nth(5).filter(|inode| *inode != "0") else {
                break; // The process has not accepted the connection yet.
            };
            let link = format!("socket:[{inode}]");
            if fd_names.take(8192).filter_map(Result::ok).any(|fd| {
                fs::read_link(fd.path()).is_ok_and(|target| target.as_os_str() == link.as_str())
            }) {
                return Ok(());
            }
            break;
        }
        time::sleep(Duration::from_millis(25)).await;
    }
    Err(io::ErrorKind::PermissionDenied.into())
}
