use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

use uuid::Uuid;

use super::{AuthError, Result};

const WINDOW: Duration = Duration::from_mins(1);
const MAX_BUCKETS: usize = 16_384;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum Key {
    Source(Option<IpAddr>),
    Account(Uuid),
}

impl From<Uuid> for Key {
    fn from(account: Uuid) -> Self {
        Self::Account(account)
    }
}

#[derive(Default)]
pub(super) struct Limiter(Mutex<Buckets>);

#[derive(Default)]
struct Buckets {
    entries: HashMap<(&'static str, Key), u16>,
    window_end: Option<Instant>,
}

impl Limiter {
    pub(super) fn check(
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
    fn check(
        &mut self,
        now: Instant,
        operation: &'static str,
        key: Key,
        ceiling: u16,
    ) -> Result<()> {
        if self.window_end.is_none_or(|end| now >= end) {
            self.entries.clear();
            self.window_end = Some(now + WINDOW);
        }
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
    use std::{
        net::{IpAddr, Ipv4Addr},
        time::Instant,
    };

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
