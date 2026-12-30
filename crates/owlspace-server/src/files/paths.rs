//! Canonical paths, version lookup, and pinned read snapshots.

use super::{
    Access, FileActor, FileCaller, FileError, FileNamespace, FileRequestScope, ReadSnapshotLease,
    Result, SpaceFiles, SpacePath, SpaceVersion, VersionRef, WorkspaceSource,
};
use super::{ScopedTransaction, intents};
use crate::authority::WorkspaceScope;
use crate::{auth::AuthError, authority::AuthorityError};
use percent_encoding::percent_decode_str;
use sqlx::{AssertSqlSafe, PgConnection, Postgres, Transaction};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use time::Duration;
use unicode_normalization::UnicodeNormalization as _;
use uuid::Uuid;

impl SpaceFiles {
    pub(crate) async fn authorize_read(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: FileCaller<'_>,
        request: FileRequestScope,
    ) -> Result<(FileNamespace, Uuid, Option<Uuid>)> {
        let identity = caller.identify(&self.authority, tx, request, false).await?;
        let generation = caller
            .file_claim(tx, request, identity)
            .await?
            .map(|claim| claim.generation);
        let account = identity.account.ok_or(AuthorityError::Denied)?;
        Ok((identity.namespace, account, generation))
    }

    pub(crate) async fn authorize_download_batch(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        caller: FileCaller<'_>,
        request: FileRequestScope,
    ) -> Result<(FileNamespace, FileActor)> {
        let identity = caller.identify(&self.authority, tx, request, false).await?;
        caller.file_claim(tx, request, identity).await?;
        Ok((identity.namespace, identity.actor))
    }

