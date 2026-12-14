//! Text memory and its namespace-scoped transaction rules.

use owlspace_types::{
    dispatch::{MemoryAlwaysLoad, MemoryContextSummary, MemoryIndexEntry},
    memory::{MemoryFile, MemoryFileSummary},
};
use serde::Serialize;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_FILES: i64 = 500;
const MAX_BYTES: i64 = 8 * 1024 * 1024;
use crate::context_observations::{Kind, Observation, Version};

const FILE_COLUMNS: &str = "id, path, description, byte_len, revision, updated_at, content";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("Memory path must be a relative UTF-8 file path of at most 512 bytes")]
    Path,
    #[error("Memory content must be at most 262144 UTF-8 bytes and contain no NUL characters")]
    Content,
    #[error("Memory file not found")]
    NotFound,
    #[error("A Memory file already exists at that path")]
    Exists,
    #[error("Memory revision does not match")]
    Revision,
    #[error("Memory is limited to 500 files and 8388608 total bytes per scope")]
    Full,
    #[error("old_string cannot be empty")]
    EmptyEdit,
    #[error("old_string was not found; reread the file before editing")]
    NoMatch { revision: i64 },
    #[error("old_string occurs more than once; select a unique substring")]
    AmbiguousMatch { revision: i64 },
    #[error("Agents cannot modify Organization Memory")]
    Forbidden,
    #[error("Memory database operation failed")]
    Database(#[from] sqlx::Error),
}

#[derive(Clone, Copy)]
pub(crate) enum Owner {
    Organization,
    Workspace(Uuid),
    Personal(Uuid),
}

