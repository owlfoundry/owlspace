//! Organization key and connector binding transactions. HTTP runs between transactions.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use owlspace_types::connectors::{
    ComposioConfigStatus, ComposioToolkit, ComposioToolkitPage, ComposioToolkitQuery,
    ConnectorAuthKind, ConnectorSummary,
};
use reqwest::{Method, StatusCode};
use ring::rand::{self, SystemRandom};
use rmcp::model::JsonObject;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::auth::AuthService;

use super::{
    Binding, EXECUTION_BUDGET, Execution, Failure, Http, Link, REFRESH_TIMEOUT, decode,
    response_budget, valid_segment, valid_toolkit_slug, valid_version,
};
use crate::connectors::{
    Configuration, Connectors, Directory, Error,
    oauth::hash_state,
    secrets,
    store::{Remote, clear_flows, clear_tools},
};

#[derive(sqlx::FromRow)]
struct ProjectRow {
    encrypted_api_key: Vec<u8>,
    key_version: i16,
    configuration_revision: i64,
}

struct Project {
    revision: i64,
    api_key: String,
}

impl Project {
    // Order binding and catalog commits with Organization key changes.
    async fn fence(&self, tx: &mut Transaction<'_, Postgres>, org: Uuid) -> Result<(), Error> {
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT configuration_revision FROM organization_composio_configs
             WHERE organization_id = $1 FOR SHARE",
        )
        .bind(org)
        .fetch_optional(&mut **tx)
        .await?;
        if current != Some(self.revision) {
            return Err(Error::Revision);
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
struct Pending {
    binding: Binding,
    toolkit_slug: String,
    return_workspace_id: Option<Uuid>,
}

pub(crate) struct Start {
    project: Project,
    configuration_revision: i64,
    state_hash: [u8; 32],
    pending: Pending,
    pub(crate) authorization_url: String,
}

pub(crate) struct Flow {
    pub(crate) organization_id: Uuid,
    pub(crate) connector_id: Uuid,
    pub(crate) revision: i64,
    pending: Pending,
}

impl Flow {
    pub(crate) fn workspace(&self) -> Option<Uuid> {
        self.pending.return_workspace_id
    }
}

pub(crate) struct VerifiedBinding {
    project: Project,
    binding: Binding,
}

#[derive(sqlx::FromRow)]
struct Consumed {
    organization_id: Uuid,
    connector_id: Uuid,
    configuration_revision: i64,
    encrypted_pending: Vec<u8>,
    key_version: i16,
    endpoint_url: String,
}

pub(in crate::connectors) fn stored(
    key: Option<&secrets::Key>,
    binding: &secrets::Binding<'_>,
    encrypted: Option<&[u8]>,
) -> Result<Option<Binding>, Error> {
    encrypted
        .map(|encrypted| key.ok_or(Error::Encryption)?.open(binding, None, encrypted))
        .transpose()
}

fn toolkit(config: &Configuration) -> Result<&str, Error> {
    config
        .composio_toolkit_slug
        .as_deref()
        .ok_or(Error::Invalid("connector does not use Composio"))
}

impl Connectors {
    fn composio_http<'a>(&'a self, key: &'a str) -> Http<'a> {
        Http {
            client: self.composio.loopback_http.as_ref().unwrap_or(&self.http),
            endpoints: &self.composio,
            key,
        }
    }

    pub(crate) async fn composio_status(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
    ) -> Result<ComposioConfigStatus, Error> {
        let row: Option<(i64, OffsetDateTime)> = sqlx::query_as(
            "SELECT configuration_revision, updated_at FROM organization_composio_configs WHERE organization_id = $1",
        ).bind(org).fetch_optional(&mut **tx).await?;
        Ok(ComposioConfigStatus {
            configured: row.is_some(),
            configuration_revision: row.map(|(revision, _)| revision),
            updated_at: row.map(|(_, updated_at)| updated_at),
        })
    }

    pub(crate) async fn validate_composio_key(&self, key: &str) -> Result<(), Error> {
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Error::Invalid("invalid Composio API key"));
        }
        self.key.as_ref().ok_or(Error::Encryption)?;
        let _permit = self.try_io_permit()?;
        match self
            .composio_http(key)
            .request(
                Method::GET,
                &["connected_accounts"],
                &[("limit", "1")],
                None,
                None,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(Failure::Http(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)) => {
                Err(Error::Invalid("Composio rejected the API key"))
            }
            Err(failure) => Err(failure.into()),
        }
    }

