use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use reqwest::Url;
use rusqlite::{Connection, OpenFlags, config::DbConfig};

use super::open_regular;

const DEADLINE: Duration = Duration::from_millis(450);
const BUSY_TIMEOUT: Duration = Duration::from_millis(200);

#[derive(Clone, Copy)]
pub(super) enum Database {
    Codex,
    AntigravityCli,
    AntigravityDesktop,
    OpenCode,
}

impl Database {
    fn relative_path(self) -> &'static str {
        match self {
            Self::Codex => ".codex/state_5.sqlite",
            Self::AntigravityCli => ".gemini/antigravity-cli/conversation_summaries.db",
            Self::AntigravityDesktop => ".gemini/antigravity/conversation_summaries.db",
            Self::OpenCode => "opencode/opencode.db",
        }
    }

    pub(super) fn read<T>(self, root: &Path, read: impl FnOnce(&Reader<'_>) -> T) -> Option<T> {
        read_local(&root.join(self.relative_path()), read)
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut sidecar = path.as_os_str().to_owned();
    sidecar.push(suffix);
    PathBuf::from(sidecar)
}

fn has_hot_journal(path: &Path) -> bool {
    let journal = sidecar(path, "-journal");
    if fs::symlink_metadata(&journal).is_err_and(|err| err.kind() == io::ErrorKind::NotFound) {
        return false;
    }
    let Some(mut file) = open_regular(&journal) else {
        return true;
    };
    let mut magic = [0; 8];
    match file.read(&mut magic) {
        Ok(0) => false,
        Ok(8) => magic != [0; 8],
        _ => true,
    }
}

fn read_parameters(path: &Path) -> Option<&'static str> {
    let mut header = [0; 20];
    open_regular(path)?.read_exact(&mut header).ok()?;
    if &header[..16] != b"SQLite format 3\0" {
        return None;
    }
    let [wal, shm] = ["-wal", "-shm"].map(|suffix| sidecar(path, suffix));
    let absent = |p: &Path| {
        fs::symlink_metadata(p).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    match &header[18..20] {
        [2, 2] if open_regular(&wal).is_some() && open_regular(&shm).is_some() => {
            Some("mode=ro&readonly_shm=1")
        }
        [2, 2] if absent(&wal) && absent(&shm) && !has_hot_journal(path) => {
            // A clean checkpoint keeps the WAL header after removing both sidecars.
            Some("mode=ro&immutable=1")
        }
        [1, 1] if absent(&wal) && absent(&shm) && !has_hot_journal(path) => Some("mode=ro"),
        _ => None,
    }
}

fn read_local<T>(path: &Path, read: impl FnOnce(&Reader<'_>) -> T) -> Option<T> {
    let parameters = read_parameters(path)?;
    let mut uri = Url::from_file_path(path).ok()?;
    if uri.host_str().is_some() {
        return None;
    }
    uri.set_query(Some(parameters));
    let db = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    db.busy_timeout(BUSY_TIMEOUT).ok()?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)
        .ok()?;
    db.pragma_update(None, "query_only", true).ok()?;
    let deadline = Instant::now() + DEADLINE;
    let interrupt = db.get_interrupt_handle();
    let (complete, done) = mpsc::channel::<()>();
    // Interrupt a long prepare, join, or sort without adding the optional SQLite hook API.
    // Each query also checks the deadline before it starts.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("owlspace-project-db-budget".into())
            .spawn_scoped(scope, move || {
                if done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    interrupt.interrupt();
                }
            })
            .ok()?;
        let result = read(&Reader { db: &db, deadline });
        drop(complete);
        Some(result)
    })
}

pub(super) struct Reader<'a> {
    db: &'a Connection,
    deadline: Instant,
}

impl Reader<'_> {
    fn is_table(&self, table: &str) -> bool {
        Instant::now() < self.deadline
            && self
                .db
                .query_row(
                    "SELECT 1 FROM pragma_table_list(?1) WHERE schema='main' AND type='table'",
                    [table],
                    |_| Ok(()),
                )
                .is_ok()
    }

    pub(super) fn rows<T>(
        &self,
        tables: &[&str],
        sql: &str,
        limit: usize,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Vec<T> {
        if limit == 0
            || !tables.iter().all(|table| self.is_table(table))
            || Instant::now() >= self.deadline
        {
            return Vec::new();
        }
        let Ok(mut stmt) = self.db.prepare(sql) else {
            return Vec::new();
        };
        let Ok(sql_limit) = i64::try_from(limit) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([sql_limit], map) else {
            return Vec::new();
        };
        rows.take(limit)
            .take_while(|_| Instant::now() < self.deadline)
            .filter_map(Result::ok)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(path: &Path) -> Option<Vec<String>> {
        read_local(path, |db| {
            db.rows(
                &["projects"],
                "SELECT path FROM projects LIMIT ?1",
                20,
                |r| r.get(0),
            )
        })
    }

    #[test]
    fn fixed_read_only_flags_read_live_wal_and_refuse_missing_shm() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        #[cfg(not(windows))]
        let path = root.join("live wal #?%.sqlite");
        #[cfg(windows)]
        let path = root.join("live wal #%25.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE projects(path TEXT); INSERT INTO projects VALUES ('from live WAL');").unwrap();
        assert_eq!(paths(&path).unwrap(), ["from live WAL"]);
        let copy = root.join("missing-shm.sqlite");
        fs::copy(&path, &copy).unwrap();
        fs::copy(sidecar(&path, "-wal"), sidecar(&copy, "-wal")).unwrap();
        assert!(paths(&copy).is_none());
        assert!(!sidecar(&copy, "-shm").exists());
    }

    #[test]
    fn closed_wal_database_reads_checkpointed_rows_without_creating_sidecars() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("closed-wal.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE projects(path TEXT); INSERT INTO projects VALUES ('checkpointed');").unwrap();
        drop(db);
        assert_eq!(&fs::read(&path).unwrap()[18..20], &[2, 2]);
        let assert_no_sidecars = || {
            assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        };
        assert_no_sidecars();
        assert_eq!(paths(&path).unwrap(), ["checkpointed"]);
        assert_no_sidecars();
    }

    #[test]
    fn rollback_database_skips_busy_or_hot_journal_without_writing() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("rollback.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE projects(path TEXT); INSERT INTO projects VALUES ('rollback');",
        )
        .unwrap();
        assert_eq!(paths(&path).unwrap(), ["rollback"]);
        db.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let start = Instant::now();
        assert!(paths(&path).is_none_or(|rows| rows.is_empty()));
        assert!(start.elapsed() < Duration::from_secs(2));
        db.execute_batch("ROLLBACK;").unwrap();
        let journal = sidecar(&path, "-journal");
        let bytes = [1u8; 512];
        fs::write(&journal, bytes).unwrap();
        assert!(paths(&path).is_none());
        assert_eq!(fs::read(journal).unwrap(), bytes);
    }

    #[test]
    fn missing_db_and_views_do_not_become_discovery_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("state.sqlite");
        assert!(paths(&path).is_none());
        assert!(!path.try_exists().unwrap());
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE VIEW projects AS SELECT 'not a table' AS path;")
            .unwrap();
        assert_eq!(paths(&path).unwrap(), Vec::<PathBuf>::new());
    }
}
