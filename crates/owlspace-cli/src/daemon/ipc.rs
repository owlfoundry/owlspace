use std::{io, time::Duration};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

use crate::state::{ProfileAlias, StateHome};

use super::{DaemonError, DaemonStatus, ProfileOutcome, StopDisposition};

/// Private daemon control protocol version used in candidate verification.
pub const VERSION: u32 = 1;
const MAX_FRAME: usize = 256 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(20);
const DRAIN_RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Hello {
    Hello { protocol_version: u32 },
}

/// Local control requests. Handshake compatibility is required before any operation.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status {},
    Reload {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cancel_removal: Option<ProfileRemoval>,
    },
    DrainProfile {
        alias: ProfileAlias,
        installation_id: Uuid,
        operation_id: Uuid,
    },
    DeliveryInputFetched(DeliveryInputFetched),
    Stop {},
    StopForce {},
    StopForUpgrade {
        generation: Uuid,
        automatic: bool,
    },
}

/// Non-secret observation sent only after a successful fenced delivery fetch.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryInputFetched {
    pub alias: ProfileAlias,
    pub installation_id: Uuid,
    pub workspace_id: Uuid,
    pub agent_id: Uuid,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
    pub claim_generation: Uuid,
    pub carrier_epoch: i64,
}

/// Identity fence for abandoning a local removal after its drain completed.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRemoval {
    pub alias: ProfileAlias,
    pub installation_id: Uuid,
    pub operation_id: Uuid,
}

/// A redacted response to one local control request.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    Status { daemon: DaemonStatus },
    Reload { profiles: Vec<ProfileOutcome> },
    Drained,
    FetchObserved,
    Stopped { disposition: StopDisposition },
    RecoveryPending,
    LedgerUnreadable,
    ProfileChanged,
    DaemonChanged,
    Stopping,
    InvalidState,
}

async fn bounded<T>(
    future: impl Future<Output = Result<T, DaemonError>>,
) -> Result<T, DaemonError> {
    tokio::time::timeout(IO_TIMEOUT, future)
        .await
        .map_err(|_| DaemonError::IpcTimeout)?
}

async fn read<T: DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
) -> Result<T, DaemonError> {
    read_with_timeout(stream, IO_TIMEOUT).await
}

async fn read_with_timeout<T: DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
    timeout: Duration,
) -> Result<T, DaemonError> {
    tokio::time::timeout(timeout, async {
        let len = stream.read_u32().await? as usize;
        if len == 0 || len > MAX_FRAME {
            return Err(DaemonError::IpcProtocol);
        }
        let mut data = vec![0; len];
        stream.read_exact(&mut data).await?;
        serde_json::from_slice(&data).map_err(|_| DaemonError::IpcProtocol)
    })
    .await
    .map_err(|_| DaemonError::IpcTimeout)?
}

async fn write(
    stream: &mut (impl AsyncWrite + Unpin),
    value: &impl Serialize,
) -> Result<(), DaemonError> {
    let data = serde_json::to_vec(value).map_err(|_| DaemonError::IpcProtocol)?;
    let len = u32::try_from(data.len()).map_err(|_| DaemonError::IpcProtocol)?;
    if data.len() > MAX_FRAME {
        return Err(DaemonError::IpcProtocol);
    }
    bounded(async {
        stream.write_u32(len).await?;
        stream.write_all(&data).await?;
        stream.flush().await?;
        Ok(())
    })
    .await
}

pub(super) async fn recv(stream: &mut Stream) -> Result<Request, DaemonError> {
    let Hello::Hello { protocol_version } = read(stream).await?;
    // Even an incompatible client can identify the version before the server closes.
    write(
        stream,
        &Hello::Hello {
            protocol_version: VERSION,
        },
    )
    .await?;
    if protocol_version != VERSION {
        return Err(DaemonError::IpcVersion);
    }
    read(stream).await
}

pub(super) async fn reply(stream: &mut Stream, response: &Response) -> Result<(), DaemonError> {
    write(stream, response).await
}

