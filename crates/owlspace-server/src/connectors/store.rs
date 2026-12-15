use futures_util::TryStreamExt;
use owlspace_types::connectors::{
    ConnectorAuthKind, ConnectorDriverKind, ConnectorScope, ConnectorStatus, ConnectorSummary,
    DeliveryConnector,
};
use serde_json::Value;
use sqlx::{AssertSqlSafe, Postgres, QueryBuilder, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Error,
    remote_mcp::{Catalog, Failure},
    scope_from_db, secrets,
};

const DELIVERY_CONNECTOR_BYTES: usize = 32 * 1024;

const VISIBLE: &str = "c.organization_id = $1 AND (
    c.scope = 'organization' OR (c.scope = 'workspace' AND c.workspace_id = $2)
    OR (c.scope = 'personal' AND c.owner_account_id = $3))";
const CONFIG: &str = "c.id, c.organization_id, c.workspace_id, c.owner_account_id, c.scope, c.slug,
    c.title, c.description, c.enabled, c.endpoint_url, c.auth_kind, c.encrypted_secret, c.header_names,
    c.key_version, c.configuration_revision, c.catalog_revision";
const SUMMARY: &str = "c.id, c.organization_id, c.workspace_id, c.scope, c.slug, c.title, c.description,
    c.enabled, c.driver_kind, c.endpoint_url, c.auth_kind, c.header_names, c.status, c.last_error,
    c.configuration_revision, c.catalog_revision, c.catalog_refreshed_at, c.created_at, c.updated_at,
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
}

fn auth_kind(kind: &str) -> ConnectorAuthKind {
    match kind {
        "none" => ConnectorAuthKind::None,
        "bearer" => ConnectorAuthKind::Bearer,
        "custom_headers" => ConnectorAuthKind::CustomHeaders,
        _ => unreachable!("connector auth kind constraint"),
    }
}

impl From<SummaryRow> for ConnectorSummary {
    fn from(row: SummaryRow) -> Self {
        Self {
            id: row.id,
            organization_id: row.organization_id,
            workspace_id: row.workspace_id,
            scope: scope_from_db(&row.scope),
            slug: row.slug,
            title: row.title,
            description: row.description,
            enabled: row.enabled,
            driver_kind: match row.driver_kind.as_str() {
                "remote_mcp" => ConnectorDriverKind::RemoteMcp,
                _ => unreachable!("connector driver kind constraint"),
            },
            endpoint_url: row.endpoint_url,
            auth_kind: auth_kind(&row.auth_kind),
            header_names: row.header_names,
            status: match row.status.as_str() {
                "ready" => ConnectorStatus::Ready,
                "error" => ConnectorStatus::Error,
                "disabled" => ConnectorStatus::Disabled,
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
    pub(super) encrypted_secret: Option<Vec<u8>>,
    pub(super) header_names: Vec<String>,
    pub(super) key_version: i16,
    pub(super) revision: i64,
    pub(super) catalog_revision: i64,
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
            encrypted_secret: row.try_get("encrypted_secret")?,
            header_names: row.try_get("header_names")?,
            key_version: row.try_get("key_version")?,
            revision: row.try_get("configuration_revision")?,
            catalog_revision: row.try_get("catalog_revision")?,
        })
    }
}