impl Owner {
    pub(crate) const fn scope(self) -> owlspace_types::memory::MemoryScope {
        use owlspace_types::memory::MemoryScope;
        match self {
            Self::Organization => MemoryScope::Organization,
            Self::Workspace(_) => MemoryScope::Workspace,
            Self::Personal(_) => MemoryScope::Personal,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Memory {
    pub organization_id: Uuid,
    pub owner: Owner,
}

#[derive(Clone, Copy)]
pub(crate) enum Writer {
    Human(Uuid),
    Agent(Uuid),
}

impl Writer {
    pub(crate) fn ids(self) -> (Option<Uuid>, Option<Uuid>) {
        match self {
            Self::Human(id) => (Some(id), None),
            Self::Agent(id) => (None, Some(id)),
        }
    }
}

pub(crate) enum Change<'a> {
    Put {
        content: &'a str,
        expected: Option<i64>,
    },
    Create(&'a str),
    Edit {
        old: &'a str,
        new: &'a str,
    },
    Append(&'a str),
    Move(&'a str),
    Delete(Option<i64>),
}

#[derive(sqlx::FromRow)]
struct Summary {
    path: String,
    description: String,
    byte_len: i32,
    revision: i64,
    updated_at: OffsetDateTime,
}

impl From<Summary> for MemoryFileSummary {
    fn from(row: Summary) -> Self {
        Self {
            path: row.path,
            description: row.description,
            byte_len: row.byte_len,
            revision: row.revision,
            updated_at: row.updated_at,
        }
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    #[sqlx(flatten)]
    summary: Summary,
    content: String,
}

impl From<Row> for MemoryFile {
    fn from(row: Row) -> Self {
        Self {
            summary: row.summary.into(),
            content: row.content,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Match {
    pub path: String,
    #[serde(skip)]
    pub version: Version,
    line_number: usize,
    line: String,
}

pub(crate) fn is_safe_relative_path(path: &str, max_bytes: usize) -> bool {
    path.len() <= max_bytes
        && !path.chars().any(|ch| ch == '\\' || ch.is_control())
        && !path.split('/').any(|part| matches!(part, "" | "." | ".."))
}

fn validate_path(path: &str) -> Result<(), Error> {
    if !is_safe_relative_path(path, 512) {
        return Err(Error::Path);
    }
    Ok(())
}

fn match_snippet(line: &str, lower_offset: usize, needle: &str) -> String {
    const WIDTH: usize = 512;
    // Case folding can change UTF-8 length (e.g. İ). Map the lowercased byte
    // offset back to a character index in the original line.
    let mut offset = 0;
    let start = line
        .chars()
        .take_while(|ch| {
            offset += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            offset <= lower_offset
        })
        .count();
    let padding = WIDTH.saturating_sub(needle.chars().count()) / 2;
    let window = start
        .saturating_sub(padding)
        .min(line.chars().count().saturating_sub(WIDTH));
    line.chars().skip(window).take(WIDTH).collect()
}

fn description(content: &str) -> String {
    content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim()
        .chars()
        .take(200)
        .collect()
}

impl Memory {
    /// Literal scope predicates let both partial indexes work with prepared plans.
    fn namespace(self, query: &mut QueryBuilder<Postgres>) {
        query
            .push(" WHERE organization_id = ")
            .push_bind(self.organization_id);
        match self.owner {
            Owner::Organization => {
                query.push(" AND scope = 'organization'");
            }
            Owner::Workspace(workspace) => {
                query
                    .push(" AND scope = 'workspace' AND workspace_id = ")
                    .push_bind(workspace);
            }
            Owner::Personal(account) => {
                query
                    .push(" AND scope = 'personal' AND owner_account_id = ")
                    .push_bind(account);
            }
        }
    }

    pub(crate) async fn list(self, db: &mut PgConnection) -> sqlx::Result<Vec<MemoryFileSummary>> {
        Ok(self.list_observed(db).await?.0)
    }

    pub(crate) async fn list_observed(
        self,
        db: &mut PgConnection,
    ) -> sqlx::Result<(Vec<MemoryFileSummary>, Vec<Observation>)> {
        #[derive(sqlx::FromRow)]
        struct Indexed {
            id: Uuid,
            #[sqlx(flatten)]
            summary: Summary,
        }
        let mut query = QueryBuilder::new(
            "SELECT id, path, description, byte_len, revision, updated_at FROM memory_files",
        );
        self.namespace(&mut query);
        let rows: Vec<Indexed> = query
            .push(" ORDER BY path COLLATE \"C\"")
            .build_query_as()
            .fetch_all(db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let observed = self.observation(
                    &row.summary.path,
                    Some(Version {
                        id: row.id,
                        revision: row.summary.revision,
                    }),
                );
                (row.summary.into(), observed)
            })
            .unzip())
    }

    async fn find(
        self,
        db: &mut PgConnection,
        path: &str,
        write: bool,
    ) -> sqlx::Result<Option<Row>> {
        let mut query = QueryBuilder::new("SELECT ");
        query.push(FILE_COLUMNS).push(" FROM memory_files");
        self.namespace(&mut query);
        query.push(" AND path = ").push_bind(path);
        if write {
            query.push(" FOR UPDATE");
        }
        query.build_query_as().fetch_optional(db).await
    }

    pub(crate) async fn read(self, db: &mut PgConnection, path: &str) -> Result<MemoryFile, Error> {
        self.read_observed(db, path).await?.0.ok_or(Error::NotFound)
    }

    pub(crate) fn observation(self, path: &str, version: Option<Version>) -> Observation {
        Observation {
            kind: Kind::Memory,
            scope: self.owner.scope(),
            key: path.to_owned(),
            version,
        }
    }

    pub(crate) async fn read_observed(
        self,
        db: &mut PgConnection,
        path: &str,
    ) -> Result<(Option<MemoryFile>, Observation), Error> {
        validate_path(path)?;
        let row = self.find(db, path, false).await?;
        let observation = self.observation(
            path,
            row.as_ref().map(|row| Version {
                id: row.id,
                revision: row.summary.revision,
            }),
        );
        Ok((row.map(Into::into), observation))
    }

    pub(crate) async fn observe(
        self,
        db: &mut PgConnection,
        path: &str,
    ) -> Result<Observation, Error> {
        validate_path(path)?;
        let mut query = QueryBuilder::new("SELECT id, revision FROM memory_files");
        self.namespace(&mut query);
        let found: Option<(Uuid, i64)> = query
            .push(" AND path = ")
            .push_bind(path)
            .build_query_as()
            .fetch_optional(db)
            .await?;
        Ok(self.observation(path, found.map(|(id, revision)| Version { id, revision })))
    }

    pub(crate) async fn grep(
        self,
        db: &mut PgConnection,
        needle: &str,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<Match>, Error> {
        if !prefix.is_empty() {
            validate_path(prefix.strip_suffix('/').unwrap_or(prefix))?;
        }
        if needle.contains('\0') {
            return Ok(Vec::new());
        }
        let needle = needle.to_lowercase();
        let mut query = QueryBuilder::new("SELECT path, content, id, revision FROM memory_files");
        self.namespace(&mut query);
        // SQL lowercasing is only a safe filter for ASCII files; keep Rust's
        // Unicode line matching independent of the database's collation.
        let files: Vec<(String, String, Uuid, i64)> = query.push(" AND starts_with(path, ").push_bind(prefix)
            .push(") AND (strpos(lower(content COLLATE \"C\"), lower(").push_bind(&needle)
            .push(" COLLATE \"C\")) > 0 OR octet_length(content) <> char_length(content)) ORDER BY path COLLATE \"C\"")
            .build_query_as().fetch_all(db).await?;
        let mut matches = Vec::new();
        for (path, content, id, revision) in files {
            for (index, line) in content.lines().enumerate() {
                if let Some(offset) = line.to_lowercase().find(&needle) {
                    matches.push(Match {
                        path: path.clone(),
                        version: Version { id, revision },
                        line_number: index + 1,
                        line: match_snippet(line, offset, &needle),
                    });
                    if matches.len() == limit {
                        return Ok(matches);
                    }
                }
            }
        }
        Ok(matches)
    }

    pub(crate) async fn project(
        self,
        db: &mut PgConnection,
    ) -> sqlx::Result<(Option<MemoryContextSummary>, Vec<Observation>)> {
        let mut query = QueryBuilder::new("SELECT id, revision, path, description,
            CASE WHEN path = 'MEMORY.md' THEN left(content, 16385) END, byte_len > 16384 FROM memory_files");
        self.namespace(&mut query);
        let files: Vec<(Uuid, i64, String, String, Option<String>, bool)> = query
            .push(" ORDER BY (path = 'MEMORY.md') DESC, path COLLATE \"C\" LIMIT 101")
            .build_query_as()
            .fetch_all(db)
            .await?;
        let mut always_load = None;
        let mut index = Vec::new();
        let mut observations = Vec::new();
        for (id, revision, path, description, content, truncated) in files {
            let observation = self.observation(&path, Some(Version { id, revision }));
            if let Some(mut content) = content {
                content.truncate(content.floor_char_boundary(16384));
                always_load = Some(MemoryAlwaysLoad { content, truncated });
                observations.push(observation);
            } else if index.len() < 100 {
                index.push(MemoryIndexEntry { path, description });
                observations.push(observation);
            }
        }
        Ok((
            (always_load.is_some() || !index.is_empty())
                .then_some(MemoryContextSummary { always_load, index }),
            observations,
        ))
    }

    fn check_writer(self, writer: Writer) -> Result<(), Error> {
        if matches!(
            (self.owner, writer),
            (Owner::Organization, Writer::Agent(_))
        ) {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    /// Caller holds the namespace write fence and has authorized this namespace.
    pub(crate) async fn change(
        self,
        db: &mut PgConnection,
        writer: Writer,
        path: &str,
        change: Change<'_>,
    ) -> Result<Option<MemoryFile>, Error> {
        self.check_writer(writer)?;
        validate_path(path)?;
        let existing = self.find(db, path, true).await?;
        let row = existing.as_ref();
        let revision = row.map(|file| file.summary.revision);
        let content = match change {
            Change::Put { content, expected } => {
                if expected.is_some() && revision != expected {
                    return Err(Error::Revision);
                }
                content.to_owned()
            }
            Change::Create(content) => {
                if row.is_some() {
                    return Err(Error::Exists);
                }
                content.to_owned()
            }
            Change::Edit { old, new } => {
                let file = row.ok_or(Error::NotFound)?;
                let revision = file.summary.revision;
                if old.is_empty() {
                    return Err(Error::EmptyEdit);
                }
                let offset = file.content.find(old).ok_or(Error::NoMatch { revision })?;
                // Search from the next character so overlapping literal matches are ambiguous too.
                let next = offset + old.chars().next().expect("nonempty").len_utf8();
                if file.content[next..].contains(old) {
                    return Err(Error::AmbiguousMatch { revision });
                }
                let mut content = file.content.clone();
                content.replace_range(offset..offset + old.len(), new);
                content
            }
            Change::Append(addition) => {
                let mut content = existing
                    .as_ref()
                    .map_or_else(String::new, |file| file.content.clone());
                if !content.is_empty() && !content.ends_with('\n') && !addition.is_empty() {
                    content.push('\n');
                }
                content.push_str(addition);
                content
            }
            Change::Move(destination) => {
                validate_path(destination)?;
                row.ok_or(Error::NotFound)?;
                if self.find(db, destination, false).await?.is_some() {
                    return Err(Error::Exists);
                }
                let (account, agent) = writer.ids();
                let mut query = QueryBuilder::new("UPDATE memory_files SET path = ");
                query
                    .push_bind(destination)
                    .push(", revision = revision + 1, updated_by_account_id = ")
                    .push_bind(account)
                    .push(", updated_by_agent_id = ")
                    .push_bind(agent)
                    .push(", updated_at = clock_timestamp()");
                self.namespace(&mut query);
                let updated: Row = query
                    .push(" AND path = ")
                    .push_bind(path)
                    .push(" RETURNING ")
                    .push(FILE_COLUMNS)
                    .build_query_as()
                    .fetch_one(db)
                    .await?;
                return Ok(Some(updated.into()));
            }
            Change::Delete(expected) => {
                let revision = row.ok_or(Error::NotFound)?.summary.revision;
                if expected.is_some_and(|expected| revision != expected) {
                    return Err(Error::Revision);
                }
                let mut query = QueryBuilder::new("DELETE FROM memory_files");
                self.namespace(&mut query);
                query
                    .push(" AND path = ")
                    .push_bind(path)
                    .build()
                    .execute(db)
                    .await?;
                return Ok(None);
            }
        };
        self.store_content(
            db,
            writer,
            path,
            content,
            row.map(|file| file.summary.byte_len),
        )
        .await
        .map(Some)
    }

    async fn store_content(
        self,
        db: &mut PgConnection,
        writer: Writer,
        path: &str,
        content: String,
        old_len: Option<i32>,
    ) -> Result<MemoryFile, Error> {
        if content.len() > MAX_FILE_BYTES || content.contains('\0') {
            return Err(Error::Content);
        }
        let len = i32::try_from(content.len()).expect("bounded content");
        let old = old_len.unwrap_or(0);
        if old_len.is_none() || len > old {
            let mut query =
                QueryBuilder::new("SELECT count(*), COALESCE(sum(byte_len), 0) FROM memory_files");
            self.namespace(&mut query);
            let (files, bytes): (i64, i64) = query.build_query_as().fetch_one(&mut *db).await?;
            if (old_len.is_none() && files >= MAX_FILES) || bytes + i64::from(len - old) > MAX_BYTES
            {
                return Err(Error::Full);
            }
        }
        let description = description(&content);
        let (account, agent) = writer.ids();
        let updated: Row = if old_len.is_some() {
            let mut query = QueryBuilder::new("UPDATE memory_files SET content = ");
            query
                .push_bind(content)
                .push(", description = ")
                .push_bind(description)
                .push(", byte_len = ")
                .push_bind(len)
                .push(", revision = revision + 1, updated_by_account_id = ")
                .push_bind(account)
                .push(", updated_by_agent_id = ")
                .push_bind(agent)
                .push(", updated_at = clock_timestamp()");
            self.namespace(&mut query);
            query
                .push(" AND path = ")
                .push_bind(path)
                .push(" RETURNING ")
                .push(FILE_COLUMNS)
                .build_query_as()
                .fetch_one(db)
                .await?
        } else {
            let (scope, workspace, owner) = match self.owner {
                Owner::Organization => ("organization", None, None),
                Owner::Workspace(id) => ("workspace", Some(id), None),
                Owner::Personal(id) => ("personal", None, Some(id)),
            };
            sqlx::query_as("INSERT INTO memory_files (organization_id, workspace_id, scope, owner_account_id, id,
                 path, content, description, byte_len, updated_by_account_id, updated_by_agent_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 RETURNING id, path, description, byte_len, revision, updated_at, content")
                .bind(self.organization_id).bind(workspace).bind(scope).bind(owner).bind(Uuid::new_v4())
                .bind(path).bind(content).bind(description).bind(len).bind(account).bind(agent).fetch_one(db).await?
        };
        Ok(updated.into())
    }
}