    pub async fn get_path(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        uri: &str,
    ) -> Result<SpacePath> {
        let scope = scope.into();
        let path = canonical_for(scope, uri)?;
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope).await?.0;
        find_path(&mut tx, scope, &path)
            .await?
            .ok_or(FileError::NotFound)
    }

    pub async fn list_paths(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SpacePath>> {
        if !(1..=1000).contains(&limit) {
            return Err(FileError::Invalid("path list limit"));
        }
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope.into()).await?.0;
        list_active_paths(&mut tx, scope, None, after, limit).await
    }

    pub async fn get_version(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        reference: VersionRef,
    ) -> Result<SpaceVersion> {
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope.into()).await?.0;
        version_by_ref(&mut tx, scope, reference).await
    }

    /// Resolve a path and its current immutable version together under the caller's read authority.
    /// Use [`Self::begin_read_snapshot`] to pin versions across later object I/O.
    ///
    /// # Errors
    /// Rejects unauthorized readers, invalid paths, missing files, or database failures.
    pub async fn get_current_version(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        uri: &str,
    ) -> Result<(SpacePath, SpaceVersion)> {
        let scope = scope.into();
        let path = canonical_for(scope, uri)?;
        let mut tx = self.begin_read().await?;
        let scope = self.authorize_read(&mut tx, caller, scope).await?.0;
        let path = find_path(&mut tx, scope, &path)
            .await?
            .ok_or(FileError::NotFound)?;
        let version_id = path.current_version_id.ok_or(FileError::NotFound)?;
        let version = version_by_ref(
            &mut tx,
            scope,
            VersionRef {
                path_id: path.path_id,
                version_id,
            },
        )
        .await?;
        tx.commit().await?;
        Ok((path, version))
    }

    /// Resolve the complete current source, ordered by canonical path, on a connection
    /// that already holds the Workspace write lock and has checked file-read authority.
    /// A tree matches descendants of a directory, never same-prefix siblings.
    ///
    /// With a TTL, pin the immutable versions for external reads after commit. Without
    /// a TTL, read only the current set so a later transaction can compare it with the
    /// original snapshot. Roll back on error.
    pub async fn workspace_source_in(
        &self,
        db: &mut PgConnection,
        scope: WorkspaceScope,
        source: WorkspaceSource<'_>,
        limit: u32,
        pin_ttl: Option<Duration>,
    ) -> Result<Vec<(SpacePath, SpaceVersion)>> {
        if !(1..=1000).contains(&limit) {
            return Err(FileError::Invalid("workspace source limit"));
        }
        if pin_ttl.is_some_and(|ttl| !ttl.is_positive() || ttl > Duration::minutes(15)) {
            return Err(FileError::Invalid("workspace source pin TTL"));
        }
        let paths = match source {
            WorkspaceSource::Tree(root) => {
                let root = canonical_input(scope.into(), root.strip_suffix('/').unwrap_or(root))?;
                let prefix = format!("{root}/");
                let matches = list_active_paths(db, scope, Some(&prefix), None, limit + 1).await?;
                if matches.len() > limit as usize {
                    return Err(FileError::Invalid("workspace source exceeds file limit"));
                }
                matches
            }
            WorkspaceSource::Paths(inputs) | WorkspaceSource::ExistingPaths(inputs) => {
                let strict = matches!(source, WorkspaceSource::Paths(_));
                if strict && (inputs.is_empty() || inputs.len() > limit as usize) {
                    return Err(FileError::Invalid("workspace source path count"));
                }
                let paths = inputs
                    .iter()
                    .map(|path| canonical_input(scope.into(), path))
                    .collect::<Result<BTreeSet<_>>>()?;
                if strict && paths.len() != inputs.len() {
                    return Err(FileError::Invalid("duplicate workspace source path"));
                }
                let paths: Vec<_> = paths.into_iter().collect();
                let matched = sqlx::query_as(
                    "SELECT * FROM space_paths WHERE (organization_id, scope, ns_id) = ($1, 'workspace', $2)
                     AND canonical_path = ANY($3) AND current_version_id IS NOT NULL
                     ORDER BY canonical_path LIMIT $4",
                )
                .bind(scope.organization_id)
                .bind(scope.workspace_id)
                .bind(paths)
                .bind(i64::from(limit) + 1)
                .fetch_all(&mut *db)
                .await?;
                if strict && matched.len() != inputs.len() {
                    return Err(FileError::NotFound);
                }
                if matched.len() > limit as usize {
                    return Err(FileError::Invalid("workspace source exceeds file limit"));
                }
                matched
            }
        };
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let versions = workspace_source_versions(db, scope, &paths, pin_ttl).await?;
        paths
            .into_iter()
            .map(|path| {
                let key = (
                    path.path_id,
                    path.current_version_id.ok_or(FileError::NotFound)?,
                );
                let version = versions.get(&key).cloned().ok_or(FileError::NotFound)?;
                Ok((path, version))
            })
            .collect()
    }

    pub async fn begin_read_snapshot(
        &self,
        caller: FileCaller<'_>,
        scope: impl Into<FileRequestScope> + Send,
        references: &[VersionRef],
        ttl: Duration,
    ) -> Result<ReadSnapshotLease> {
        if references.is_empty()
            || references.len() > 64
            || !ttl.is_positive()
            || ttl > Duration::minutes(15)
        {
            return Err(FileError::Invalid("read snapshot bounds"));
        }
        let ScopedTransaction {
            mut tx, identity, ..
        } = self
            .fenced_scoped(caller, scope.into(), Access::Read, None)
            .await?;
        let scope = identity.namespace;
        let expires_at = intents::now(&mut tx).await? + ttl;
        let mut references = references.to_vec();
        references.sort_unstable();
        references.dedup();
        let mut versions = Vec::with_capacity(references.len());
        for reference in references {
            let version = sqlx::query_as("UPDATE space_file_versions v SET read_pinned_until = GREATEST(COALESCE(read_pinned_until, '-infinity'), $6)
                WHERE (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) = ($1,$2,$3,$4,$5) AND v.deleted_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
                RETURNING v.*")
                .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(reference.path_id).bind(reference.version_id).bind(expires_at)
                .fetch_optional(&mut *tx).await?.ok_or(FileError::NotFound)?;
            versions.push(version);
        }
        tx.commit().await?;
        Ok(ReadSnapshotLease {
            expires_at,
            versions,
        })
    }
}

