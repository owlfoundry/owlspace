use futures_util::TryStreamExt;
use owlspace_types::connectors::{
    ConnectorAuthKind, ConnectorDriverKind, ConnectorScope, ConnectorStatus, ConnectorSummary,
    DeliveryConnector,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Postgres, QueryBuilder, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Connectors, Error, composio, oauth, remote_mcp::Catalog, scope_from_db, secrets};

const DELIVERY_CONNECTOR_BYTES: usize = 32 * 1024;

const VISIBLE: &str = "c.organization_id = $1 AND (
    c.scope = 'organization' OR (c.scope = 'workspace' AND c.workspace_id = $2)
    OR (c.scope = 'personal' AND c.owner_account_id = $3))";
pub(super) const CONFIG: &str = "c.id, c.organization_id, c.workspace_id, c.owner_account_id, c.scope, c.slug,
    c.title, c.description, c.enabled, c.endpoint_url, c.auth_kind, c.driver_kind, c.composio_toolkit_slug, c.encrypted_secret, c.header_names,
    c.key_version, c.configuration_revision, c.catalog_revision, c.preset_key, c.status, c.token_version,
    c.refresh_deadline, COALESCE(c.refresh_deadline <= clock_timestamp(), false) AS claim_expired";
const SUMMARY: &str = "c.id, c.organization_id, c.workspace_id, c.scope, c.slug, c.title, c.description,
    c.enabled, c.driver_kind, c.endpoint_url, c.auth_kind, c.header_names, c.status, c.last_error,
    c.configuration_revision, c.catalog_revision, c.catalog_refreshed_at, c.created_at, c.updated_at,
    c.preset_key, c.composio_toolkit_slug, c.encrypted_secret, c.key_version,
    (SELECT count(*) FROM connector_tools t WHERE t.organization_id = c.organization_id AND t.connector_id = c.id) AS tool_count";
const SCOPE_ORDER: &str =
    "CASE c.scope WHEN 'organization' THEN 0 WHEN 'workspace' THEN 1 ELSE 2 END";

#[derive(Clone, Copy)]
pub(crate) struct Directory {
    pub organization_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub personal: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    id: Uuid,
    organization_id: Uuid,
    workspace_id: Option<Uuid>,
    scope: String,
    slug: String,
    title: String,
    description: String,
    enabled: bool,
    driver_kind: String,
    composio_toolkit_slug: Option<String>,
    endpoint_url: String,
    auth_kind: String,
    header_names: Vec<String>,
    status: String,
    last_error: Option<String>,
    configuration_revision: i64,
    catalog_revision: i64,
    catalog_refreshed_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
    tool_count: i64,
    preset_key: Option<String>,
    encrypted_secret: Option<Vec<u8>>,
    key_version: i16,
}

fn auth_kind(kind: &str) -> ConnectorAuthKind {
    match kind {
        "none" => ConnectorAuthKind::None,
        "bearer" => ConnectorAuthKind::Bearer,
        "custom_headers" => ConnectorAuthKind::CustomHeaders,
        "oauth2" => ConnectorAuthKind::OAuth2,
        "composio_oauth" => ConnectorAuthKind::ComposioOAuth,
        _ => unreachable!("connector auth kind constraint"),
    }
}

fn driver_kind(kind: &str) -> ConnectorDriverKind {
    match kind {
        "remote_mcp" => ConnectorDriverKind::RemoteMcp,
        "composio" => ConnectorDriverKind::Composio,
        _ => unreachable!("connector driver kind constraint"),
    }
}

