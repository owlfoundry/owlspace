//! Core-owned Remote MCP connector configuration, catalog, and execution.

pub(crate) mod oauth;
pub(crate) mod presets;
mod remote_mcp;
pub(crate) mod search;
mod secrets;
mod store;
mod url;

use std::{sync::Arc, time::Instant};

use owlspace_types::connectors::{
    ConnectorAuthKind, ConnectorCredentials, ConnectorScope, ConnectorSummary, CreateConnector,
    UpdateConnector,
};
use rmcp::model::{CallToolResult, JsonObject};
use sqlx::{Postgres, Transaction};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{
        InviteScope, WorkspaceScope,
        records::{AuditActor, AuditOutcome, audit},
    },
    config::ConfigError,
};

use store::Remote;
pub(crate) use store::{Configuration, Directory, ToolRow};

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error("{0}")]
    Invalid(&'static str),
    #[error("connector not found")]
    NotFound,
    #[error("connector configuration or catalog revision conflict")]
    Revision,
    #[error("connector slug already exists in this namespace")]
    SlugExists,
    #[error("connector requires OAuth authorization")]
    NeedsAuth,
    #[error("connector encryption is unavailable")]
    Encryption,
    #[error("connector concurrency limit reached")]
    Busy,
    #[error("connector database operation failed")]
    Database(#[from] sqlx::Error),
}

#[derive(Clone)]
pub(crate) struct Connectors {
    pub(crate) allow_private_http: bool,
    key: Option<secrets::Key>,
    http: reqwest::Client,
    permits: Arc<Semaphore>,
}

impl Connectors {
    pub(crate) fn new(
        allow_private_http: bool,
        master: Option<[u8; 32]>,
    ) -> Result<Self, ConfigError> {
        let key = master
            .map(secrets::Key::new)
            .transpose()
            .map_err(|_| ConfigError::Auth("cannot initialize connector encryption"))?;
        let http = remote_mcp::client()
            .map_err(|_| ConfigError::Auth("cannot initialize the connector HTTP client"))?;
        Ok(Self {
            allow_private_http,
            key,
            http,
            permits: Arc::new(Semaphore::new(64)),
        })
    }

    fn try_io_permit(&self) -> Result<OwnedSemaphorePermit, Error> {
        self.permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Busy)
    }

    pub(crate) async fn create(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        directory: Directory,
        input: CreateConnector,
    ) -> Result<Uuid, Error> {
        let (workspace_id, owner_account_id) = directory.namespace(input.scope)?;
        let configuration = Configuration {
            id: Uuid::new_v4(),
            organization_id: directory.organization_id,
            workspace_id,
            owner_account_id,
            scope: input.scope,
            slug: input.slug,
            title: input.title,
            description: input.description,
            enabled: input.enabled.unwrap_or(true),
            endpoint_url: input.endpoint_url,
            auth_kind: input.auth_kind,
            encrypted_secret: None,
            header_names: Vec::new(),
            key_version: secrets::KEY_VERSION,
            revision: 1,
            catalog_revision: 0,
            preset_key: input.preset_key,
            status: String::new(),
            token_version: 0,
            refresh_deadline: None,
            claim_expired: false,
        };
        let mut configuration = self.validate(configuration)?;
        (configuration.encrypted_secret, configuration.header_names) =
            self.encrypt(&configuration.binding(), input.credentials)?;
        configuration.insert(tx).await?;
        Ok(configuration.id)
    }

    pub(crate) async fn update(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        directory: Directory,
        id: Uuid,
        input: UpdateConnector,
    ) -> Result<(), Error> {
        let mut configuration = directory.configuration(tx, id).await?;
        if configuration.revision != input.expected_revision {
            return Err(Error::Revision);
        }
        let previous_url = configuration.endpoint_url.clone();
        let previous_auth = configuration.auth_kind;
        configuration.slug = input.slug.unwrap_or(configuration.slug);
        configuration.title = input.title.unwrap_or(configuration.title);
        configuration.description = input.description.unwrap_or(configuration.description);
        configuration.enabled = input.enabled.unwrap_or(configuration.enabled);
        configuration.endpoint_url = input.endpoint_url.unwrap_or(configuration.endpoint_url);
        configuration.auth_kind = input.auth_kind.unwrap_or(configuration.auth_kind);
        if let Some(preset) = input.preset_key {
            configuration.preset_key = preset;
        }
        let mut configuration = self.validate(configuration)?;
        let endpoint_changed = configuration.endpoint_url != previous_url;
        let auth_changed = configuration.auth_kind != previous_auth;
        let replace_secret = endpoint_changed || auth_changed || input.credentials.is_some();
        let oauth = configuration.auth_kind == ConnectorAuthKind::OAuth2;
        let clear_catalog = endpoint_changed || auth_changed || (oauth && replace_secret);
        let oauth_connected =
            oauth && !replace_secret && self.prepare_oauth_edit(tx, &configuration).await?;
        if replace_secret {
            configuration.key_version = secrets::KEY_VERSION;
            (configuration.encrypted_secret, configuration.header_names) =
                self.encrypt(&configuration.binding(), input.credentials)?;
        }
        configuration
            .update(tx, replace_secret, clear_catalog, oauth_connected)
            .await
    }

    fn encrypt(
        &self,
        binding: &secrets::Binding<'_>,
        credentials: Option<ConnectorCredentials>,
    ) -> Result<(Option<Vec<u8>>, Vec<String>), Error> {
        if binding.auth_kind == ConnectorAuthKind::OAuth2 {
            Ok((
                oauth::encrypt_static(
                    self.key.as_ref(),
                    binding,
                    credentials,
                    self.allow_private_http,
                )?,
                Vec::new(),
            ))
        } else {
            secrets::encrypt(self.key.as_ref(), binding, credentials)
        }
    }

    fn validate(&self, mut configuration: Configuration) -> Result<Configuration, Error> {
        if !crate::skills::valid_slug(&configuration.slug) {
            return Err(Error::Invalid(
                "connector slug must be a 1–64 character lowercase slug",
            ));
        }
        configuration.title = configuration.title.trim().to_owned();
        if configuration.title.is_empty() || configuration.title.chars().count() > 128 {
            return Err(Error::Invalid("connector title must be 1–128 characters"));
        }
        if configuration.description.chars().count() > 512 {
            return Err(Error::Invalid(
                "connector description must be at most 512 characters",
            ));
        }
        if configuration
            .preset_key
            .as_ref()
            .is_some_and(|key| !presets::PRESETS.iter().any(|preset| preset.key == key))
        {
            return Err(Error::Invalid("unknown connector preset"));
        }
        configuration.endpoint_url =
            url::parse(&configuration.endpoint_url, self.allow_private_http).map_err(|_| {
                Error::Invalid("connector endpoint URL violates the deployment URL policy")
            })?;
        Ok(configuration)
    }

    async fn prepare(
        &self,
        auth: &AuthService,
        configuration: Configuration,
    ) -> Result<Prepared, Error> {
        let endpoint =
            url::parse(&configuration.endpoint_url, self.allow_private_http).map_err(|_| {
                Error::Invalid("connector endpoint URL violates the deployment URL policy")
            })?;
        let (headers, oauth_token_version) = match configuration.auth_kind {
            ConnectorAuthKind::None => (secrets::Headers::default(), None),
            ConnectorAuthKind::OAuth2 => {
                let (headers, version) = self.oauth_headers(auth, &configuration).await?;
                (headers, Some(version))
            }
            _ => (
                secrets::Headers::from_values(
                    self.key.as_ref().ok_or(Error::Encryption)?.open(
                        &configuration.binding(),
                        None,
                        configuration
                            .encrypted_secret
                            .as_deref()
                            .ok_or(Error::Encryption)?,
                    )?,
                )
                .map_err(|_| Error::Encryption)?,
                None,
            ),
        };
        Ok(Prepared {
            endpoint,
            headers: Arc::new(headers),
            oauth_token_version,
            remote: Remote::from(configuration),
        })
    }

    pub(crate) async fn refresh(
        &self,
        auth: &AuthService,
        directory: Directory,
        configuration: Configuration,
    ) -> Result<ConnectorSummary, Error> {
        let permit = self.try_io_permit()?;
        let prepared = self.prepare(auth, configuration).await?;
        let result = remote_mcp::refresh_catalog(&self.http, &prepared).await;
        drop(permit);
        if matches!(result, Err(remote_mcp::Failure::Unauthorized))
            && let Some(version) = prepared.oauth_token_version
        {
            self.invalidate_oauth(auth, &prepared.remote, version)
                .await?;
            return Err(Error::NeedsAuth);
        }
        let mut tx = auth.begin().await?;
        prepared.remote.publish(&mut tx, result).await?;
        let summary = directory.summary(&mut tx, prepared.remote.id, self).await?;
        tx.commit().await?;
        Ok(summary)
    }

    pub(crate) async fn call(
        &self,
        auth: &AuthService,
        scope: WorkspaceScope,
        actor: AuditActor,
        configuration: Configuration,
        tool: String,
        arguments: JsonObject,
    ) -> Result<CallToolResult, Error> {
        let permit = self.try_io_permit()?;
        let prepared = self.prepare(auth, configuration).await?;
        let started = Instant::now();
        let execution = remote_mcp::call_tool(&self.http, &prepared, &tool, arguments).await;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        drop(permit);
        let outcome = execution.outcome();
        let recorded: Result<(), AuthError> = async {
            let mut tx = auth.begin().await?;
            audit(
                &mut tx,
                InviteScope::Workspace(scope),
                actor,
                prepared.remote.id,
                AuditOutcome::ConnectorCall {
                    scope: prepared.remote.scope.as_str(),
                    slug: &prepared.remote.slug,
                    tool: &tool,
                    outcome,
                    duration_ms,
                },
            )
            .await?;
            tx.commit().await?;
            Ok(())
        }
        .await;
        if let Err(error) = recorded {
            tracing::error!(
                organization_id = %scope.organization_id,
                workspace_id = %scope.workspace_id,
                connector_id = %prepared.remote.id,
                outcome,
                error = %error,
                "Failed to record connector call audit event"
            );
        }
        if execution.unauthorized()
            && let Some(version) = prepared.oauth_token_version
        {
            self.invalidate_oauth(auth, &prepared.remote, version)
                .await?;
            return Err(Error::NeedsAuth);
        }
        Ok(execution.result())
    }
}

pub(crate) struct Prepared {
    endpoint: String,
    headers: Arc<secrets::Headers>,
    oauth_token_version: Option<i64>,
    remote: Remote,
}

pub(crate) fn scope_from_db(scope: &str) -> ConnectorScope {
    match scope {
        "organization" => ConnectorScope::Organization,
        "workspace" => ConnectorScope::Workspace,
        "personal" => ConnectorScope::Personal,
        _ => unreachable!("connector scope constraint"),
    }
}