async fn workspace_source_versions(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    paths: &[SpacePath],
    ttl: Option<Duration>,
) -> Result<BTreeMap<(Uuid, Uuid), SpaceVersion>> {
    let (path_ids, version_ids): (Vec<_>, Vec<_>) = paths
        .iter()
        .map(|path| {
            Ok((
                path.path_id,
                path.current_version_id.ok_or(FileError::NotFound)?,
            ))
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .unzip();
    let selection = "unnest($3::uuid[], $4::uuid[]) AS source(path_id, version_id)
        WHERE (v.organization_id, v.scope, v.ns_id) = ($1, 'workspace', $2)
            AND (v.path_id, v.version_id) = (source.path_id, source.version_id)
            AND v.deleted_at IS NULL
            AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)";
    let versions: Vec<SpaceVersion> = if let Some(ttl) = ttl {
        let expires_at = intents::now(db).await? + ttl;
        let sql = format!("UPDATE space_file_versions v SET read_pinned_until =
            GREATEST(COALESCE(v.read_pinned_until, '-infinity'), $5) FROM {selection} RETURNING v.*");
        sqlx::query_as(AssertSqlSafe(sql))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(path_ids)
            .bind(version_ids)
            .bind(expires_at)
            .fetch_all(db)
            .await?
    } else {
        let sql = format!("SELECT v.* FROM space_file_versions v, {selection}");
        sqlx::query_as(AssertSqlSafe(sql))
            .bind(scope.organization_id)
            .bind(scope.workspace_id)
            .bind(path_ids)
            .bind(version_ids)
            .fetch_all(db)
            .await?
    };
    Ok(versions
        .into_iter()
        .map(|v| ((v.path_id, v.version_id), v))
        .collect())
}

pub(crate) enum PathLookup<'a> {
    Canonical(&'a str),
    Id(Uuid),
}

impl PathLookup<'_> {
    pub(crate) async fn find(
        &self,
        db: &mut PgConnection,
        scope: impl Into<FileNamespace> + Send,
    ) -> Result<SpacePath> {
        let scope = scope.into();
        match self {
            Self::Canonical(path) => find_path(db, scope, path).await?,
            Self::Id(id) => sqlx::query_as(
                "SELECT * FROM space_paths WHERE (organization_id, scope, ns_id, path_id) = ($1, $2, $3, $4)",
            ).bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(id).fetch_optional(db).await?,
        }.ok_or(FileError::NotFound)
    }
}

pub(crate) async fn list_active_paths(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    prefix: Option<&str>,
    after: Option<&str>,
    limit: u32,
) -> Result<Vec<SpacePath>> {
    let scope = scope.into();
    let sql = format!(
        "SELECT * FROM space_paths WHERE {}
        AND current_version_id IS NOT NULL AND ($3::text IS NULL OR starts_with(canonical_path, $3))
        AND ($4::text IS NULL OR canonical_path > $4) ORDER BY canonical_path LIMIT $5",
        scope.partition()
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(prefix)
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(db)
        .await?)
}

/// Resolve exact paths and immutable metadata in one authorized snapshot.
pub(crate) async fn resolve_manifest(
    db: &mut PgConnection,
    scope: FileNamespace,
    paths: &[String],
) -> Result<Vec<owlspace_types::files::SpaceFileDetails>> {
    use owlspace_types::files::{SpaceFileDetails, SpaceFilePath, SpaceFileVersion};

    #[derive(sqlx::FromRow)]
    struct Row {
        path_id: Uuid,
        canonical_path: String,
        revision: i64,
        version_id: Option<Uuid>,
        size_bytes: Option<i64>,
        sha256: Option<String>,
        content_type: Option<String>,
    }
    validate_materialization_paths(paths.iter().map(String::as_str))?;
    let sql = format!(
        "SELECT p.path_id, p.canonical_path, p.revision, v.version_id,
        v.size_bytes, v.sha256, v.content_type
        FROM (SELECT * FROM space_paths WHERE {} AND canonical_path = ANY($3)) p
        LEFT JOIN space_file_versions v
          ON (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) =
             (p.organization_id, p.scope, p.ns_id, p.path_id, p.current_version_id)
          AND v.deleted_at IS NULL
          AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
        ORDER BY p.canonical_path",
        scope.partition()
    );
    let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(paths)
        .fetch_all(db)
        .await?;
    rows.into_iter()
        .map(|row| {
            let current_version =
                match (row.version_id, row.size_bytes, row.sha256, row.content_type) {
                    (Some(version_id), Some(size_bytes), Some(sha256), Some(content_type)) => {
                        Some(SpaceFileVersion {
                            path_id: row.path_id,
                            version_id,
                            size_bytes,
                            sha256,
                            content_type,
                        })
                    }
                    (None, None, None, None) => None,
                    _ => return Err(AuthError::Internal.into()),
                };
            Ok(SpaceFileDetails {
                path: SpaceFilePath {
                    path_id: row.path_id,
                    canonical_path: row.canonical_path,
                    revision: row.revision,
                    current_version_id: row.version_id,
                },
                current_version,
            })
        })
        .collect()
}

/// Return only fully scoped, live versions, in input order.
pub(crate) async fn download_batch_versions(
    db: &mut PgConnection,
    scope: FileNamespace,
    refs: &[owlspace_types::files::SpaceFileVersionRef],
) -> Result<Vec<DownloadVersion>> {
    let (paths, versions): (Vec<_>, Vec<_>) = refs
        .iter()
        .map(|item| (item.path_id, item.version_id))
        .unzip();
    let rows: Vec<DownloadVersion> = sqlx::query_as("SELECT p.canonical_path, v.version_id, v.storage_key, v.size_bytes
        FROM unnest($4::uuid[], $5::uuid[]) WITH ORDINALITY AS r(path_id, version_id, position)
        JOIN space_file_versions v ON (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) =
            ($1, $2, $3, r.path_id, r.version_id)
        JOIN space_paths p ON (p.organization_id, p.scope, p.ns_id, p.path_id) =
            (v.organization_id, v.scope, v.ns_id, v.path_id)
        WHERE v.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)
        ORDER BY r.position")
        .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id())
        .bind(paths).bind(versions).fetch_all(db).await?;
    if rows.len() != refs.len() {
        return Err(FileError::NotFound);
    }
    validate_materialization_paths(rows.iter().map(|row| row.canonical_path.as_str()))?;
    Ok(rows)
}