/// Contact a running daemon; a missing or refused endpoint is not an IPC protocol failure.
/// # Errors
/// Reports unsafe state, incompatible IPC and bounded transport errors separately.
pub async fn call(home: &StateHome, request: &Request) -> Result<Option<Response>, DaemonError> {
    if !home.daemon_run_exists()? {
        return Ok(None);
    }
    let mut stream = match bounded(async { Ok(connect(home).await?) }).await {
        Ok(stream) => stream,
        Err(DaemonError::Io(err)) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        #[cfg(unix)]
        Err(DaemonError::Io(err)) if err.kind() == io::ErrorKind::ConnectionRefused => {
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    write(
        &mut stream,
        &Hello::Hello {
            protocol_version: VERSION,
        },
    )
    .await?;
    let Hello::Hello { protocol_version } = read(&mut stream).await?;
    if protocol_version != VERSION {
        return Err(DaemonError::IpcVersion);
    }
    let response = async {
        write(&mut stream, request).await?;
        let timeout = match request {
            Request::Stop {}
            | Request::StopForce {}
            | Request::StopForUpgrade { .. }
            | Request::DrainProfile { .. } => DRAIN_RESPONSE_TIMEOUT,
            _ => IO_TIMEOUT,
        };
        read_with_timeout(&mut stream, timeout).await.map(Some)
    }
    .await;
    if matches!(request, Request::Status {}) {
        response
    } else {
        response.map_err(|_| DaemonError::IpcUnknown)
    }
}

#[cfg(unix)]
pub(super) type Stream = tokio::net::UnixStream;

#[cfg(unix)]
pub(super) struct Endpoint {
    listener: tokio::net::UnixListener,
    path: std::path::PathBuf,
}

#[cfg(unix)]
impl Endpoint {
    /// The caller holds the daemon lock for this endpoint's entire lifetime.
    pub(super) fn bind(home: &StateHome) -> io::Result<Self> {
        let path = socket(home);
        // Rename does not validate the final path as a Unix socket address.
        std::os::unix::net::SocketAddr::from_pathname(&path)?;
        remove_stale_socket(&path)?;
        // The run directory is private. Publish the already private socket
        // atomically so a concurrent control request sees absent or ready.
        Self::prepare(path.with_extension("temp"))?.publish(path)
    }

    fn publish(mut self, path: std::path::PathBuf) -> io::Result<Self> {
        std::fs::rename(&self.path, &path)?;
        self.path = path;
        Ok(self)
    }

    fn prepare(path: std::path::PathBuf) -> io::Result<Self> {
        use std::{fs, os::unix::fs::PermissionsExt as _};

        remove_stale_socket(&path)?;
        let listener = tokio::net::UnixListener::bind(&path)?;
        let endpoint = Self { listener, path };
        fs::set_permissions(&endpoint.path, fs::Permissions::from_mode(0o600))?;
        Ok(endpoint)
    }

    pub(super) async fn accept(&mut self) -> io::Result<Stream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }
}

#[cfg(unix)]
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn remove_stale_socket(path: &std::path::Path) -> io::Result<()> {
    use std::{fs, os::unix::fs::FileTypeExt as _};

    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => fs::remove_file(path),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "IPC path is not a socket",
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(unix)]
fn socket(home: &StateHome) -> std::path::PathBuf {
    home.run_dir().join("daemon.sock")
}

#[cfg(unix)]
async fn connect(home: &StateHome) -> io::Result<Stream> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let path = socket(home);
    let meta = std::fs::symlink_metadata(&path)?;
    if !meta.file_type().is_socket()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o7777 != 0o600
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "IPC socket must be private",
        ));
    }
    Stream::connect(path).await
}

