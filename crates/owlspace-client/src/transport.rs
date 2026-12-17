use std::time::Duration;

use reqwest::{
    Client, Method, RequestBuilder, Response,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::de::DeserializeOwned;
use url::{Host, Url};
use uuid::Uuid;

use crate::{
    AgentCredential, ClientError, MachineCredential, ScopedPat,
    error::{Surface, check_status},
};

const MAX_JSON_BYTES: usize = 16 * 1024 * 1024;

/// An unauthenticated client for one OwlSpace deployment origin.
#[derive(Clone)]
pub struct OwlSpaceClient {
    pub(crate) origin: Url,
    pub(crate) http: Client,
}

/// Machine transport operations, authenticated with a Machine credential only.
#[derive(Clone)]
pub struct MachineClient {
    pub(crate) base: OwlSpaceClient,
    pub(crate) credential: MachineCredential,
}

/// Workspace API operations. Agent-only methods exist only on `WorkspaceClient<AgentCredential>`.
#[derive(Clone)]
pub struct WorkspaceClient<C> {
    pub(crate) base: OwlSpaceClient,
    pub(crate) org: Uuid,
    pub(crate) workspace: Uuid,
    pub(crate) credential: C,
    authorization: HeaderValue,
}

pub(crate) fn is_safe_http(url: &Url) -> bool {
    let loopback = match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.octets() == [127, 0, 0, 1],
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && (url.scheme() == "https" || url.scheme() == "http" && loopback)
}

/// Parse and canonicalize an OwlSpace deployment origin.
///
/// # Errors
/// Rejects non-origins and insecure HTTP except for explicit loopback hosts.
pub fn deployment_origin(value: &str) -> Result<Url, ClientError> {
    let url = Url::parse(value).map_err(|_| ClientError::InvalidUrl)?;
    // Check the original authority too: URL normalization accepts numeric IPv4 aliases.
    let authority = value.split_once("://").and_then(|(scheme, tail)| {
        if !scheme.eq_ignore_ascii_case(url.scheme()) {
            return None;
        }
        let (authority, rest) = tail.split_once('/').unwrap_or((tail, ""));
        rest.is_empty().then_some(authority)
    });
    let valid_authority = authority.is_some_and(|authority| {
        !authority.is_empty()
            && !authority.contains(['@', '\\'])
            && (url.scheme() != "http"
                || ["localhost", "127.0.0.1", "[::1]"].iter().any(|host| {
                    authority.eq_ignore_ascii_case(host)
                        || authority
                            .get(..host.len())
                            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(host))
                            && authority.as_bytes().get(host.len()) == Some(&b':')
                }))
    });
    if !valid_authority
        || !is_safe_http(&url)
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ClientError::InvalidUrl);
    }
    Ok(url)
}

impl OwlSpaceClient {
    /// Create a deployment client. Redirects and automatic retries are disabled.
    ///
    /// # Errors
    /// Rejects invalid origins or failure to initialize the HTTP transport.
    pub fn new(origin: &str) -> Result<Self, ClientError> {
        let origin = deployment_origin(origin)?;
        let builder = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60));
        let builder = if origin.scheme() == "http" {
            builder.no_proxy()
        } else {
            builder
        };
        let http = builder.build().map_err(|_| ClientError::Transport)?;
        Ok(Self { origin, http })
    }

    /// Return the canonical deployment origin, without credentials or query parameters.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.origin
    }

    #[must_use]
    pub fn machine(&self, credential: MachineCredential) -> MachineClient {
        MachineClient {
            base: self.clone(),
            credential,
        }
    }

    #[must_use]
    pub fn workspace_agent(
        &self,
        org: Uuid,
        workspace: Uuid,
        credential: AgentCredential,
    ) -> WorkspaceClient<AgentCredential> {
        self.workspace(org, workspace, credential.0.clone(), credential)
    }

    /// Construct a client for an authorized PAT Workspace.
    ///
    /// # Errors
    /// Rejects Workspaces and Organizations outside the PAT metadata.
    pub fn workspace_pat(
        &self,
        org: Uuid,
        workspace: Uuid,
        credential: ScopedPat,
    ) -> Result<WorkspaceClient<ScopedPat>, ClientError> {
        if org != credential.organization_id || !credential.workspaces.contains(&workspace) {
            return Err(ClientError::CredentialScope);
        }
        Ok(self.workspace(org, workspace, credential.header.clone(), credential))
    }

    fn workspace<C>(
        &self,
        org: Uuid,
        workspace: Uuid,
        authorization: HeaderValue,
        credential: C,
    ) -> WorkspaceClient<C> {
        WorkspaceClient {
            base: self.clone(),
            org,
            workspace,
            authorization,
            credential,
        }
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut url = self.origin.clone();
        url.set_path(path);
        self.http.request(method, url)
    }
}

impl MachineClient {
    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.base
            .request(method, path)
            .header(AUTHORIZATION, self.credential.0.clone())
    }
}

impl<C> WorkspaceClient<C> {
    #[must_use]
    pub fn credential(&self) -> &C {
        &self.credential
    }

