use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use uuid::Uuid;

use super::{AuthError, Result};
use crate::files::{FileActor, FileError};

const WINDOW: Duration = Duration::from_mins(1);
const MAX_BUCKETS: usize = 16_384;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) enum Key {
    Source(Option<IpAddr>),
    Account(Uuid),
}

impl From<Uuid> for Key {
    fn from(account: Uuid) -> Self {
        Self::Account(account)
    }
}

#[derive(Default)]
pub(crate) struct Limiter(Mutex<Buckets>);

#[derive(Default)]
struct Buckets {
    entries: HashMap<(&'static str, Key), u16>,
    window_end: Option<Instant>,
    space_downloads: HashMap<(Option<Uuid>, Option<Uuid>), DownloadBudget>,
}

#[derive(Default)]
struct DownloadBudget {
    batches: u32,
    objects: u32,
    bytes: i64,
}

impl Limiter {
    pub(crate) fn space_download_batch(
        &self,
        actor: FileActor,
        objects: u32,
        bytes: i64,
    ) -> std::result::Result<(), FileError> {
        self.0
            .lock()
            .map_err(|_| AuthError::Internal)?
            .space_download(Instant::now(), actor, objects, bytes)
    }

    pub(crate) fn check(
        &self,
        operation: &'static str,
        key: impl Into<Key>,
        ceiling: u16,
    ) -> Result<()> {
        self.0.lock().map_err(|_| AuthError::Internal)?.check(
            Instant::now(),
            operation,
            key.into(),
            ceiling,
        )
    }
}

impl Buckets {
    fn open_window(&mut self, now: Instant) -> Instant {
        if let Some(end) = self.window_end
            && now < end
        {
            return end;
        }
        self.entries.clear();
        self.space_downloads.clear();
        let end = now + WINDOW;
        self.window_end = Some(end);
        end
    }

    fn space_download(
        &mut self,
        now: Instant,
        actor: FileActor,
        objects: u32,
        bytes: i64,
    ) -> std::result::Result<(), FileError> {
        let end = self.open_window(now);
        let retry = || FileError::DownloadBatchRateLimited {
            retry_after: (end.duration_since(now).as_millis().div_ceil(1000))
                .try_into()
                .unwrap_or(WINDOW.as_secs())
                .max(1),
        };
        let full = self.space_downloads.len() >= MAX_BUCKETS;
        let budget = match self.space_downloads.entry(actor.ids()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(_) if full => return Err(retry()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(DownloadBudget::default())
            }
        };
        if budget.batches >= 160
            || budget.objects + objects > 1024
            || budget.bytes.saturating_add(bytes) > 4 * 1024 * 1024 * 1024
        {
            return Err(retry());
        }
        budget.batches += 1;
        budget.objects += objects;
        budget.bytes += bytes;
        Ok(())
    }

    fn check(
        &mut self,
        now: Instant,
        operation: &'static str,
        key: Key,
        ceiling: u16,
    ) -> Result<()> {
        self.open_window(now);
        let full = self.entries.len() >= MAX_BUCKETS;
        let count = match self.entries.entry((operation, key)) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(_) if full => {
                return Err(AuthError::RateLimited);
            }
            std::collections::hash_map::Entry::Vacant(entry) => entry.insert(0),
        };
        if *count >= ceiling {
            return Err(AuthError::RateLimited);
        }
        *count += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Buckets, Key, MAX_BUCKETS, WINDOW};
    use crate::files::{FileActor, FileError};
    use std::{
        net::{IpAddr, Ipv4Addr},
        time::Instant,
    };
    use uuid::Uuid;

    #[test]
    fn buckets_are_isolated_by_source_and_operation() {
        let mut buckets = Buckets::default();
        let now = Instant::now();
        let some_peer = Key::Source(Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        let no_peer = Key::Source(None);
        assert!(buckets.check(now, "login", some_peer, 1).is_ok());
        assert!(buckets.check(now, "login", some_peer, 1).is_err());
        assert!(buckets.check(now, "login", no_peer, 1).is_ok());
        assert!(buckets.check(now, "signup", some_peer, 1).is_ok());
        assert!(buckets.check(now + WINDOW, "login", some_peer, 1).is_ok());
    }

    #[test]
    fn space_download_checks_objects_and_bytes_without_charging_the_chat_bucket() {
        let mut buckets = Buckets::default();
        let now = Instant::now();
        let id = Uuid::new_v4();
        let actor = FileActor::Account(id);
        for _ in 0..64 {
            buckets.space_download(now, actor, 16, 1).unwrap();
        }
        assert!(matches!(
            buckets.space_download(now, actor, 1, 1),
            Err(FileError::DownloadBatchRateLimited { retry_after: 60 })
        ));
        buckets.check(now, "file_download", id.into(), 120).unwrap();
        let agent = FileActor::Agent(id);
        buckets
            .space_download(now, agent, 1, 4 * 1024 * 1024 * 1024)
            .unwrap();
        assert!(buckets.space_download(now, agent, 1, 1).is_err());
        assert!(buckets.space_download(now + WINDOW, actor, 16, 1).is_ok());
    }

    #[test]
    fn bucket_storage_is_bounded_and_reclaimed_after_the_window() {
        let mut buckets = Buckets::default();
        let now = Instant::now();
        for ip in 0..u32::try_from(MAX_BUCKETS).unwrap() {
            let key = Key::Source(Some(IpAddr::V4(Ipv4Addr::from(ip))));
            assert!(buckets.check(now, "login", key, 2).is_ok());
        }
        let established = Key::Source(Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));
        assert!(buckets.check(now, "login", established, 2).is_ok());
        assert!(buckets.check(now, "login", Key::Source(None), 2).is_err());
        assert!(
            buckets
                .check(now + WINDOW, "login", Key::Source(None), 2)
                .is_ok()
        );
        assert_eq!(buckets.entries.len(), 1);
    }
}