#[derive(sqlx::FromRow)]
pub(crate) struct DownloadVersion {
    pub canonical_path: String,
    pub version_id: Uuid,
    pub storage_key: String,
    pub size_bytes: i64,
}

pub(super) fn validate_materialization_paths<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let mut entries = BTreeMap::new();
    for path in paths {
        for (part, file) in path
            .match_indices('/')
            .map(|(index, _)| (&path[..index], false))
            .chain(std::iter::once((path, true)))
        {
            match entries.entry(part.to_lowercase().to_uppercase().nfc().collect::<String>()) {
                std::collections::btree_map::Entry::Occupied(entry)
                    if file || entry.get() != &(part, false) =>
                {
                    return Err(FileError::Invalid("conflicting Space File paths"));
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert((part, file));
                }
            }
        }
    }
    Ok(())
}

pub(super) async fn find_path(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    canonical: &str,
) -> Result<Option<SpacePath>> {
    let scope = scope.into();
    let sql = format!(
        "SELECT * FROM space_paths WHERE {} AND canonical_path = $3",
        scope.partition()
    );
    Ok(sqlx::query_as(AssertSqlSafe(sql))
        .bind(scope.organization_id)
        .bind(scope.id())
        .bind(canonical)
        .fetch_optional(db)
        .await?)
}