    pub(crate) fn path(&self, tail: &str) -> String {
        format!(
            "/api/machine/organizations/{}/workspaces/{}{tail}",
            self.org, self.workspace
        )
    }

    pub(crate) fn authorize(&self, request: RequestBuilder) -> RequestBuilder {
        request.header(AUTHORIZATION, self.authorization.clone())
    }

    pub(crate) fn request(&self, method: Method, tail: &str) -> RequestBuilder {
        self.authorize(self.base.request(method, &self.path(tail)))
    }
}

fn transport_error(error: &reqwest::Error, mutation: bool) -> ClientError {
    if mutation && !error.is_connect() && !error.is_builder() && !error.is_decode() {
        ClientError::UnknownCommit
    } else {
        ClientError::Transport
    }
}

pub(crate) async fn send(
    request: RequestBuilder,
    surface: Surface,
) -> Result<(Response, bool), ClientError> {
    send_request(request, surface, false).await
}

pub(crate) async fn send_request(
    request: RequestBuilder,
    surface: Surface,
    read_only: bool,
) -> Result<(Response, bool), ClientError> {
    let (client, request) = request.build_split();
    let request = request.map_err(|_| ClientError::Transport)?;
    let mutation = !read_only && !request.method().is_safe();
    let response = client
        .execute(request)
        .await
        .map_err(|error| transport_error(&error, mutation))?;
    Ok((check_status(response, surface).await?, mutation))
}

pub(crate) async fn json<T: DeserializeOwned>(
    request: RequestBuilder,
    surface: Surface,
) -> Result<T, ClientError> {
    decode_json(send(request, surface).await?).await
}

/// A read-only POST keeps secrets in the body, without creating an uncertain mutation.
pub(crate) async fn json_read<T: DeserializeOwned>(
    request: RequestBuilder,
    surface: Surface,
) -> Result<T, ClientError> {
    decode_json(send_request(request, surface, true).await?).await
}

pub(crate) async fn decode_json<T: DeserializeOwned>(
    (mut response, mutation): (Response, bool),
) -> Result<T, ClientError> {
    let invalid_response = || {
        if mutation {
            ClientError::UnknownCommit
        } else {
            ClientError::Protocol
        }
    };
    if response
        .content_length()
        .is_some_and(|bytes| bytes > MAX_JSON_BYTES as u64)
    {
        return Err(invalid_response());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| transport_error(&error, mutation))?
    {
        if chunk.len() > MAX_JSON_BYTES - bytes.len() {
            return Err(invalid_response());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| invalid_response())
}

pub(crate) fn idempotency(request: RequestBuilder, key: Option<&str>) -> RequestBuilder {
    match key {
        Some(key) => request.header("Idempotency-Key", key),
        None => request,
    }
}

pub(crate) async fn empty(request: RequestBuilder, surface: Surface) -> Result<(), ClientError> {
    send(request, surface).await.map(|_| ())
}

// Define simple endpoints without erasing the request or response DTO types.
macro_rules! endpoint {
    ($name:ident ($($arg:ident : $ty:ty),* $(,)?) -> $ret:ty, $surface:ident, $send:ident, $method:ident, $path:expr $(, $call:ident($($value:expr),* $(,)?))* $(,)?) => {
        /// # Errors
        /// Returns a request or protocol failure. Reconcile uncertain writes before retrying.
        pub async fn $name(&self, $($arg: $ty),*) -> Result<$ret, $crate::ClientError> {
            let request = self.request(reqwest::Method::$method, &$path)$(.$call($($value),*))*;
            $crate::transport::$send(request, $crate::error::Surface::$surface).await
        }
    };
}
pub(crate) use endpoint;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    #[tokio::test]
    async fn json_limit_applies_to_streams_without_content_length() {
        async fn fetch(size: usize, method: Method) -> Result<bool, ClientError> {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client =
                OwlSpaceClient::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
            let server = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = BufReader::new(&mut socket);
                let mut line = String::new();
                while request.read_line(&mut line).await.unwrap() != 0 && line != "\r\n" {
                    line.clear();
                }
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\ntrue")
                    .await
                    .unwrap();
                // Valid JSON at either size; the extra bytes are whitespace.
                let block = [b' '; 8192];
                let mut remaining = size - 4;
                while remaining > 0 {
                    let len = remaining.min(block.len());
                    if socket.write_all(&block[..len]).await.is_err() {
                        break;
                    }
                    remaining -= len;
                }
            };
            let both = Box::pin(async {
                tokio::join!(json(client.request(method, "/"), Surface::General), server)
            });
            let (result, ()) = tokio::time::timeout(Duration::from_secs(10), both)
                .await
                .expect("client and streaming test server must both finish");
            result
        }

        assert!(fetch(MAX_JSON_BYTES, Method::GET).await.unwrap());
        assert!(matches!(
            fetch(MAX_JSON_BYTES + 1, Method::GET).await,
            Err(ClientError::Protocol)
        ));
        assert!(matches!(
            fetch(MAX_JSON_BYTES + 1, Method::POST).await,
            Err(ClientError::UnknownCommit)
        ));
    }
}