impl SummaryRow {
    fn summary(self, connectors: &Connectors) -> ConnectorSummary {
        let row = self;
        let auth_kind = auth_kind(&row.auth_kind);
        let oauth = if auth_kind == ConnectorAuthKind::OAuth2 {
            oauth::stored(
                connectors.key.as_ref(),
                &secrets::Binding {
                    organization_id: row.organization_id,
                    connector_id: row.id,
                    key_version: row.key_version,
                    auth_kind,
                    endpoint_url: &row.endpoint_url,
                },
                row.encrypted_secret.as_deref(),
            )
            .inspect_err(|_| tracing::warn!(organization_id = %row.organization_id, connector_id = %row.id, key_version = row.key_version, "Unable to decrypt connector OAuth credentials"))
            .ok()
            .flatten()
        } else {
            None
        };
        let oauth_has_static_client = oauth.as_ref().is_some_and(oauth::Stored::has_static_client);
        let (oauth_connected, oauth_scope, oauth_expires_at) = match oauth {
            Some(oauth::Stored::Connected(bundle)) => (true, bundle.scope, bundle.expires_at),
            _ if auth_kind == ConnectorAuthKind::ComposioOAuth => (
                composio::stored(
                    connectors.key.as_ref(),
                    &secrets::Binding {
                        organization_id: row.organization_id,
                        connector_id: row.id,
                        key_version: row.key_version,
                        auth_kind,
                        endpoint_url: &row.endpoint_url,
                    },
                    row.encrypted_secret.as_deref(),
                )
                .ok()
                .flatten()
                .is_some_and(|binding| binding.connected),
                None,
                None,
            ),
            _ => (false, None, None),
        };
        ConnectorSummary {
            id: row.id,
            organization_id: row.organization_id,
            workspace_id: row.workspace_id,
            scope: scope_from_db(&row.scope),
            slug: row.slug,
            title: row.title,
            description: row.description,
            enabled: row.enabled,
            driver_kind: driver_kind(&row.driver_kind),
            composio_toolkit_slug: row.composio_toolkit_slug,
            endpoint_url: row.endpoint_url,
            auth_kind,
            preset_key: row.preset_key,
            has_secret: row.encrypted_secret.is_some(),
            oauth_connected,
            oauth_scope,
            oauth_expires_at,
            oauth_has_static_client,
            header_names: row.header_names,
            status: match row.status.as_str() {
                "ready" => ConnectorStatus::Ready,
                "error" => ConnectorStatus::Error,
                "disabled" => ConnectorStatus::Disabled,
                "needs_auth" => ConnectorStatus::NeedsAuth,
                _ => unreachable!("connector status constraint"),
            },
            last_error: row.last_error,
            configuration_revision: row.configuration_revision,
            catalog_revision: row.catalog_revision,
            catalog_refreshed_at: row.catalog_refreshed_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
            tool_count: row.tool_count,
        }
    }
}

pub(crate) struct Configuration {
    pub(super) id: Uuid,
    pub(super) organization_id: Uuid,
    pub(super) workspace_id: Option<Uuid>,
    pub(super) owner_account_id: Option<Uuid>,
    pub(super) scope: ConnectorScope,
    pub(super) slug: String,
    pub(super) title: String,
    pub(super) description: String,
    pub(super) enabled: bool,
    pub(super) endpoint_url: String,
    pub(super) auth_kind: ConnectorAuthKind,
    pub(crate) driver_kind: ConnectorDriverKind,
    pub(super) composio_toolkit_slug: Option<String>,
    pub(super) encrypted_secret: Option<Vec<u8>>,
    pub(super) header_names: Vec<String>,
    pub(super) key_version: i16,
    pub(super) revision: i64,
    pub(super) catalog_revision: i64,
    pub(super) preset_key: Option<String>,
    pub(super) status: String,
    pub(super) token_version: i64,
    pub(super) refresh_deadline: Option<OffsetDateTime>,
    pub(super) claim_expired: bool,
}

