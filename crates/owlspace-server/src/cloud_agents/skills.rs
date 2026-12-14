//! Provider cache snapshots and deterministic skill archives.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io::{Cursor, Write},
};

use a13n::raw::models::SkillSelection;
use owlspace_types::cloud_agents::CloudProviderKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Postgres, QueryBuilder, Transaction};
use uuid::Uuid;
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

use crate::{
    auth::{AuthService, Result},
    authority::WorkspaceScope,
};

use super::{DecryptedCloudConnection, runtime_store::Run};

pub(super) const OPENAI_SKILL_LIMIT: i64 = 20;

/// Native attachments prepared before the context or turn write-ahead marker.
#[derive(Default)]
pub enum PreparedSkills {
    #[default]
    None,
    Session(Vec<Value>),
    A13n(A13nRunSkills),
}

/// The selected revision and exact Run override are frozen for idempotent replay.
#[derive(Deserialize, Serialize)]
pub struct A13nRunSkills {
    pub(super) revision_id: String,
    pub(super) selections: Vec<SkillSelection>,
}

pub struct SkillSnapshot {
    pub(super) packages: Vec<CloudSkillPackage>,
    pub(super) mappings: SkillMappings,
    pub(super) content: HashMap<String, Vec<u8>>,
}

pub(super) struct CloudSkillPackage {
    id: Uuid,
    pub scope: String,
    pub slug: String,
    pub digest: String,
    pub files: Vec<SkillFile>,
}

pub(super) struct SkillFile {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub(super) struct Mapping {
    pub id: String,
    pub version: String,
    pub name: String,
}

#[derive(Default)]
pub(super) struct SkillMappings {
    existing: HashMap<String, Mapping>,
    new: HashMap<String, Mapping>,
}

impl SkillMappings {
    pub fn get(&self, digest: &str) -> Option<&Mapping> {
        self.new.get(digest).or_else(|| self.existing.get(digest))
    }

    pub fn record(&mut self, digest: String, mapping: Mapping) {
        self.new.insert(digest, mapping);
    }
}

#[derive(sqlx::FromRow)]
struct PackageRow {
    id: Uuid,
    scope: String,
    slug: String,
    digest: String,
    path: String,
    sha256: String,
}

pub(super) async fn load(
    auth: &AuthService,
    conn: &DecryptedCloudConnection,
    run: &Run,
    claim_generation: Uuid,
    personal_session: bool,
) -> Result<SkillSnapshot> {
    let scope = run.target().workspace;
    let mut tx = auth.begin_read().await?;
    let owner = if personal_session {
        crate::dispatch::context::cloud_skill_owner(
            &mut tx,
            scope,
            run.delivery_id,
            claim_generation,
        )
        .await?
    } else {
        None
    };
    let package_limit = if conn.provider_kind == CloudProviderKind::OpenaiAgents {
        OPENAI_SKILL_LIMIT
    } else {
        i64::MAX
    };
    let rows: Vec<PackageRow> = sqlx::query_as(
        r#"WITH eligible AS (
            SELECT id, scope, slug, digest FROM skills
            WHERE (organization_id, workspace_id) = ($1, $2) AND scope = 'workspace'
            UNION ALL
            SELECT id, scope, slug, digest FROM skills
            WHERE (organization_id, workspace_id, owner_account_id) = ($1, $2, $3) AND scope = 'personal'
        ), selected AS (
            SELECT * FROM eligible ORDER BY scope COLLATE "C", slug COLLATE "C" LIMIT $4
        )
        SELECT s.id, s.scope, s.slug, s.digest, f.path, f.sha256
        FROM selected s JOIN skill_files f
          ON (f.organization_id, f.workspace_id, f.skill_id) = ($1, $2, s.id)
        ORDER BY s.scope COLLATE "C", s.slug COLLATE "C", f.path COLLATE "C""#,
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(owner)
    .bind(package_limit)
    .fetch_all(&mut *tx)
    .await?;
    let mut packages: Vec<CloudSkillPackage> = Vec::new();
    for row in rows {
        if packages.last().is_none_or(|p| p.id != row.id) {
            packages.push(CloudSkillPackage {
                id: row.id,
                scope: row.scope,
                slug: row.slug,
                digest: row.digest,
                files: Vec::new(),
            });
        }
        packages
            .last_mut()
            .expect("package exists")
            .files
            .push(SkillFile {
                path: row.path,
                sha256: row.sha256,
            });
    }
    let per_file = conn.provider_kind == CloudProviderKind::AnthropicManaged;
    if per_file {
        let mut remaining = super::anthropic::skill_file_budget(&run.binding_json);
        packages.retain(|package| {
            if package.files.len() > remaining {
                return false;
            }
            remaining -= package.files.len();
            true
        });
    }
    let digests = if per_file {
        packages
            .iter()
            .flat_map(|package| package.files.iter().map(|file| file.sha256.as_str()))
            .collect::<BTreeSet<_>>()
    } else {
        packages
            .iter()
            .map(|package| package.digest.as_str())
            .collect()
    };
    let mappings = load_mappings(&mut tx, conn, &digests.into_iter().collect::<Vec<_>>()).await?;
    let content = load_missing_content(&mut tx, scope, &packages, &mappings, per_file).await?;
    tx.commit().await?;
    Ok(SkillSnapshot {
        packages,
        mappings,
        content,
    })
}

async fn load_missing_content(
    tx: &mut Transaction<'_, Postgres>,
    scope: WorkspaceScope,
    packages: &[CloudSkillPackage],
    mappings: &SkillMappings,
    per_file: bool,
) -> sqlx::Result<HashMap<String, Vec<u8>>> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    let mut paths = Vec::new();
    for package in packages {
        if !per_file && mappings.get(&package.digest).is_some() {
            continue;
        }
        for file in &package.files {
            if (!per_file || mappings.get(&file.sha256).is_none()) && seen.insert(&file.sha256) {
                ids.push(package.id);
                paths.push(file.path.as_str());
            }
        }
    }
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT f.sha256, f.content FROM unnest($3::uuid[], $4::text[]) AS missing(skill_id, path)
         JOIN skill_files f
           ON (f.organization_id,f.workspace_id,f.skill_id,f.path) = ($1,$2,missing.skill_id,missing.path)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(&ids)
    .bind(&paths)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().collect())
}