#[cfg(all(unix, test))]
#[tokio::test]
async fn unix_socket_is_private_before_publication() {
    let scratch = tempfile::tempdir().unwrap();
    let home = StateHome::open(scratch.path().canonicalize().unwrap().join("state")).unwrap();
    let _lock = home.daemon_lock().unwrap();
    let path = socket(&home);
    let staging = path.with_extension("temp");
    let prepared = Endpoint::prepare(staging.clone()).unwrap();
    assert_eq!(
        connect(&home).await.unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    let mut endpoint = prepared.publish(path.clone()).unwrap();
    assert!(!staging.exists());
    let _client = connect(&home).await.unwrap();
    let _server = endpoint.accept().await.unwrap();
    drop(endpoint);
    assert!(!path.exists());
}

#[cfg(all(unix, test))]
#[tokio::test]
async fn unix_socket_publication_respects_the_final_path_limit() {
    use std::os::unix::net::SocketAddr;

    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let root = |len: usize| base.join("s".repeat(len));
    let too_long = (1..=255)
        .find(|&len| SocketAddr::from_pathname(root(len).join("run/daemon.sock")).is_err())
        .expect("Unix socket path must reject a 255-byte component");
    assert!(too_long > 1, "temporary directory leaves no room for IPC");

    let fitting = StateHome::open(root(too_long - 1)).unwrap();
    let _fitting_lock = fitting.daemon_lock().unwrap();
    let mut endpoint = Endpoint::bind(&fitting).unwrap();
    let _client = connect(&fitting).await.unwrap();
    let _server = endpoint.accept().await.unwrap();

    let oversized = StateHome::open(root(too_long)).unwrap();
    let _oversized_lock = oversized.daemon_lock().unwrap();
    let Err(err) = Endpoint::bind(&oversized) else {
        panic!("endpoint published at a pathname clients cannot connect to");
    };
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    let path = socket(&oversized);
    assert!(!path.exists());
    assert!(!path.with_extension("temp").exists());
}

#[cfg(windows)]
pub(super) type Stream = tokio::net::windows::named_pipe::NamedPipeServer;

#[cfg(windows)]
pub(super) struct Endpoint {
    name: std::ffi::OsString,
    pending: Stream,
}

#[cfg(windows)]
impl Endpoint {
    pub(super) fn bind(home: &StateHome) -> io::Result<Self> {
        // Windows pipe names are in a shared namespace. Only the user can read
        // this nonce after the protected, exclusive first instance exists.
        let nonce = Uuid::new_v4();
        let name = pipe_name(home, nonce)?;
        let pending = claude_ide_windows::create_private_pipe(&name, true)?;
        home.publish_pipe_nonce(nonce).map_err(io::Error::other)?;
        Ok(Self { name, pending })
    }

    pub(super) async fn accept(&mut self) -> io::Result<Stream> {
        self.pending.connect().await?;
        let next = claude_ide_windows::create_private_pipe(&self.name, false)?;
        Ok(std::mem::replace(&mut self.pending, next))
    }
}

#[cfg(windows)]
fn pipe_name(home: &StateHome, nonce: Uuid) -> io::Result<std::ffi::OsString> {
    use sha2::{Digest, Sha256};
    use std::os::windows::ffi::OsStrExt;
    let sid = claude_ide_windows::current_user_sid()?;
    let root = home.run_dir().canonicalize()?;
    // Windows paths are normally case insensitive. Hash the canonical path's wide units.
    let root = root
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let hash = Sha256::digest(root);
    Ok(format!(r"\\.\pipe\owlspace-{sid}-{}-{nonce}", hex::encode(hash)).into())
}

#[cfg(windows)]
async fn connect(home: &StateHome) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    let nonce = home
        .pipe_nonce()
        .map_err(io::Error::other)?
        .ok_or(io::ErrorKind::NotFound)?;
    let name = pipe_name(home, nonce)?;
    // SECURITY_IDENTIFICATION: do not allow a pipe server to impersonate the caller.
    let mut options = ClientOptions::new();
    options.security_qos_flags(0x0001_0000);
    loop {
        match options.open(&name) {
            // ERROR_PIPE_BUSY: the server is between accepting and creating the next instance.
            Err(err) if err.raw_os_error() == Some(231) => {
                tokio::time::sleep(Duration::from_millis(20)).await
            }
            result => return result,
        }
    }
}

// Poll startup once before connecting: run_test binds the private endpoint
// before its first await. A real IPC round-trip then waits for reload to finish.
#[cfg(test)]
pub(crate) async fn start_test_daemon(
    home: &StateHome,
    managed: bool,
) -> (
    tokio::task::JoinHandle<Result<(), DaemonError>>,
    super::DaemonStatus,
) {
    let mut startup = Box::pin(super::run_with_mode(home.clone(), managed));
    assert!(
        futures_util::poll!(&mut startup).is_pending(),
        "daemon exited before IPC startup"
    );
    let mut running = tokio::spawn(startup);
    let response = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::select! {
            result = &mut running => panic!("daemon exited before IPC readiness: {result:?}"),
            status = call(home, &Request::Status {}) => status.unwrap(),
        }
    })
    .await;
    let Ok(Some(Response::Status { daemon })) = response else {
        running.abort();
        panic!("daemon did not return IPC status: {response:?}");
    };
    (running, daemon)
}

