//! Skill packages and their namespace-scoped PostgreSQL store.

mod yaml_budget;

use std::collections::BTreeMap;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use owlspace_types::{
    dispatch::DeliverySkillEntry,
    skills::{
        MAX_SKILL_FILE_BYTES as MAX_FILE_BYTES, MAX_SKILL_FILES as MAX_FILES,
        MAX_SKILL_PACKAGE_BYTES as MAX_PACKAGE_BYTES, SkillDetail, SkillFileContent,
        SkillFileEncoding, SkillFileInput, SkillFilter, SkillScope, SkillSummary,
    },
};
use rmcp::model::SkillFrontmatter;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::authority::WorkspaceScope;

const MAX_SKILLS: i64 = 100;
const COLUMNS: &str = "id, scope, slug, description, revision, digest, total_bytes, file_count, created_at, updated_at";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("Skill not found")]
    NotFound,
    #[error("Skill slug already exists in this scope")]
    Exists,
    #[error("Skill revision does not match")]
    Revision,
    #[error("Skill scope is limited to 100 packages")]
    Full,
    #[error("Skill database operation failed")]
    Database(#[from] sqlx::Error),
}

pub(crate) fn frontmatter(markdown: &str) -> Result<SkillFrontmatter, &'static str> {
    parse_frontmatter(frontmatter_yaml(markdown)?)
}

fn parse_frontmatter(yaml: &str) -> Result<SkillFrontmatter, &'static str> {
    let info: SkillFrontmatter = yaml_serde::from_str(yaml)
        .map_err(|_| "SKILL.md requires valid YAML name and description fields")?;
    if !valid_slug(&info.name)
        || info.description.trim().is_empty()
        || info.description.contains('\0')
        || info.description.chars().count() > 1024
    {
        return Err(
            "SKILL.md requires a lowercase Skill name and a description of at most 1024 characters",
        );
    }
    Ok(info)
}

fn frontmatter_yaml(markdown: &str) -> Result<&str, &'static str> {
    let mut lines = markdown.split_inclusive('\n');
    let Some(first) = lines
        .next()
        .filter(|line| line.trim_end_matches(['\n', '\r']) == "---")
    else {
        return Err("SKILL.md requires YAML frontmatter");
    };
    let rest = &markdown[first.len()..];
    let mut end = 0;
    for line in lines {
        if line.trim_end_matches(['\n', '\r']) == "---" {
            return Ok(&rest[..end]);
        }
        end += line.len();
    }
    Err("SKILL.md requires a closing YAML frontmatter delimiter")
}