impl Configuration {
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
            scope, slug, title, description, enabled, endpoint_url, auth_kind, encrypted_secret, header_names, key_version, status)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14, CASE WHEN $9 THEN 'ready' ELSE 'disabled' END)")
            .bind(self.id).bind(self.organization_id).bind(self.workspace_id).bind(self.owner_account_id)
            .bind(self.scope.as_str()).bind(&self.slug).bind(&self.title).bind(&self.description)
            .bind(self.enabled).bind(&self.endpoint_url).bind(self.auth_kind.as_str()).bind(&self.encrypted_secret)
            .bind(&self.header_names).bind(self.key_version).execute(&mut **tx).await.map_err(mutation_error)?;
        Ok(())
    }

    pub(super) async fn update(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        endpoint_changed: bool,
    ) -> Result<(), Error> {
        let updated = sqlx::query("UPDATE connectors SET slug = $4, title = $5, description = $6, enabled = $7,
            endpoint_url = $8, auth_kind = $9, encrypted_secret = $10, header_names = $11, key_version = $12,
            status = CASE WHEN NOT $7 THEN 'disabled' WHEN status = 'disabled' OR $13 THEN 'ready' ELSE status END,
            last_error = CASE WHEN NOT $7 OR $13 THEN NULL ELSE last_error END,
            server_instructions = CASE WHEN $13 THEN NULL ELSE server_instructions END,
            catalog_refreshed_at = CASE WHEN $13 THEN NULL ELSE catalog_refreshed_at END,
            configuration_revision = configuration_revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id,id,configuration_revision) = ($1,$2,$3)")
            .bind(self.organization_id).bind(self.id).bind(self.revision)
            .bind(&self.slug).bind(&self.title).bind(&self.description).bind(self.enabled).bind(&self.endpoint_url)
            .bind(self.auth_kind.as_str()).bind(&self.encrypted_secret).bind(&self.header_names).bind(self.key_version)
            .bind(endpoint_changed).execute(&mut **tx).await.map_err(mutation_error)?;
        if updated.rows_affected() == 0 {
            return Err(Error::Revision);
        }
        if endpoint_changed {
            clear_tools(tx, self.organization_id, self.id).await?;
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
            .map(Into::into)
            .collect())
    }

    pub(crate) async fn summary(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
    ) -> Result<ConnectorSummary, Error> {
        let sql = format!("SELECT {SUMMARY} FROM connectors c WHERE {VISIBLE} AND c.id = $4");
        sqlx::query_as::<_, SummaryRow>(AssertSqlSafe(sql))
            .bind(self.organization_id)
            .bind(self.workspace_id)
            .bind(self.personal)
            .bind(id)
            .fetch_optional(&mut **tx)
            .await?
            .map(Into::into)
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

    pub(crate) async fn has_tool(
        self,
        tx: &mut Transaction<'_, Postgres>,
        id: Uuid,
        tool: &str,
    ) -> Result<bool, Error> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM connector_tools WHERE (organization_id,connector_id,tool_name) = ($1,$2,$3))")
            .bind(self.organization_id).bind(id).bind(tool).fetch_one(&mut **tx).await?)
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
            ON (t.organization_id,t.connector_id) = (c.organization_id,c.id) WHERE {VISIBLE} AND c.enabled AND c.status <> 'disabled'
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
    organization_id: Uuid,
    configuration_revision: i64,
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

async fn clear_tools(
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
        catalog: Result<Catalog, Failure>,
    ) -> Result<(), Error> {
        let (instructions, error) = match &catalog {
            Ok(snapshot) => (snapshot.instructions.as_deref(), None),
            Err(error) => (None, Some(error.message())),
        };
        let touched = sqlx::query("UPDATE connectors SET status = CASE WHEN $5::text IS NULL THEN 'ready' ELSE 'error' END,
            last_error = $5, server_instructions = CASE WHEN $5 IS NULL THEN $6 ELSE server_instructions END,
            catalog_revision = catalog_revision + CASE WHEN $5 IS NULL THEN 1 ELSE 0 END,
            catalog_refreshed_at = CASE WHEN $5 IS NULL THEN clock_timestamp() ELSE catalog_refreshed_at END, updated_at = clock_timestamp()
            WHERE (organization_id,id,configuration_revision,catalog_revision) = ($1,$2,$3,$4) AND enabled")
            .bind(self.organization_id).bind(self.id).bind(self.configuration_revision).bind(self.catalog_revision)
            .bind(error).bind(instructions).execute(&mut **tx).await?;
        if touched.rows_affected() == 0 {
            return Err(Error::Revision);
        }
        if let Ok(snapshot) = catalog {
            clear_tools(tx, self.organization_id, self.id).await?;
            if !snapshot.tools.is_empty() {
                QueryBuilder::new("INSERT INTO connector_tools (organization_id,connector_id,tool_name,description,input_schema,annotations_json,schema_bytes) ")
                    .push_values(snapshot.tools, |mut row, tool| { row.push_bind(self.organization_id).push_bind(self.id)
                        .push_bind(tool.name).push_bind(tool.description).push_bind(tool.input_schema)
                        .push_bind(tool.annotations).push_bind(tool.schema_bytes); })
                    .build().execute(&mut **tx).await?;
            }
        }
        Ok(())
    }
}
