//! Core-owned Remote MCP connector configuration, catalog, and execution.

mod remote_mcp;
pub(crate) mod search;
mod secrets;
mod store;
mod url;

use std::{sync::Arc, time::Instant};

use owlspace_types::connectors::{
    ConnectorScope, ConnectorSummary, CreateConnector, UpdateConnector,
};
use rmcp::model::{CallToolResult, JsonObject};
use sqlx::{Postgres, Transaction};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::{
    auth::{AuthError, AuthService},
    authority::{
        InviteScope, WorkspaceScope,
        records::{AuditActor, AuditOutcome, audit},
    },
    config::ConfigError,
};

use store::{Configuration, Remote};
pub(crate) use store::{Directory, ToolRow};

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
        };
        let mut configuration = self.validate(configuration)?;
        (configuration.encrypted_secret, configuration.header_names) = secrets::encrypt(
            self.key.as_ref(),
            &configuration.binding(),
            input.credentials,
        )?;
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
        let mut configuration = self.validate(configuration)?;
        let endpoint_changed = configuration.endpoint_url != previous_url;
        if endpoint_changed
            || configuration.auth_kind != previous_auth
            || input.credentials.is_some()
        {
            configuration.key_version = secrets::KEY_VERSION;
            (configuration.encrypted_secret, configuration.header_names) = secrets::encrypt(
                self.key.as_ref(),
                &configuration.binding(),
                input.credentials,
            )?;
        }
        configuration.update(tx, endpoint_changed).await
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
        configuration.endpoint_url =
            url::parse(&configuration.endpoint_url, self.allow_private_http).map_err(|_| {
                Error::Invalid("connector endpoint URL violates the deployment URL policy")
            })?;
        Ok(configuration)
    }

    pub(crate) fn prepare(&self, configuration: Configuration) -> Result<Prepared, Error> {
        let endpoint =
            url::parse(&configuration.endpoint_url, self.allow_private_http).map_err(|_| {
                Error::Invalid("connector endpoint URL violates the deployment URL policy")
            })?;
        let headers =
            if configuration.auth_kind == owlspace_types::connectors::ConnectorAuthKind::None {
                secrets::Headers::default()
            } else {
                self.key.as_ref().ok_or(Error::Encryption)?.open(
                    &configuration.binding(),
                    configuration
                        .encrypted_secret
                        .as_deref()
                        .ok_or(Error::Encryption)?,
                )?
            };
        Ok(Prepared {
            endpoint,
            headers: Arc::new(headers),
            remote: Remote::from(configuration),
        })
    }

    pub(crate) async fn refresh(
        &self,
        auth: &AuthService,
        directory: Directory,
        prepared: Prepared,
    ) -> Result<ConnectorSummary, Error> {
        let permit = self
            .permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let result = remote_mcp::refresh_catalog(&self.http, &prepared).await;
        drop(permit);
        let mut tx = auth.begin().await?;
        prepared.remote.publish(&mut tx, result).await?;
        let summary = directory.summary(&mut tx, prepared.remote.id).await?;
        tx.commit().await?;
        Ok(summary)
    }

    pub(crate) async fn call(
        &self,
        auth: &AuthService,
        scope: WorkspaceScope,
        actor: AuditActor,
        prepared: Prepared,
        tool: String,
        arguments: JsonObject,
    ) -> Result<CallToolResult, Error> {
        let permit = self
            .permits
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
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
        Ok(execution.result())
    }
}

pub(crate) struct Prepared {
    endpoint: String,
    headers: Arc<secrets::Headers>,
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