pub(crate) fn valid_slug(slug: &str) -> bool {
    (1..=64).contains(&slug.len())
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn validate_path(path: &str) -> Result<(), Error> {
    if !crate::memory::is_safe_relative_path(path, 256) {
        return Err(Error::Invalid(
            "Skill path must be relative, at most 256 bytes, and contain no dot or empty segments, backslashes, or control characters",
        ));
    }
    Ok(())
}

pub(crate) fn wire_file(path: String, bytes: Vec<u8>) -> SkillFileContent {
    let (content, encoding) = match String::from_utf8(bytes) {
        // Leave room for package metadata inside the 16 MiB JSON envelope even
        // when every file in a 4 MiB package needs escaping.
        Ok(text)
            if !text.contains('\0')
                && serde_json::to_vec(&text).is_ok_and(|json| json.len() - 2 <= text.len() * 3) =>
        {
            (text, SkillFileEncoding::Utf8)
        }
        Ok(text) => (STANDARD.encode(text), SkillFileEncoding::Base64),
        Err(err) => (STANDARD.encode(err.into_bytes()), SkillFileEncoding::Base64),
    };
    SkillFileContent {
        path,
        content,
        encoding,
    }
}

struct PackageFile {
    content: Vec<u8>,
    sha256: String,
}

pub(crate) struct Package {
    files: BTreeMap<String, PackageFile>,
    info: SkillFrontmatter,
    digest: String,
    total_bytes: i32,
}

impl Package {
    pub(crate) fn parse(input: Vec<SkillFileInput>) -> Result<Self, Error> {
        if !(1..=MAX_FILES).contains(&input.len()) {
            return Err(Error::Invalid("Skill package requires 1 to 256 files"));
        }
        let mut files = BTreeMap::new();
        let mut total = 0;
        for file in input {
            validate_path(&file.path)?;
            let bytes = match file.encoding {
                SkillFileEncoding::Utf8 => file.content.into_bytes(),
                SkillFileEncoding::Base64 => STANDARD
                    .decode(file.content)
                    .map_err(|_| Error::Invalid("Skill file has invalid base64 content"))?,
            };
            if bytes.len() > MAX_FILE_BYTES {
                return Err(Error::Invalid("Skill file exceeds 512 KiB"));
            }
            total += bytes.len();
            if total > MAX_PACKAGE_BYTES {
                return Err(Error::Invalid("Skill package exceeds 4 MiB"));
            }
            if files.insert(file.path, bytes).is_some() {
                return Err(Error::Invalid("Skill file paths must be unique"));
            }
        }
        let markdown = files
            .get("SKILL.md")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or(Error::Invalid(
                "Skill package requires UTF-8 SKILL.md at its root",
            ))?;
        let yaml = frontmatter_yaml(markdown).map_err(Error::Invalid)?;
        // Count expanded aliases without constructing an unbounded JSON tree. A
        // 256 KiB expansion still fits one native MCP entry after escaping and the manifest.
        yaml_budget::check(yaml)
            .map_err(|_| Error::Invalid("SKILL.md requires valid, bounded YAML frontmatter"))?;
        let info = parse_frontmatter(yaml).map_err(Error::Invalid)?;
        let mut hasher = Sha256::new();
        let files = files
            .into_iter()
            .map(|(path, content)| {
                for bytes in [path.as_bytes(), content.as_slice()] {
                    hasher.update(
                        u32::try_from(bytes.len())
                            .expect("bounded Skill file")
                            .to_be_bytes(),
                    );
                    hasher.update(bytes);
                }
                let sha256 = hex::encode(Sha256::digest(&content));
                (path, PackageFile { content, sha256 })
            })
            .collect();
        Ok(Self {
            files,
            info,
            digest: hex::encode(hasher.finalize()),
            total_bytes: i32::try_from(total).expect("bounded Skill package"),
        })
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    scope: String,
    slug: String,
    description: String,
    revision: i64,
    digest: String,
    total_bytes: i32,
    file_count: i32,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

fn scope_from_db(scope: &str) -> SkillScope {
    match scope {
        "organization" => SkillScope::Organization,
        "workspace" => SkillScope::Workspace,
        "personal" => SkillScope::Personal,
        _ => unreachable!("SQL constrains Skill scope"),
    }
}

impl From<Row> for SkillSummary {
    fn from(row: Row) -> Self {
        Self {
            id: row.id,
            scope: scope_from_db(&row.scope),
            slug: row.slug,
            description: row.description,
            revision: row.revision,
            digest: row.digest,
            total_bytes: row.total_bytes,
            file_count: row.file_count,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Skills {
    pub organization_id: Uuid,
    pub workspace_id: Option<Uuid>,
    pub personal: Option<Uuid>,
}

#[derive(Clone, Copy)]
enum Lookup<'a> {
    List,
    Id(Uuid),
    Slug(&'a str),
}

impl Skills {
    pub(crate) const fn workspace(scope: WorkspaceScope, personal: Option<Uuid>) -> Self {
        Self {
            organization_id: scope.organization_id,
            workspace_id: Some(scope.workspace_id),
            personal,
        }
    }

    fn namespace(self, query: &mut QueryBuilder<Postgres>, scope: SkillScope) {
        query
            .push(" WHERE organization_id = ")
            .push_bind(self.organization_id);
        match scope {
            SkillScope::Organization => {
                query.push(" AND scope = 'organization'");
            }
            SkillScope::Workspace => {
                query
                    .push(" AND scope = 'workspace' AND workspace_id = ")
                    .push_bind(self.workspace_id);
            }
            SkillScope::Personal => {
                query
                    .push(" AND scope = 'personal' AND owner_account_id = ")
                    .push_bind(self.personal);
            }
        }
    }

    fn selection(
        self,
        columns: &str,
        filter: SkillFilter,
        lookup: Lookup<'_>,
    ) -> QueryBuilder<Postgres> {
        let mut query = QueryBuilder::new("SELECT * FROM (");
        self.select(&mut query, columns, filter, lookup);
        query.push(") selected");
        query
    }

    fn select(
        self,
        query: &mut QueryBuilder<Postgres>,
        columns: &str,
        filter: SkillFilter,
        lookup: Lookup<'_>,
    ) {
        let mut has_branch = false;
        let mut select = |scope| {
            if has_branch {
                query.push(" UNION ALL ");
            }
            has_branch = true;
            query.push("SELECT ").push(columns).push(" FROM skills");
            self.namespace(query, scope);
            match lookup {
                Lookup::Id(id) => {
                    query.push(" AND id = ").push_bind(id);
                }
                Lookup::Slug(slug) => {
                    query.push(" AND slug = ").push_bind(slug.to_owned());
                }
                Lookup::List => {}
            }
        };
        if matches!(filter, SkillFilter::All | SkillFilter::Organization) {
            select(SkillScope::Organization);
        }
        if matches!(filter, SkillFilter::All | SkillFilter::Workspace) {
            select(SkillScope::Workspace);
        }
        if filter == SkillFilter::Personal
            || (filter == SkillFilter::All && self.personal.is_some())
        {
            select(SkillScope::Personal);
        }
    }

    pub(crate) async fn discovery(
        db: &mut PgConnection,
        organization: Uuid,
        workspaces: &[Uuid],
        personal: Option<Uuid>,
    ) -> sqlx::Result<Vec<(Uuid, SkillSummary)>> {
        #[derive(sqlx::FromRow)]
        struct Located {
            location: Uuid,
            #[sqlx(flatten)]
            summary: Row,
        }
        if workspaces.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query_as::<_, Located>(sqlx::AssertSqlSafe(format!(
            "SELECT COALESCE(workspace_id, organization_id) AS location, {COLUMNS}
             FROM skills WHERE organization_id=$1 AND (
               scope='organization' OR (scope='workspace' AND workspace_id=ANY($2))
               OR (scope='personal' AND owner_account_id=$3))"
        )))
        .bind(organization)
        .bind(workspaces)
        .bind(personal)
        .fetch_all(db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.location, r.summary.into()))
            .collect())
    }

    pub(crate) async fn list(
        self,
        db: &mut PgConnection,
        filter: SkillFilter,
    ) -> sqlx::Result<Vec<SkillSummary>> {
        let rows: Vec<Row> = self
            .selection(COLUMNS, filter, Lookup::List)
            .push(" ORDER BY scope DESC, slug")
            .build_query_as()
            .fetch_all(db)
            .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub(crate) async fn list_page(
        self,
        db: &mut PgConnection,
        filter: SkillFilter,
        after: Option<&(SkillScope, String)>,
        limit: i64,
    ) -> sqlx::Result<Vec<SkillSummary>> {
        let mut query = self.selection(COLUMNS, filter, Lookup::List);
        if let Some((scope, slug)) = after {
            query
                .push(" WHERE scope COLLATE \"C\" < ")
                .push_bind(scope.as_str())
                .push(" OR (scope = ")
                .push_bind(scope.as_str())
                .push(" AND slug COLLATE \"C\" > ")
                .push_bind(slug)
                .push(")");
        }
        let rows: Vec<Row> = query
            .push(" ORDER BY scope COLLATE \"C\" DESC, slug COLLATE \"C\" LIMIT ")
            .push_bind(limit)
            .build_query_as()
            .fetch_all(db)
            .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub(crate) async fn effective(
        self,
        db: &mut PgConnection,
        limit: i64,
    ) -> sqlx::Result<Vec<SkillSummary>> {
        // Resolve collisions before applying provider or delivery limits.
        const PRIORITY: &str =
            "CASE scope WHEN 'personal' THEN 0 WHEN 'workspace' THEN 1 ELSE 2 END";
        let mut query = QueryBuilder::new("SELECT * FROM (SELECT DISTINCT ON (slug) * FROM (");
        self.select(&mut query, COLUMNS, SkillFilter::All, Lookup::List);
        let rows: Vec<Row> = query
            .push(") eligible ORDER BY slug, ")
            .push(PRIORITY)
            .push(") winners ORDER BY ")
            .push(PRIORITY)
            .push(", slug COLLATE \"C\" LIMIT ")
            .push_bind(limit)
            .build_query_as()
            .fetch_all(db)
            .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub(crate) async fn project(
        self,
        db: &mut PgConnection,
    ) -> sqlx::Result<Option<Vec<DeliverySkillEntry>>> {
        // Keep the complete effective catalog for daemon sync. Each runtime can
        // omit optional inline context without dropping the authorized read path.
        let mut rows = self.effective(db, i64::MAX).await?;
        rows.sort_by_key(|row| std::cmp::Reverse(row.scope.as_str()));
        Ok((!rows.is_empty()).then(|| {
            rows.into_iter()
                .map(|row| DeliverySkillEntry {
                    scope: row.scope,
                    slug: row.slug,
                    description: row.description,
                    digest: row.digest,
                })
                .collect()
        }))
    }

    async fn find(
        self,
        db: &mut PgConnection,
        filter: SkillFilter,
        lookup: Lookup<'_>,
    ) -> Result<SkillSummary, Error> {
        let row: Row = self
            .selection(COLUMNS, filter, lookup)
            .build_query_as()
            .fetch_optional(db)
            .await?
            .ok_or(Error::NotFound)?;
        Ok(row.into())
    }

    pub(crate) async fn by_slug(
        self,
        db: &mut PgConnection,
        scope: SkillScope,
        slug: &str,
    ) -> Result<SkillSummary, Error> {
        let filter = match scope {
            SkillScope::Organization => SkillFilter::Organization,
            SkillScope::Workspace => SkillFilter::Workspace,
            SkillScope::Personal => SkillFilter::Personal,
        };
        self.find(db, filter, Lookup::Slug(slug)).await
    }

    pub(crate) async fn summary(
        self,
        db: &mut PgConnection,
        id: Uuid,
    ) -> Result<SkillSummary, Error> {
        self.find(db, SkillFilter::All, Lookup::Id(id)).await
    }

    pub(crate) async fn detail(
        self,
        db: &mut PgConnection,
        id: Uuid,
    ) -> Result<SkillDetail, Error> {
        let summary = self.find(db, SkillFilter::All, Lookup::Id(id)).await?;
        let files: Vec<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT path, content FROM skill_files WHERE (organization_id, skill_id) = ($1, $2) ORDER BY path COLLATE \"C\"",
        ).bind(self.organization_id).bind(id).fetch_all(db).await?;
        Ok(SkillDetail {
            summary,
            files: files
                .into_iter()
                .map(|(path, bytes)| wire_file(path, bytes))
                .collect(),
        })
    }

    pub(crate) async fn paths(
        self,
        db: &mut PgConnection,
        summary: &SkillSummary,
    ) -> sqlx::Result<Vec<String>> {
        sqlx::query_scalar("SELECT path FROM skill_files WHERE (organization_id, skill_id) = ($1, $2) ORDER BY path COLLATE \"C\"")
            .bind(self.organization_id).bind(summary.id).fetch_all(db).await
    }

    pub(crate) async fn file(
        self,
        db: &mut PgConnection,
        summary: &SkillSummary,
        path: &str,
    ) -> Result<Vec<u8>, Error> {
        validate_path(path)?;
        sqlx::query_scalar("SELECT content FROM skill_files WHERE (organization_id, skill_id, path) = ($1, $2, $3)")
            .bind(self.organization_id).bind(summary.id).bind(path)
            .fetch_optional(db).await?.ok_or(Error::NotFound)
    }

    pub(crate) async fn byte_quota_usage(
        self,
        db: &mut PgConnection,
        scope: SkillScope,
        prior_bytes: i32,
        package: &Package,
    ) -> Result<Option<(i64, i64)>, Error> {
        let delta = i64::from(package.total_bytes) - i64::from(prior_bytes);
        if delta <= 0 {
            return Ok(None);
        }
        let mut query = QueryBuilder::new("SELECT COALESCE(sum(total_bytes), 0) FROM skills");
        self.namespace(&mut query, scope);
        let total = query.build_query_scalar::<i64>().fetch_one(db).await?;
        Ok(Some((total, total.saturating_add(delta))))
    }

    /// The caller holds the namespace write fence, which serializes quota checks and mutations.
    pub(crate) async fn create(
        self,
        db: &mut PgConnection,
        scope: SkillScope,
        actor: Uuid,
        package: Package,
    ) -> Result<SkillDetail, Error> {
        let mut query = QueryBuilder::new("SELECT count(*) FROM skills");
        self.namespace(&mut query, scope);
        if query
            .build_query_scalar::<i64>()
            .fetch_one(&mut *db)
            .await?
            >= MAX_SKILLS
        {
            return Err(Error::Full);
        }
        let row: Row = sqlx::query_as("INSERT INTO skills (organization_id, workspace_id, id, scope, owner_account_id, slug, description, digest, total_bytes, file_count, updated_by_account_id)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING id, scope, slug, description, revision, digest, total_bytes, file_count, created_at, updated_at")
            .bind(self.organization_id).bind(self.workspace_id.filter(|_| scope == SkillScope::Workspace)).bind(Uuid::new_v4()).bind(scope.as_str())
            .bind((scope == SkillScope::Personal).then_some(actor)).bind(&package.info.name).bind(&package.info.description)
            .bind(&package.digest).bind(package.total_bytes).bind(file_count(&package)).bind(actor)
            .fetch_one(&mut *db).await.map_err(mutation_error)?;
        self.insert_files(db, row.into(), package).await
    }

    /// The caller checked the revision while holding the namespace write fence.
    pub(crate) async fn update(
        self,
        db: &mut PgConnection,
        current: &SkillSummary,
        actor: Uuid,
        package: Package,
    ) -> Result<SkillDetail, Error> {
        let id = current.id;
        let row: Row = sqlx::query_as("UPDATE skills SET slug = $3, description = $4, digest = $5, total_bytes = $6, file_count = $7,
            updated_by_account_id = $8, updated_at = clock_timestamp(), revision = revision + 1
            WHERE (organization_id, id) = ($1, $2) RETURNING id, scope, slug, description, revision, digest, total_bytes, file_count, created_at, updated_at")
            .bind(self.organization_id).bind(id).bind(&package.info.name).bind(&package.info.description)
            .bind(&package.digest).bind(package.total_bytes).bind(file_count(&package)).bind(actor)
            .fetch_one(&mut *db).await.map_err(mutation_error)?;
        sqlx::query("DELETE FROM skill_files WHERE (organization_id, skill_id) = ($1, $2)")
            .bind(self.organization_id)
            .bind(id)
            .execute(&mut *db)
            .await?;
        self.insert_files(db, row.into(), package).await
    }

    pub(crate) async fn check_revision(
        self,
        db: &mut PgConnection,
        id: Uuid,
        expected: Option<i64>,
    ) -> Result<SkillSummary, Error> {
        let summary = self.find(db, SkillFilter::All, Lookup::Id(id)).await?;
        if expected.is_some_and(|expected| expected != summary.revision) {
            return Err(Error::Revision);
        }
        Ok(summary)
    }

    pub(crate) async fn delete(
        self,
        db: &mut PgConnection,
        id: Uuid,
        expected: Option<i64>,
    ) -> Result<(), Error> {
        self.check_revision(db, id, expected).await?;
        sqlx::query("DELETE FROM skills WHERE (organization_id, id) = ($1, $2)")
            .bind(self.organization_id)
            .bind(id)
            .execute(db)
            .await?;
        Ok(())
    }

    async fn insert_files(
        self,
        db: &mut PgConnection,
        summary: SkillSummary,
        package: Package,
    ) -> Result<SkillDetail, Error> {
        QueryBuilder::new(
            "INSERT INTO skill_files (organization_id, skill_id, path, content, byte_len, sha256) ",
        )
        .push_values(&package.files, |mut row, (path, file)| {
            row.push_bind(self.organization_id)
                .push_bind(summary.id)
                .push_bind(path)
                .push_bind(&file.content)
                .push_bind(i32::try_from(file.content.len()).expect("bounded Skill file"))
                .push_bind(&file.sha256);
        })
        .build()
        .execute(db)
        .await?;
        let files = package
            .files
            .into_iter()
            .map(|(path, file)| wire_file(path, file.content))
            .collect();
        Ok(SkillDetail { summary, files })
    }
}

fn file_count(package: &Package) -> i32 {
    i32::try_from(package.files.len()).expect("bounded Skill package")
}

fn mutation_error(error: sqlx::Error) -> Error {
    match error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::constraint)
    {
        Some("skills_organization_slugs" | "skills_workspace_slugs" | "skills_personal_slugs") => {
            Error::Exists
        }
        _ => Error::Database(error),
    }
}