#[cfg(all(unix, test))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use serde_json::json;
    use tokio::net::UnixStream;

    use super::*;
    use crate::{daemon, state::StateError};

    #[tokio::test]
    async fn unconfigured_daemon_has_private_socket_exclusive_lock_and_fail_closed_control() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap().join("state");
        let home = StateHome::open(root).unwrap();
        let (running, status) = start_test_daemon(&home, false).await;
        assert!(status.profiles.is_empty());
        let generation = status.generation;
        let path = socket(&home);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o600);
        assert!(matches!(
            daemon::run_with_mode(home.clone(), false).await,
            Err(DaemonError::State(StateError::Locked))
        ));
        assert!(path.exists());
        let mut wrong_version = UnixStream::connect(&path).await.unwrap();
        write(
            &mut wrong_version,
            &Hello::Hello {
                protocol_version: VERSION + 1,
            },
        )
        .await
        .unwrap();
        let version: Hello = read(&mut wrong_version).await.unwrap();
        assert!(matches!(
            version,
            Hello::Hello {
                protocol_version: VERSION
            }
        ));
        let _ = write(&mut wrong_version, &json!({"type":"stop_force"})).await;
        assert!(read::<Response>(&mut wrong_version).await.is_err());
        for request in [
            json!({"type":"run_shell"}),
            json!({"type":"status", "leak_secrets":true}),
        ] {
            let mut invalid = UnixStream::connect(&path).await.unwrap();
            write(
                &mut invalid,
                &Hello::Hello {
                    protocol_version: VERSION,
                },
            )
            .await
            .unwrap();
            let _: Hello = read(&mut invalid).await.unwrap();
            write(&mut invalid, &request).await.unwrap();
            assert!(read::<Response>(&mut invalid).await.is_err());
        }
        let Some(Response::Status { daemon }) = call(&home, &Request::Status {}).await.unwrap()
        else {
            panic!("daemon must survive invalid control")
        };
        assert_eq!(daemon.generation, generation);
        assert!(daemon.profiles.is_empty());
        assert!(matches!(
            call(&home, &Request::Stop {}).await.unwrap(),
            Some(Response::Stopped { .. })
        ));
        running.await.unwrap().unwrap();
        assert!(!path.exists());
        assert!(home.run_dir().join("daemon.lock").exists());
    }

    #[tokio::test]
    async fn oversized_frame_is_rejected_before_allocating() {
        let (mut writer, mut reader) = tokio::io::duplex(16);
        writer.write_u32(u32::MAX).await.unwrap();
        assert!(matches!(
            read::<Hello>(&mut reader).await,
            Err(DaemonError::IpcProtocol)
        ));
    }
}

#[cfg(all(windows, test))]
#[tokio::test]
async fn windows_private_pipe_accepts_current_user_and_rejects_incompatible_control() {
    let scratch = tempfile::tempdir().unwrap();
    let home = StateHome::open(scratch.path().canonicalize().unwrap().join("state")).unwrap();
    let (running, status) = start_test_daemon(&home, false).await;
    assert!(status.profiles.is_empty());
    let generation = status.generation;
    let name = pipe_name(&home, home.pipe_nonce().unwrap().unwrap()).unwrap();
    // A second first instance fails even for the owning user. The daemon must
    // keep its originally authenticated endpoint throughout this exchange.
    assert!(claude_ide_windows::create_private_pipe(&name, true).is_err());
    assert_current_user_only(&name).await;
    let mut wrong_version = connect(&home).await.unwrap();
    write(
        &mut wrong_version,
        &Hello::Hello {
            protocol_version: VERSION + 1,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        read::<Hello>(&mut wrong_version).await.unwrap(),
        Hello::Hello {
            protocol_version: VERSION
        }
    ));
    assert!(read::<Response>(&mut wrong_version).await.is_err());
    assert!(
        matches!(call(&home, &Request::Status {}).await.unwrap(), Some(Response::Status { daemon }) if daemon.generation == generation)
    );
    assert!(matches!(
        call(&home, &Request::Stop {}).await.unwrap(),
        Some(Response::Stopped { .. })
    ));
    running.await.unwrap().unwrap();
    assert!(call(&home, &Request::Status {}).await.unwrap().is_none());
}

#[cfg(all(windows, test))]
async fn assert_current_user_only(name: &std::ffi::OsStr) {
    const SCRIPT: &str = r"
$ErrorActionPreference = 'Stop'
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
$rights = [System.IO.Pipes.PipeAccessRights]::ReadPermissions -bor [System.IO.Pipes.PipeAccessRights]::ReadWrite
$client = [System.IO.Pipes.NamedPipeClientStream]::new('.', $env:OWLSPACE_TEST_PIPE, $rights, [System.IO.Pipes.PipeOptions]::None, [System.Security.Principal.TokenImpersonationLevel]::Identification, [System.IO.HandleInheritability]::None)
try {
    $client.Connect(5000)
    $acl = $client.GetAccessControl()
    $rules = @($acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier]))
    if (-not $acl.AreAccessRulesProtected -or $rules.Count -ne 1 -or $rules[0].IdentityReference -ne $sid -or $rules[0].AccessControlType -ne [System.Security.AccessControl.AccessControlType]::Allow) { exit 1 }
} finally { $client.Dispose() }
";
    let name = name.to_str().unwrap().strip_prefix(r"\\.\pipe\").unwrap();
    let mut command = tokio::process::Command::new("powershell.exe");
    command
        .kill_on_drop(true)
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("OWLSPACE_TEST_PIPE", name);
    #[path = "../../tests/fixtures/process.rs"]
    mod test_process;
    let output = test_process::collect(command, std::time::Duration::from_secs(15), None)
        .await
        .expect("run private pipe ACL probe");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
