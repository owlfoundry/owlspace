//! Text memory and its Workspace-scoped transaction rules.

use owlspace_types::{
    dispatch::{MemoryAlwaysLoad, MemoryContextSummary, MemoryIndexEntry},
    memory::{MemoryFile, MemoryFileSummary},
};
use serde::Serialize;
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::authority::WorkspaceScope;

const MAX_FILE_BYTES: usize = 65_536;
const MAX_FILES: i64 = 200;
const MAX_BYTES: i64 = 1_048_576;
const ALWAYS_LOAD: &str = "MEMORY.md";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("Memory path must be a relative UTF-8 file path of at most 256 bytes")]
    Path,
    #[error("Memory content must be at most 65536 UTF-8 bytes and contain no NUL characters")]
    Content,
    #[error("Memory file not found")]
    NotFound,
    #[error("A Memory file already exists at that path")]
    Exists,
    #[error("Memory revision does not match")]
    Revision,
    #[error("Memory is limited to 200 files and 1048576 total bytes per scope")]
    Full,
    #[error("old_string cannot be empty")]
    EmptyEdit,
    #[error("old_string was not found; reread the file before editing")]
    NoMatch { revision: i64 },
    #[error("old_string occurs more than once; select a unique substring")]
    AmbiguousMatch { revision: i64 },
    #[error("Memory database operation failed")]
    Database(#[from] sqlx::Error),
}

#[derive(Clone, Copy)]
pub(crate) enum Owner {
    Workspace,
    Personal(Uuid),
}

#[derive(Clone, Copy)]
pub(crate) struct Memory {
    pub scope: WorkspaceScope,
    pub owner: Owner,
}

#[derive(Clone, Copy)]
pub(crate) enum Writer {
    Human(Uuid),
    Agent(Uuid),
}