impl<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> for Configuration {
    fn from_row(row: &'r sqlx::postgres::PgRow) -> sqlx::Result<Self> {
        use sqlx::Row;
        Ok(Self {
            id: row.try_get("id")?,
            organization_id: row.try_get("organization_id")?,
            workspace_id: row.try_get("workspace_id")?,
            owner_account_id: row.try_get("owner_account_id")?,
            scope: scope_from_db(row.try_get("scope")?),
            slug: row.try_get("slug")?,
            title: row.try_get("title")?,
            description: row.try_get("description")?,
            enabled: row.try_get("enabled")?,
            endpoint_url: row.try_get("endpoint_url")?,
            auth_kind: auth_kind(row.try_get("auth_kind")?),
            driver_kind: driver_kind(row.try_get("driver_kind")?),
            composio_toolkit_slug: row.try_get("composio_toolkit_slug")?,
            encrypted_secret: row.try_get("encrypted_secret")?,
            header_names: row.try_get("header_names")?,
            key_version: row.try_get("key_version")?,
            revision: row.try_get("configuration_revision")?,
            catalog_revision: row.try_get("catalog_revision")?,
            preset_key: row.try_get("preset_key")?,
            status: row.try_get("status")?,
            token_version: row.try_get("token_version")?,
            refresh_deadline: row.try_get("refresh_deadline")?,
            claim_expired: row.try_get("claim_expired")?,
        })
    }
}

impl Configuration {
    pub(crate) fn needs_auth(&self) -> bool {
        matches!(
            self.auth_kind,
            ConnectorAuthKind::OAuth2 | ConnectorAuthKind::ComposioOAuth
        ) && self.status == "needs_auth"
    }

    pub(super) fn binding(&self) -> secrets::Binding<'_> {
        secrets::Binding {
            organization_id: self.organization_id,
            connector_id: self.id,
            key_version: self.key_version,
            auth_kind: self.auth_kind,
            endpoint_url: &self.endpoint_url,
        }
    }

    pub(super) async fn insert(&self, tx: &mut Transaction<'_, Postgres>) -> Result<(), Error> {
        sqlx::query("INSERT INTO connectors (id, organization_id, workspace_id, owner_account_id,
            scope, slug, title, description, enabled, endpoint_url, auth_kind, encrypted_secret, header_names, key_version, preset_key, driver_kind, composio_toolkit_slug, status)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,
             CASE WHEN NOT $9 THEN 'disabled' WHEN $11 IN ('oauth2', 'composio_oauth') THEN 'needs_auth' ELSE 'ready' END)")
            .bind(self.id).bind(self.organization_id).bind(self.workspace_id).bind(self.owner_account_id)
            .bind(self.scope.as_str()).bind(&self.slug).bind(&self.title).bind(&self.description)
            .bind(self.enabled).bind(&self.endpoint_url).bind(self.auth_kind.as_str()).bind(&self.encrypted_secret)
            .bind(&self.header_names).bind(self.key_version).bind(&self.preset_key)
            .bind(self.driver_kind.as_str()).bind(&self.composio_toolkit_slug).execute(&mut **tx).await.map_err(mutation_error)?;
        Ok(())
    }

    pub(super) async fn update(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        replace_secret: bool,
        clear_catalog: bool,
        oauth_connected: bool,
    ) -> Result<(), Error> {
        let updated = sqlx::query("UPDATE connectors SET slug = $4, title = $5, description = $6, enabled = $7,
            endpoint_url = $8, auth_kind = $9, preset_key = $10,
            encrypted_secret = CASE WHEN $11 THEN $12 ELSE encrypted_secret END,
            header_names = CASE WHEN $11 THEN $13 ELSE header_names END,
            key_version = CASE WHEN $11 THEN $14 ELSE key_version END,
            token_version = CASE WHEN $11 THEN 0 ELSE token_version END,
            refresh_deadline = CASE WHEN $11 THEN NULL ELSE refresh_deadline END,
            status = CASE WHEN NOT $7 THEN 'disabled' WHEN status = 'disabled' OR $15
                THEN CASE WHEN $9 IN ('oauth2', 'composio_oauth') AND NOT $16 THEN 'needs_auth' ELSE 'ready' END ELSE status END,
            last_error = CASE WHEN NOT $7 OR $15 THEN NULL ELSE last_error END,
            server_instructions = CASE WHEN $15 THEN NULL ELSE server_instructions END,
            catalog_refreshed_at = CASE WHEN $15 THEN NULL ELSE catalog_refreshed_at END,
            configuration_revision = configuration_revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id,id,configuration_revision) = ($1,$2,$3)")
            .bind(self.organization_id).bind(self.id).bind(self.revision)
            .bind(&self.slug).bind(&self.title).bind(&self.description).bind(self.enabled).bind(&self.endpoint_url)
            .bind(self.auth_kind.as_str()).bind(&self.preset_key).bind(replace_secret).bind(&self.encrypted_secret)
            .bind(&self.header_names).bind(self.key_version).bind(clear_catalog).bind(oauth_connected)
            .execute(&mut **tx).await.map_err(mutation_error)?;
        if updated.rows_affected() == 0 {
            return Err(Error::Revision);
        }
        if clear_catalog {
            clear_tools(tx, self.organization_id, self.id).await?;
        }
        if self.auth_kind == ConnectorAuthKind::OAuth2 || replace_secret {
            clear_flows(tx, self.organization_id, self.id).await?;
        }
        Ok(())
    }
}