    /// The caller holds the Organization authority lock, including when the key row is absent.
    pub(crate) async fn put_composio_key(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
        key: &str,
        expected: Option<i64>,
    ) -> Result<ComposioConfigStatus, Error> {
        let status = self.composio_status(tx, org).await?;
        if expected != status.configuration_revision {
            return Err(Error::Revision);
        }
        let encrypted = self
            .key
            .as_ref()
            .ok_or(Error::Encryption)?
            .seal_composio_key(org, key)?;
        sqlx::query("INSERT INTO organization_composio_configs (organization_id, encrypted_api_key, key_version)
            VALUES ($1,$2,$3) ON CONFLICT (organization_id) DO UPDATE SET encrypted_api_key = EXCLUDED.encrypted_api_key,
            key_version = EXCLUDED.key_version, configuration_revision = nextval('organization_composio_config_revisions'),
            updated_at = statement_timestamp()")
            .bind(org).bind(encrypted).bind(secrets::KEY_VERSION).execute(&mut **tx).await?;
        clear_org_flows(tx, org).await?;
        self.composio_status(tx, org).await
    }

    /// The caller holds the Organization authority lock.
    pub(crate) async fn delete_composio_key(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        org: Uuid,
        revision: i64,
    ) -> Result<(), Error> {
        let deleted = sqlx::query("DELETE FROM organization_composio_configs WHERE (organization_id,configuration_revision) = ($1,$2)")
            .bind(org).bind(revision).execute(&mut **tx).await?;
        if deleted.rows_affected() != 1 {
            return Err(Error::Revision);
        }
        // Key deletion retires disabled bindings as well as active ones.
        sqlx::query(
            "UPDATE connectors SET encrypted_secret = NULL,
            status = CASE WHEN enabled THEN 'needs_auth' ELSE 'disabled' END,
            configuration_revision = configuration_revision + 1, token_version = token_version + 1, last_error = NULL,
            server_instructions = NULL, catalog_refreshed_at = NULL, tool_count = 0, updated_at = clock_timestamp()
            WHERE organization_id = $1 AND driver_kind = 'composio'",
        )
        .bind(org)
        .execute(&mut **tx)
        .await?;
        clear_org_flows(tx, org).await?;
        sqlx::query(
            "DELETE FROM connector_tools t USING connectors c
            WHERE (c.organization_id,c.id) = (t.organization_id,t.connector_id)
              AND c.organization_id = $1 AND c.driver_kind = 'composio'",
        )
        .bind(org)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn load_project(
        &self,
        auth: &AuthService,
        org: Uuid,
        connector: Option<&Configuration>,
    ) -> Result<Project, Error> {
        let mut tx = auth.begin_read().await?;
        // Read the key and connector fence from one snapshot. A stale connector is
        // a revision conflict, not an authentication failure.
        if let Some(config) = connector {
            let current: Option<i64> = sqlx::query_scalar(
                "SELECT configuration_revision FROM connectors WHERE (organization_id,id) = ($1,$2)",
            ).bind(org).bind(config.id).fetch_optional(&mut *tx).await?;
            if current != Some(config.revision) {
                return Err(Error::Revision);
            }
        }
        let row: ProjectRow = sqlx::query_as(
            "SELECT encrypted_api_key, key_version, configuration_revision
             FROM organization_composio_configs WHERE organization_id = $1",
        )
        .bind(org)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NeedsAuth)?;
        tx.commit().await?;
        let api_key = self
            .key
            .as_ref()
            .ok_or(Error::Encryption)?
            .open_composio_key(org, row.key_version, &row.encrypted_api_key)?;
        Ok(Project {
            revision: row.configuration_revision,
            api_key,
        })
    }

    pub(crate) async fn composio_toolkits(
        &self,
        auth: &AuthService,
        org: Uuid,
        query: ComposioToolkitQuery,
    ) -> Result<ComposioToolkitPage, Error> {
        let project = self.load_project(auth, org, None).await?;
        let _permit = self.try_io_permit()?;
        self.composio_http(&project.api_key)
            .toolkit_page(query)
            .await
    }

    pub(crate) async fn composio_toolkit(
        &self,
        auth: &AuthService,
        org: Uuid,
        slug: &str,
    ) -> Result<ComposioToolkit, Error> {
        if !valid_toolkit_slug(slug) {
            return Err(Error::Invalid("invalid Composio toolkit slug"));
        }
        let project = self.load_project(auth, org, None).await?;
        let _permit = self.try_io_permit()?;
        self.composio_http(&project.api_key)
            .toolkit(slug, &mut response_budget())
            .await?
            .summary()
            .map_err(Error::from)
    }

    pub(crate) async fn start_composio(
        &self,
        auth: &AuthService,
        config: &Configuration,
        origin: &str,
        workspace: Option<Uuid>,
    ) -> Result<Start, Error> {
        let slug = toolkit(config)?;
        self.require_composio_disconnected(config)?;
        if !config.enabled {
            return Err(Error::Invalid("enable the connector before starting OAuth"));
        }
        let project = self
            .load_project(auth, config.organization_id, Some(config))
            .await?;
        let state = URL_SAFE_NO_PAD.encode(
            rand::generate::<[u8; 32]>(&SystemRandom::new())
                .map_err(|_| Error::Encryption)?
                .expose(),
        );
        let state_hash = hash_state(&state)?;
        let callback = format!(
            "{}/api/browser/connectors/composio/callback?state={state}",
            origin.trim_end_matches('/')
        );
        let user_id = format!("owlspace_conn_{}", config.id);
        let _permit = self.try_io_permit()?;
        let http = self.composio_http(&project.api_key);
        let (auth_config_id, link, redirect) = tokio::time::timeout(REFRESH_TIMEOUT, async {
            let auth_config_id = http.managed_auth_config(slug).await?;
            let link: Link = decode(http.request(Method::POST, &["connected_accounts", "link"], &[],
                Some(json!({"auth_config_id": auth_config_id, "user_id": user_id, "callback_url": callback})),
                Some(&mut response_budget())).await?)?;
            let redirect = http.endpoints.validate_link(&link.redirect_url)?;
            if !valid_segment(&link.connected_account_id) { return Err(Error::from(Failure::Invalid)); }
            Ok::<_, Error>((auth_config_id, link, redirect))
        }).await.map_err(|_| Failure::Transport)??;
        let pending = Pending {
            binding: Binding {
                user_id,
                auth_config_id,
                connected_account_id: link.connected_account_id,
                org_key_revision: project.revision,
                connected: false,
            },
            toolkit_slug: slug.to_owned(),
            return_workspace_id: workspace,
        };
        Ok(Start {
            project,
            configuration_revision: config.revision,
            state_hash,
            pending,
            authorization_url: redirect.into(),
        })
    }

    pub(crate) async fn save_composio_flow(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        config: &Configuration,
        session: Uuid,
        start: &Start,
    ) -> Result<OffsetDateTime, Error> {
        if config.revision != start.configuration_revision {
            return Err(Error::Revision);
        }
        self.require_composio_disconnected(config)?;
        start.project.fence(tx, config.organization_id).await?;
        self.write_composio_binding(tx, config, Some(&start.pending.binding), None)
            .await?;
        let encrypted = self.key.as_ref().ok_or(Error::Encryption)?.seal(
            &config.binding(),
            Some(&start.state_hash),
            &start.pending,
        )?;
        Ok(sqlx::query_scalar("INSERT INTO connector_auth_flows (state_hash,organization_id,connector_id,
            bff_session_id,configuration_revision,expires_at,encrypted_pending,key_version)
            VALUES ($1,$2,$3,$4,$5,statement_timestamp() + interval '10 minutes',$6,$7) RETURNING expires_at")
            .bind(start.state_hash.as_slice()).bind(config.organization_id).bind(config.id).bind(session)
            .bind(config.revision + 1).bind(encrypted).bind(config.key_version).fetch_one(&mut **tx).await?)
    }

    pub(crate) async fn take_composio_flow(
        &self,
        auth: &AuthService,
        session: Uuid,
        state: &str,
    ) -> Result<Flow, Error> {
        let hash = hash_state(state)?;
        let mut tx = auth.begin().await?;
        let row: Consumed = sqlx::query_as("DELETE FROM connector_auth_flows f USING connectors c
             WHERE f.state_hash = $1 AND f.bff_session_id = $2 AND f.expires_at > clock_timestamp()
               AND (c.organization_id,c.id) = (f.organization_id,f.connector_id) AND c.driver_kind = 'composio'
             RETURNING f.organization_id,f.connector_id,f.configuration_revision,f.encrypted_pending,f.key_version,c.endpoint_url")
            .bind(hash.as_slice()).bind(session).fetch_optional(&mut *tx).await?.ok_or(Error::NotFound)?;
        tx.commit().await?;
        let aad = secrets::Binding {
            organization_id: row.organization_id,
            connector_id: row.connector_id,
            key_version: row.key_version,
            auth_kind: ConnectorAuthKind::ComposioOAuth,
            endpoint_url: &row.endpoint_url,
        };
        let pending = self.key.as_ref().ok_or(Error::Encryption)?.open(
            &aad,
            Some(&hash),
            &row.encrypted_pending,
        )?;
        Ok(Flow {
            organization_id: row.organization_id,
            connector_id: row.connector_id,
            revision: row.configuration_revision,
            pending,
        })
    }

    pub(crate) async fn verify_composio_pending(
        &self,
        auth: &AuthService,
        config: &Configuration,
        flow: Option<Flow>,
    ) -> Result<VerifiedBinding, Error> {
        let slug = toolkit(config)?;
        if !config.enabled {
            return Err(Error::Invalid("enable the connector before checking OAuth"));
        }
        let mut binding = if let Some(flow) = flow {
            if (flow.organization_id, flow.connector_id, flow.revision)
                != (config.organization_id, config.id, config.revision)
                || flow.pending.toolkit_slug != slug
            {
                return Err(Error::Revision);
            }
            flow.pending.binding
        } else {
            self.composio_binding(config)?
                .filter(|binding| !binding.connected)
                .ok_or(Error::NeedsAuth)?
        };
        let project = self
            .load_project(auth, config.organization_id, Some(config))
            .await?;
        if binding.org_key_revision != project.revision {
            return Err(Error::NeedsAuth);
        }
        let _permit = self.try_io_permit()?;
        if !self
            .composio_http(&project.api_key)
            .verify(slug, &binding)
            .await?
        {
            return Err(Error::NeedsAuth);
        }
        binding.connected = true;
        Ok(VerifiedBinding { project, binding })
    }

    pub(crate) async fn finish_composio_flow(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        config: &Configuration,
        verified: VerifiedBinding,
    ) -> Result<(), Error> {
        verified.project.fence(tx, config.organization_id).await?;
        self.write_composio_binding(tx, config, Some(&verified.binding), None)
            .await
    }

    pub(crate) async fn revoke_composio(&self, auth: &AuthService, config: &Configuration) {
        let (Ok(slug), Ok(Some(binding))) = (toolkit(config), self.composio_binding(config)) else {
            return;
        };
        let Ok(project) = self.load_project(auth, config.organization_id, None).await else {
            return;
        };
        let Ok(_permit) = self.try_io_permit() else {
            return;
        };
        let http = self.composio_http(&project.api_key);
        if binding.org_key_revision == project.revision
            || http.verify(slug, &binding).await.is_ok_and(|active| active)
        {
            let _ = http
                .request(
                    Method::POST,
                    &[
                        "connected_accounts",
                        &binding.connected_account_id,
                        "revoke",
                    ],
                    &[],
                    Some(json!({})),
                    None,
                )
                .await;
        }
    }

    fn composio_binding(&self, config: &Configuration) -> Result<Option<Binding>, Error> {
        stored(
            self.key.as_ref(),
            &config.binding(),
            config.encrypted_secret.as_deref(),
        )
    }

    async fn write_composio_binding(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        config: &Configuration,
        binding: Option<&Binding>,
        credential_generation: Option<i64>,
    ) -> Result<(), Error> {
        let encrypted = binding
            .map(|value| {
                self.key
                    .as_ref()
                    .ok_or(Error::Encryption)?
                    .seal(&config.binding(), None, value)
            })
            .transpose()?;
        let changed = sqlx::query("UPDATE connectors SET encrypted_secret = $4,
             status = CASE WHEN NOT enabled THEN 'disabled' WHEN $5 THEN 'ready' ELSE 'needs_auth' END,
             last_error = NULL, configuration_revision = configuration_revision + 1,
             token_version = token_version + 1, updated_at = clock_timestamp(),
             server_instructions = NULL, catalog_refreshed_at = NULL
             WHERE (organization_id,id) = ($1,$2) AND driver_kind = 'composio'
              AND CASE WHEN $6::bigint IS NULL THEN configuration_revision = $3 ELSE token_version = $6 END")
            .bind(config.organization_id).bind(config.id).bind(config.revision).bind(encrypted)
            .bind(binding.is_some_and(|binding| binding.connected)).bind(credential_generation).execute(&mut **tx).await?;
        if changed.rows_affected() != 1 {
            return Err(Error::Revision);
        }
        clear_flows(tx, config.organization_id, config.id).await?;
        clear_tools(tx, config.organization_id, config.id).await?;
        Ok(())
    }

    pub(crate) async fn clear_composio_binding(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        config: &Configuration,
    ) -> Result<(), Error> {
        self.write_composio_binding(tx, config, None, None).await
    }

    pub(in crate::connectors) fn composio_connected(
        &self,
        config: &Configuration,
    ) -> Result<bool, Error> {
        Ok(self
            .composio_binding(config)?
            .is_some_and(|binding| binding.connected))
    }

    fn require_composio_disconnected(&self, config: &Configuration) -> Result<(), Error> {
        if self.composio_connected(config)? {
            return Err(Error::Invalid(
                "disconnect the Composio connector before reconnecting",
            ));
        }
        Ok(())
    }

    async fn prepare_composio(
        &self,
        auth: &AuthService,
        config: &Configuration,
    ) -> Result<(VerifiedBinding, i64), Error> {
        let slug = toolkit(config)?;
        let mut binding = self
            .composio_binding(config)?
            .filter(|binding| binding.connected)
            .ok_or(Error::NeedsAuth)?;
        let project = self
            .load_project(auth, config.organization_id, Some(config))
            .await?;
        let mut generation = config.token_version;
        if binding.org_key_revision != project.revision {
            let active = self
                .composio_http(&project.api_key)
                .verify(slug, &binding)
                .await?;
            if !active {
                self.invalidate_composio(auth, config, &project, generation)
                    .await?;
                return Err(Error::NeedsAuth);
            }
            binding.org_key_revision = project.revision;
            let encrypted = self.key.as_ref().ok_or(Error::Encryption)?.seal(
                &config.binding(),
                None,
                &binding,
            )?;
            let mut tx = auth.begin().await?;
            project.fence(&mut tx, config.organization_id).await?;
            // A title edit preserves the credential. Replacing it or re-verifying under a new key does not.
            generation = sqlx::query_scalar("UPDATE connectors SET encrypted_secret = $4, token_version = token_version + 1
                WHERE (organization_id,id,token_version) = ($1,$2,$3) AND enabled AND status <> 'needs_auth'
                RETURNING token_version")
                .bind(config.organization_id).bind(config.id).bind(generation).bind(encrypted)
                .fetch_optional(&mut *tx).await?.ok_or(Error::Revision)?;
            tx.commit().await?;
        }
        Ok((VerifiedBinding { project, binding }, generation))
    }

    async fn invalidate_composio(
        &self,
        auth: &AuthService,
        config: &Configuration,
        project: &Project,
        generation: i64,
    ) -> Result<(), Error> {
        let mut tx = auth.begin().await?;
        project.fence(&mut tx, config.organization_id).await?;
        self.write_composio_binding(&mut tx, config, None, Some(generation))
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub(in crate::connectors) async fn refresh_composio(
        &self,
        auth: &AuthService,
        directory: Directory,
        config: Configuration,
    ) -> Result<ConnectorSummary, Error> {
        let permit = self.try_io_permit()?;
        let (target, generation) = self.prepare_composio(auth, &config).await?;
        let result = {
            tokio::time::timeout(
                REFRESH_TIMEOUT,
                self.composio_http(&target.project.api_key)
                    .catalog(toolkit(&config)?),
            )
            .await
            .unwrap_or(Err(Failure::Transport))
        };
        drop(permit);
        if result.as_ref().is_err_and(|failure| failure.unauthorized()) {
            self.invalidate_composio(auth, &config, &target.project, generation)
                .await?;
            return Err(Error::NeedsAuth);
        }
        let mut tx = auth.begin().await?;
        target
            .project
            .fence(&mut tx, config.organization_id)
            .await?;
        let remote = Remote::from(config);
        remote
            .publish(&mut tx, result.map_err(Failure::message))
            .await?;
        let summary = directory.summary(&mut tx, remote.id, self).await?;
        tx.commit().await?;
        Ok(summary)
    }

    pub(in crate::connectors) async fn call_composio(
        &self,
        auth: &AuthService,
        config: &Configuration,
        tool: &str,
        version: &str,
        arguments: JsonObject,
    ) -> Result<Execution, Error> {
        if !valid_segment(tool) || !valid_version(version) {
            return Err(Error::Invalid("invalid synced Composio tool or version"));
        }
        let deadline = tokio::time::Instant::now() + EXECUTION_BUDGET;
        let permit = self.try_io_permit()?;
        let (target, generation) =
            match tokio::time::timeout_at(deadline, self.prepare_composio(auth, config)).await {
                Ok(Ok(target)) => target,
                Err(_) | Ok(Err(Error::Provider(_))) => return Ok(Execution::NotDispatched),
                Ok(Err(error)) => return Err(error),
            };
        let result = self
            .composio_http(&target.project.api_key)
            .execute(tool, version, &target.binding, arguments, deadline)
            .await;
        drop(permit);
        if matches!(result, Execution::NeedsAuth)
            && let Err(error) = self
                .invalidate_composio(auth, config, &target.project, generation)
                .await
            && !matches!(error, Error::Revision)
        {
            tracing::warn!(organization_id = %config.organization_id, connector_id = %config.id, "Could not persist Composio authorization failure");
        }
        Ok(result)
    }
}

async fn clear_org_flows(tx: &mut Transaction<'_, Postgres>, org: Uuid) -> Result<(), Error> {
    sqlx::query(
        "DELETE FROM connector_auth_flows f USING connectors c
        WHERE (c.organization_id,c.id) = (f.organization_id,f.connector_id)
          AND c.organization_id = $1 AND c.driver_kind = 'composio'",
    )
    .bind(org)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