async fn load_mappings(
    tx: &mut Transaction<'_, Postgres>,
    conn: &DecryptedCloudConnection,
    digests: &[&str],
) -> sqlx::Result<SkillMappings> {
    if digests.is_empty() {
        return Ok(SkillMappings::default());
    }
    let rows = sqlx::query_as::<_, (String, String, String, String)>(
        "SELECT content_digest, remote_id, remote_version, remote_name FROM cloud_skill_mappings
        WHERE (organization_id, machine_id, provider_kind) = ($1, $2, $3) AND content_digest = ANY($4)",
    )
    .bind(conn.organization_id)
    .bind(conn.machine_id)
    .bind(conn.provider_kind.as_str())
    .bind(digests)
    .fetch_all(&mut **tx)
    .await?;
    Ok(SkillMappings {
        existing: rows
            .into_iter()
            .map(|(digest, remote_id, remote_version, remote_name)| {
                (
                    digest,
                    Mapping {
                        id: remote_id,
                        version: remote_version,
                        name: remote_name,
                    },
                )
            })
            .collect(),
        new: HashMap::new(),
    })
}

pub(super) async fn save_mappings(
    auth: &AuthService,
    conn: &DecryptedCloudConnection,
    configuration_revision: i64,
    mappings: &SkillMappings,
) -> Result<()> {
    if mappings.new.is_empty() {
        return Ok(());
    }
    let mut tx = auth.begin().await?;
    // Serialize with connection replacement; an old in-flight upload cannot
    // repopulate a different credential's cache after invalidation.
    let current: Option<i64> = sqlx::query_scalar(
        "SELECT configuration_revision FROM cloud_service_connections
        WHERE (organization_id,machine_id)=($1,$2) AND disconnected_at IS NULL FOR SHARE",
    )
    .bind(conn.organization_id)
    .bind(conn.machine_id)
    .fetch_optional(&mut *tx)
    .await?;
    if current != Some(configuration_revision) {
        return Ok(());
    }

    let mut query = QueryBuilder::new(
        "INSERT INTO cloud_skill_mappings (organization_id, machine_id, provider_kind, content_digest, remote_id, remote_version, remote_name) ",
    );
    // Take unique-index locks in digest order when different contexts share a connection.
    let mut ordered: Vec<_> = mappings.new.iter().collect();
    ordered.sort_unstable_by_key(|(digest, _)| *digest);
    query.push_values(ordered, |mut row, (digest, mapping)| {
        row.push_bind(conn.organization_id)
            .push_bind(conn.machine_id)
            .push_bind(conn.provider_kind.as_str())
            .push_bind(digest)
            .push_bind(&mapping.id)
            .push_bind(&mapping.version)
            .push_bind(&mapping.name);
    });
    query
        .push(" ON CONFLICT DO NOTHING")
        .build()
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

impl CloudSkillPackage {
    pub fn zip(&self, content: &HashMap<String, Vec<u8>>) -> zip::result::ZipResult<Vec<u8>> {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(DateTime::default());
        // Package rows are ordered by path using the C collation.
        for file in &self.files {
            archive.start_file(format!("{}/{}", self.slug, file.path), options)?;
            archive.write_all(
                content
                    .get(&file.sha256)
                    .ok_or(zip::result::ZipError::FileNotFound)?,
            )?;
        }
        Ok(archive.finish()?.into_inner())
    }
}

/// Upload replies are resource identifiers, so a small body is sufficient.
pub(super) async fn decode_upload<T: serde::de::DeserializeOwned>(
    mut response: reqwest::Response,
) -> std::result::Result<T, super::CloudDriverError> {
    use super::CloudDriverError::Unavailable;
    const MAX_BYTES: usize = 64 * 1024;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Unavailable)? {
        if chunk.len() > MAX_BYTES - body.len() {
            return Err(Unavailable);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| Unavailable)
}