fn mutation_error(error: sqlx::Error) -> Error {
    if error
        .as_database_error()
        .is_some_and(sqlx::error::DatabaseError::is_unique_violation)
    {
        Error::SlugExists
    } else {
        Error::Database(error)
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct ToolRow {
    pub scope: String,
    pub connector: String,
    pub tool: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Option<Value>,
    pub server_instructions: Option<String>,
    pub schema_bytes: i32,
}

#[derive(sqlx::FromRow)]
struct DeliveryRow {
    scope: String,
    slug: String,
    title: String,
    description: String,
    tool_count: i64,
}

impl Directory {
    pub(super) fn namespace(
        self,
        scope: ConnectorScope,
    ) -> Result<(Option<Uuid>, Option<Uuid>), Error> {
        Ok(match scope {
            ConnectorScope::Organization => (None, None),
            ConnectorScope::Workspace => (Some(self.workspace_id.ok_or(Error::NotFound)?), None),
            ConnectorScope::Personal => (None, Some(self.personal.ok_or(Error::NotFound)?)),
        })
    }

    pub(crate) async fn list(
        self,
        tx: &mut Transaction<'_, Postgres>,
        scope: Option<ConnectorScope>,
        active_only: bool,
        connectors: &Connectors,
    ) -> Result<Vec<ConnectorSummary>, Error> {
        let sql = format!("SELECT {SUMMARY} FROM connectors c WHERE {VISIBLE} AND ($4::text IS NULL OR c.scope = $4)
            AND (NOT $5 OR (c.enabled AND c.status <> 'disabled')) ORDER BY {SCOPE_ORDER}, c.slug COLLATE \"C\"");
        Ok(sqlx::query_as::<_, SummaryRow>(AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(self.workspace_id)
            .bind(self.personal)
            .bind(scope.map(ConnectorScope::as_str))
            .bind(active_only)
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|row| row.summary(connectors))
            .collect())
    }

    pub(crate) async fn summary(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
        connectors: &Connectors,
    ) -> Result<ConnectorSummary, Error> {
        let sql = format!("SELECT {SUMMARY} FROM connectors c WHERE {VISIBLE} AND c.id = $4");
        sqlx::query_as::<_, SummaryRow>(AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(self.workspace_id)
            .bind(self.personal)
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?
            .map(|row| row.summary(connectors))
            .ok_or(Error::NotFound)
    }

    pub(crate) async fn configuration(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
    ) -> Result<Configuration, Error> {
        sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {CONFIG} FROM connectors c WHERE {VISIBLE} AND c.id = $4"
        )))
        .bind(self.organization_id)
        .bind(self.workspace_id)
        .bind(self.personal)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(Error::NotFound)
    }

    pub(crate) async fn remove(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
        revision: i64,
    ) -> Result<(), Error> {
        let removed = sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM connectors c WHERE {VISIBLE} AND (c.id,c.configuration_revision) = ($4,$5)"
        )))
        .bind(self.organization_id)
        .bind(self.workspace_id)
        .bind(self.personal)
        .bind(id)
        .bind(revision)
        .execute(&mut **tx)
        .await?;
        if removed.rows_affected() == 0 {
            return Err(Error::Revision);
        }
        Ok(())
    }

    pub(crate) async fn resolve(
        self,
        tx: &mut Transaction<'_, Postgres>,
        scope: Option<ConnectorScope>,
        slug: &str,
    ) -> Result<Vec<Uuid>, Error> {
        let sql = format!(
            "SELECT c.id FROM connectors c WHERE {VISIBLE} AND c.slug = $4
            AND ($5::text IS NULL OR c.scope = $5) AND c.enabled AND c.status <> 'disabled'"
        );
        Ok(sqlx::query_scalar(AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(self.workspace_id)
            .bind(self.personal)
            .bind(slug)
            .bind(scope.map(ConnectorScope::as_str))
            .fetch_all(&mut **tx)
            .await?)
    }

    pub(crate) async fn tool_version(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
        tool: &str,
    ) -> Result<Option<Option<String>>, Error> {
        Ok(sqlx::query_scalar("SELECT provider_version FROM connector_tools WHERE (organization_id,connector_id,tool_name) = ($1,$2,$3)")
            .bind(self.organization_id).bind(id).bind(tool).fetch_optional(&mut **tx).await?)
    }

    pub(crate) async fn tools(
        self,
        tx: &mut Transaction<'_, Postgres>,
        scope: Option<ConnectorScope>,
        ids: Option<&[Uuid]>,
        tool: Option<&str>,
    ) -> Result<Vec<ToolRow>, Error> {
        let sql = format!("SELECT c.scope, c.slug AS connector, t.tool_name AS tool, t.description, t.input_schema,
            t.annotations_json AS annotations, c.server_instructions, t.schema_bytes FROM connectors c JOIN connector_tools t
            ON (t.organization_id,t.connector_id) = (c.organization_id,c.id) WHERE {VISIBLE} AND c.enabled AND c.status NOT IN ('disabled', 'needs_auth')
            AND ($4::text IS NULL OR c.scope = $4) AND ($5::uuid[] IS NULL OR c.id = ANY($5)) AND ($6::text IS NULL OR t.tool_name = $6)");
        Ok(sqlx::query_as(AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(self.workspace_id)
            .bind(self.personal)
            .bind(scope.map(ConnectorScope::as_str))
            .bind(ids)
            .bind(tool)
            .fetch_all(&mut **tx)
            .await?)
    }

    pub(crate) async fn browser_tools(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
    ) -> Result<Vec<(String, String)>, Error> {
        Ok(sqlx::query_as("SELECT tool_name, description FROM connector_tools WHERE (organization_id,connector_id) = ($1,$2)
            ORDER BY tool_name COLLATE \"C\"").bind(self.organization_id).bind(id).fetch_all(&mut **tx).await?)
    }

    pub(crate) async fn project(
        self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> sqlx::Result<Vec<DeliveryConnector>> {
        let sql = format!("SELECT c.scope, c.slug, c.title, c.description, (SELECT count(*) FROM connector_tools t
            WHERE (t.organization_id,t.connector_id) = (c.organization_id,c.id)) AS tool_count FROM connectors c
            WHERE {VISIBLE} AND c.enabled AND c.status = 'ready' ORDER BY {SCOPE_ORDER}, c.slug COLLATE \"C\"");
        let mut rows = sqlx::query_as::<_, DeliveryRow>(AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(self.workspace_id)
            .bind(self.personal)
            .fetch(&mut **tx);
        let mut connectors = Vec::new();
        let mut remaining = DELIVERY_CONNECTOR_BYTES - 2; // Array delimiters.
        while let Some(row) = rows.try_next().await? {
            let connector = DeliveryConnector {
                scope: scope_from_db(&row.scope),
                slug: row.slug,
                title: row.title,
                description: row.description,
                tool_count: row.tool_count,
            };
            let bytes = serde_json::to_vec(&connector)
                .expect("DeliveryConnector fields serialize")
                .len()
                + usize::from(!connectors.is_empty());
            let Some(left) = remaining.checked_sub(bytes) else {
                break;
            };
            remaining = left;
            connectors.push(connector);
        }
        Ok(connectors)
    }
}

pub(super) struct Remote {
    pub(super) id: Uuid,
    pub(super) scope: ConnectorScope,
    pub(super) slug: String,
    pub(super) organization_id: Uuid,
    pub(super) configuration_revision: i64,
    catalog_revision: i64,
}

impl From<Configuration> for Remote {
    fn from(row: Configuration) -> Self {
        Self {
            id: row.id,
            scope: row.scope,
            slug: row.slug,
            organization_id: row.organization_id,
            configuration_revision: row.revision,
            catalog_revision: row.catalog_revision,
        }
    }
}

pub(super) async fn clear_flows(
    tx: &mut Transaction<'_, Postgres>,
    organization: Uuid,
    id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM connector_auth_flows WHERE (organization_id,connector_id) = ($1,$2)")
        .bind(organization)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub(super) async fn clear_tools(
    tx: &mut Transaction<'_, Postgres>,
    organization: Uuid,
    id: Uuid,
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM connector_tools WHERE (organization_id,connector_id) = ($1,$2)")
        .bind(organization)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl Remote {
    pub(super) async fn publish(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        catalog: Result<Catalog, &'static str>,
    ) -> Result<(), Error> {
        let (instructions, error) = match &catalog {
            Ok(snapshot) => (snapshot.instructions.as_deref(), None),
            Err(error) => (None, Some(*error)),
        };
        let touched = sqlx::query("UPDATE connectors SET status = CASE WHEN $5::text IS NULL THEN 'ready' ELSE 'error' END,
            last_error = $5, server_instructions = CASE WHEN $5 IS NULL THEN $6 ELSE server_instructions END,
            catalog_revision = catalog_revision + CASE WHEN $5 IS NULL THEN 1 ELSE 0 END,
            catalog_refreshed_at = CASE WHEN $5 IS NULL THEN clock_timestamp() ELSE catalog_refreshed_at END, updated_at = clock_timestamp()
            WHERE (organization_id,id,configuration_revision,catalog_revision) = ($1,$2,$3,$4) AND enabled AND status <> 'needs_auth'")
            .bind(self.organization_id).bind(self.id).bind(self.configuration_revision).bind(self.catalog_revision)
            .bind(error).bind(instructions).execute(&mut **tx).await?;
        if touched.rows_affected() == 0 {
            return Err(Error::Revision);
        }
        if let Ok(snapshot) = catalog {
            clear_tools(tx, self.organization_id, self.id).await?;
            if !snapshot.tools.is_empty() {
                QueryBuilder::new("INSERT INTO connector_tools (organization_id,connector_id,tool_name,description,input_schema,annotations_json,schema_bytes,provider_version) ")
                    .push_values(snapshot.tools, |mut row, tool| { row.push_bind(self.organization_id).push_bind(self.id)
                        .push_bind(tool.name).push_bind(tool.description).push_bind(tool.input_schema)
                        .push_bind(tool.annotations).push_bind(tool.schema_bytes).push_bind(&snapshot.provider_version); })
                    .build().execute(&mut **tx).await?;
            }
        }
        Ok(())
    }
}