pub(super) async fn set_path(
    db: &mut PgConnection,
    scope: FileNamespace,
    path: Uuid,
    version: Option<Uuid>,
) -> Result<SpacePath> {
    Ok(sqlx::query_as("UPDATE space_paths SET current_version_id = $5, revision = revision + 1, updated_at = clock_timestamp()
            WHERE (organization_id, scope, ns_id, path_id) = ($1,$2,$3,$4) RETURNING *")
        .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(path).bind(version).fetch_one(db).await?)
}

pub(crate) async fn version_by_ref(
    db: &mut PgConnection,
    scope: impl Into<FileNamespace> + Send,
    reference: VersionRef,
) -> Result<SpaceVersion> {
    let scope = scope.into();
    sqlx::query_as("SELECT * FROM space_file_versions v WHERE (v.organization_id, v.scope, v.ns_id, v.path_id, v.version_id) = ($1,$2,$3,$4,$5)
        AND v.deleted_at IS NULL AND NOT EXISTS (SELECT 1 FROM blob_gc_jobs g WHERE g.storage_key = v.storage_key)")
        .bind(scope.organization_id).bind(scope.scope().as_str()).bind(scope.id()).bind(reference.path_id).bind(reference.version_id)
        .fetch_optional(db).await?.ok_or(FileError::NotFound)
}

/// Decode URI segments once and return the normalized namespace-relative index key.
pub fn canonical_path(scope: WorkspaceScope, uri: &str) -> Result<String> {
    canonical_for(scope.into(), uri)
}

pub(super) fn canonical_for(scope: FileRequestScope, uri: &str) -> Result<String> {
    use owlspace_types::files::SpaceFileScope;
    let (namespace, body) = uri
        .strip_prefix("space://")
        .and_then(|uri| uri.split_once('/'))
        .ok_or(FileError::Invalid("space path"))?;
    let matches = match scope.scope {
        SpaceFileScope::Organization => namespace == "org",
        SpaceFileScope::Personal => namespace == "personal",
        SpaceFileScope::Workspace => Uuid::parse_str(namespace)
            .ok()
            .zip(scope.entry_workspace_id)
            .is_some_and(|(actual, expected)| actual == expected),
    };
    if !matches || body.len() > 3072 {
        return Err(FileError::Invalid("space path"));
    }
    normalize_parts(body.split('/').map(|part| {
        for (i, byte) in part.bytes().enumerate() {
            if byte == b'%'
                && !part
                    .as_bytes()
                    .get(i + 1..i + 3)
                    .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
            {
                return Err(FileError::Invalid("space path escape"));
            }
        }
        percent_decode_str(part)
            .decode_utf8()
            .map_err(|_| FileError::Invalid("space path encoding"))
    }))
}

pub(crate) fn canonical_input(scope: FileRequestScope, input: &str) -> Result<String> {
    if input.starts_with("space://") {
        canonical_for(scope, input)
    } else {
        canonical_relative_path(input)
    }
}

/// Validate relative wire paths after transport decoding. Percent characters are literal.
pub(crate) fn canonical_relative_path(path: &str) -> Result<String> {
    if path.len() > 3072 {
        return Err(FileError::Invalid("space path length"));
    }
    normalize_parts(path.split('/').map(|part| Ok(Cow::Borrowed(part))))
}

fn normalize_parts<'a>(parts: impl Iterator<Item = Result<Cow<'a, str>>>) -> Result<String> {
    let mut canonical = String::new();
    for part in parts {
        let part: String = part?.nfc().collect();
        if part.is_empty()
            || part.len() > 255
            || part.ends_with(['.', ' '])
            || owlspace_types::portable_path::is_windows_reserved_device_name(&part)
            || part
                .chars()
                .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        {
            return Err(FileError::Invalid("space path segment"));
        }
        if !canonical.is_empty() {
            canonical.push('/');
        }
        canonical.push_str(&part);
    }
    if canonical.len() > 1024 {
        return Err(FileError::Invalid("space path length"));
    }
    Ok(canonical)
}

pub(crate) fn version_dto(version: SpaceVersion) -> owlspace_types::files::SpaceFileVersion {
    owlspace_types::files::SpaceFileVersion {
        path_id: version.path_id,
        version_id: version.version_id,
        size_bytes: version.size_bytes,
        sha256: version.sha256,
        content_type: version.content_type,
    }
}