impl Writer {
    fn ids(self) -> (Option<Uuid>, Option<Uuid>) {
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
    Delete(i64),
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
    path: String,
    line_number: usize,
    line: String,
}

// All operations use the same authorized namespace selector. Writes additionally
// hold the Workspace lock before reading or changing any Memory rows.
macro_rules! query {
    ($self:expr, $query:ident, $before:literal, $after:literal) => {{
        let (scope, owner) = match $self.owner {
            Owner::Workspace => ("workspace", None),
            Owner::Personal(account) => ("personal", Some(account)),
        };
        sqlx::$query(concat!(
            $before,
            " WHERE (organization_id, workspace_id) = ($1, $2) AND scope = $3
              AND (owner_account_id = $4 OR ($4 IS NULL AND owner_account_id IS NULL)) ",
            $after
        ))
        .bind($self.scope.organization_id)
        .bind($self.scope.workspace_id)
        .bind(scope)
        .bind(owner)
    }};
}

fn validate_path(path: &str) -> Result<(), Error> {
    if path.len() > 256
        || path.chars().any(|ch| ch == '\\' || ch.is_control())
        || path
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
    {
        return Err(Error::Path);
    }
    Ok(())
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
    pub(crate) async fn list(self, db: &mut PgConnection) -> sqlx::Result<Vec<MemoryFileSummary>> {
        let rows: Vec<Summary> = query!(
            self,
            query_as,
            "SELECT path, description, byte_len, revision, updated_at FROM memory_files",
            "ORDER BY path COLLATE \"C\""
        )
        .fetch_all(db)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn find(
        self,
        db: &mut PgConnection,
        path: &str,
        write: bool,
    ) -> sqlx::Result<Option<Row>> {
        let stmt = if write {
            query!(
                self,
                query_as,
                "SELECT path, description, byte_len, revision, updated_at, content FROM memory_files",
                "AND path = $5 FOR UPDATE"
            )
        } else {
            query!(
                self,
                query_as,
                "SELECT path, description, byte_len, revision, updated_at, content FROM memory_files",
                "AND path = $5"
            )
        };
        stmt.bind(path).fetch_optional(db).await
    }

    pub(crate) async fn read(self, db: &mut PgConnection, path: &str) -> Result<MemoryFile, Error> {
        validate_path(path)?;
        self.find(db, path, false)
            .await?
            .map(Into::into)
            .ok_or(Error::NotFound)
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
        let files: Vec<(String, String)> = query!(
            self,
            query_as,
            "SELECT path, content FROM memory_files",
            "AND starts_with(path, $5) ORDER BY path COLLATE \"C\""
        )
        .bind(prefix)
        .fetch_all(db)
        .await?;
        let needle = needle.to_lowercase();
        let mut matches = Vec::new();
        for (path, content) in files {
            for (index, line) in content.lines().enumerate() {
                if line.to_lowercase().contains(&needle) {
                    matches.push(Match {
                        path: path.clone(),
                        line_number: index + 1,
                        line: line.chars().take(512).collect(),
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
    ) -> sqlx::Result<Option<MemoryContextSummary>> {
        let content: Option<String> = query!(
            self,
            query_scalar,
            "SELECT content FROM memory_files",
            "AND path = $5"
        )
        .bind(ALWAYS_LOAD)
        .fetch_optional(&mut *db)
        .await?;
        let always_load = content.map(|mut content| {
            let truncated = content.len() > 8192;
            content.truncate(content.floor_char_boundary(8192));
            MemoryAlwaysLoad { content, truncated }
        });
        let index: Vec<(String, String)> = query!(
            self,
            query_as,
            "SELECT path, description FROM memory_files",
            "AND path <> $5 ORDER BY path COLLATE \"C\" LIMIT 100"
        )
        .bind(ALWAYS_LOAD)
        .fetch_all(db)
        .await?;
        Ok(
            (always_load.is_some() || !index.is_empty()).then(|| MemoryContextSummary {
                always_load,
                index: index
                    .into_iter()
                    .map(|(path, description)| MemoryIndexEntry { path, description })
                    .collect(),
            }),
        )
    }

    /// Caller holds the Workspace write fence and has authorized this namespace.
    pub(crate) async fn change(
        self,
        db: &mut PgConnection,
        writer: Writer,
        path: &str,
        change: Change<'_>,
    ) -> Result<Option<MemoryFile>, Error> {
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
                let updated: Row = query!(self, query_as, "UPDATE memory_files SET path = $6, revision = revision + 1,
                     updated_by_account_id = $7, updated_by_agent_id = $8, updated_at = clock_timestamp()",
                     "AND path = $5 RETURNING path, description, byte_len, revision, updated_at, content")
                    .bind(path).bind(destination).bind(account).bind(agent).fetch_one(db).await?;
                return Ok(Some(updated.into()));
            }
            Change::Delete(expected) => {
                if row.ok_or(Error::NotFound)?.summary.revision != expected {
                    return Err(Error::Revision);
                }
                query!(self, query, "DELETE FROM memory_files", "AND path = $5")
                    .bind(path)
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
            let (files, bytes): (i64, i64) = query!(
                self,
                query_as,
                "SELECT count(*), COALESCE(sum(byte_len), 0) FROM memory_files",
                ""
            )
            .fetch_one(&mut *db)
            .await?;
            if (old_len.is_none() && files >= MAX_FILES) || bytes + i64::from(len - old) > MAX_BYTES
            {
                return Err(Error::Full);
            }
        }
        let description = description(&content);
        let (account, agent) = writer.ids();
        let updated: Row = if old_len.is_some() {
            query!(self, query_as, "UPDATE memory_files SET content = $6, description = $7, byte_len = $8, revision = revision + 1,
                 updated_by_account_id = $9, updated_by_agent_id = $10, updated_at = clock_timestamp()",
                 "AND path = $5 RETURNING path, description, byte_len, revision, updated_at, content")
                .bind(path).bind(content).bind(description).bind(len).bind(account).bind(agent).fetch_one(db).await?
        } else {
            let (scope, owner) = match self.owner {
                Owner::Workspace => ("workspace", None),
                Owner::Personal(id) => ("personal", Some(id)),
            };
            sqlx::query_as("INSERT INTO memory_files (organization_id, workspace_id, scope, owner_account_id, id,
                 path, content, description, byte_len, updated_by_account_id, updated_by_agent_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 RETURNING path, description, byte_len, revision, updated_at, content")
                .bind(self.scope.organization_id).bind(self.scope.workspace_id).bind(scope).bind(owner).bind(Uuid::new_v4())
                .bind(path).bind(content).bind(description).bind(len).bind(account).bind(agent).fetch_one(db).await?
        };
        Ok(updated.into())
    }
}

pub(crate) async fn personal_instructions(
    db: &mut PgConnection,
    scope: WorkspaceScope,
    account: Uuid,
) -> sqlx::Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT instructions FROM workspace_personal_instructions
         WHERE (organization_id, workspace_id, account_id) = ($1, $2, $3)",
    )
    .bind(scope.organization_id)
    .bind(scope.workspace_id)
    .bind(account)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}
