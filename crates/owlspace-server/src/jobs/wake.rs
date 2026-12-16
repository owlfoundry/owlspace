use std::{
    cell::Cell,
    future::pending,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    extract::{Request, State},
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::sleep,
};

use super::{JobRunner, RETRY_DELAY};

/// Core response header for the earliest affected durable deadline, in UTC RFC 3339.
pub const NEXT_WAKE_AT_HEADER: HeaderName = HeaderName::from_static("x-owlspace-next-wake-at");

/// Record a deadline on a Core or extension response **after** committing the mutation.
/// Multiple calls keep the earliest deadline. The Core router publishes the hint and wakes the
/// internal scheduler when enabled; external schedulers consume the header instead.
pub fn record_next_wake_at(response: &mut Response, deadline: OffsetDateTime) {
    let extensions = response.extensions_mut();
    let earlier = extensions
        .get::<WakeHint>()
        .map_or(deadline, |hint| hint.0.min(deadline));
    extensions.insert(WakeHint(earlier));
}

#[derive(Clone)]
struct WakeHint(OffsetDateTime);

tokio::task_local! {
    static COMMITTED_WAKE: Cell<Option<OffsetDateTime>>;
}

/// Report a deadline after committing a mutation within a Core request or MCP tool.
/// The enclosing operation propagates the earliest report even if it returns an error.
/// Work outside an active Core request or tool must return or publish its deadline directly.
pub fn record_committed_wake(deadline: OffsetDateTime) {
    let _ = COMMITTED_WAKE.try_with(|wake| {
        wake.set(Some(
            wake.get().map_or(deadline, |prior| prior.min(deadline)),
        ));
    });
}

pub(super) fn format_deadline(deadline: OffsetDateTime) -> Option<String> {
    deadline
        .checked_to_offset(UtcOffset::UTC)?
        .format(&Rfc3339)
        .ok()
}

// A spawned transport handler must establish its own task-local scope.
pub(crate) async fn collect_committed_wake<T>(
    work: impl std::future::Future<Output = T>,
) -> (T, Option<OffsetDateTime>) {
    COMMITTED_WAKE
        .scope(Cell::new(None), async {
            let result = work.await;
            (result, COMMITTED_WAKE.with(Cell::get))
        })
        .await
}

pub(crate) async fn publish_next_wake_at(
    State(wakes): State<Vec<WakeCoordinator>>,
    request: Request,
    next: Next,
) -> Response {
    let (mut response, committed) = collect_committed_wake(next.run(request)).await;
    if let Some(deadline) = committed {
        record_next_wake_at(&mut response, deadline);
    }
    if let Some(WakeHint(deadline)) = response.extensions_mut().remove() {
        if let Some(value) = format_deadline(deadline) {
            let value = HeaderValue::from_str(&value).expect("RFC 3339 is ASCII");
            response.headers_mut().insert(NEXT_WAKE_AT_HEADER, value);
        } else {
            tracing::warn!("Core wake deadline is outside the RFC 3339 range");
        }
        for wake in wakes {
            wake.arm_earlier(deadline);
        }
    }
    response
}

/// A process-local alarm shared by mutation responses, maintenance, and the due loop.
#[derive(Clone, Default)]
pub struct WakeCoordinator(Arc<PendingWake>);

#[derive(Default)]
struct PendingWake {
    immediate_only: bool,
    deadline: Mutex<Option<OffsetDateTime>>,
    notify: Notify,
}

impl WakeCoordinator {
    pub(crate) fn immediate_only() -> Self {
        Self(Arc::new(PendingWake {
            immediate_only: true,
            ..PendingWake::default()
        }))
    }

    /// Arm a deadline if there is no pending deadline or this deadline is earlier.
    ///
    /// # Panics
    /// Panics if the internal deadline lock is poisoned.
    pub fn arm_earlier(&self, deadline: OffsetDateTime) {
        if self.0.immediate_only && deadline > OffsetDateTime::now_utc() {
            return;
        }
        let mut pending = self.0.deadline.lock().expect("wake deadline lock");
        if pending.is_none_or(|current| deadline < current) {
            *pending = Some(deadline);
            self.0.notify.notify_one();
        }
    }

    pub(crate) async fn wait_for_tick(
        &self,
        max_wait: Option<Duration>,
        shutdown: &mut watch::Receiver<()>,
    ) -> bool {
        let cap = sleep_if_set(max_wait);
        tokio::pin!(cap);
        while matches!(shutdown.has_changed(), Ok(false)) {
            let now = OffsetDateTime::now_utc();
            let deadline = {
                let mut pending = self.0.deadline.lock().expect("wake deadline lock");
                if let Some(deadline) = *pending
                    && deadline <= now
                {
                    // Consume only the alarm that starts this tick, before entering the runner.
                    *pending = None;
                    drop(pending);
                    tracing::debug!(
                        scheduler_wake_lag_seconds = (now - deadline).as_seconds_f64(),
                        "Core due alarm consumed"
                    );
                    return true;
                }
                *pending
            };
            let delay = deadline.map(|deadline| (deadline - now).unsigned_abs());
            tokio::select! {
                biased;
                _ = shutdown.changed() => return false,
                () = &mut cap => return true,
                () = self.0.notify.notified() => {},
                () = sleep_if_set(delay) => {},
            }
        }
        false
    }
}

async fn sleep_if_set(duration: Option<Duration>) {
    if let Some(duration) = duration {
        sleep(duration).await;
    } else {
        pending::<()>().await;
    }
}

/// In-process timer ownership for a Core or combined server configured for internal scheduling.
pub struct Scheduler {
    runner: JobRunner,
    wake: WakeCoordinator,
    max_wait: Option<Duration>,
    maintenance_interval: Option<Duration>,
}

impl Scheduler {
    pub(crate) fn new(
        runner: JobRunner,
        wake: WakeCoordinator,
        max_wait: Option<Duration>,
        maintenance_interval: Option<Duration>,
    ) -> Self {
        Self {
            runner,
            wake,
            max_wait: max_wait.filter(|duration| !duration.is_zero()),
            maintenance_interval: maintenance_interval.filter(|duration| !duration.is_zero()),
        }
    }

    /// Share the local alarm with a committed job producer outside HTTP.
    #[must_use]
    pub fn wake_coordinator(&self) -> WakeCoordinator {
        self.wake.clone()
    }

    /// Start the internal loops once. A send or drop on the shutdown channel stops new passes;
    /// await the returned task to drain in-flight work.
    #[must_use]
    pub fn spawn(self, shutdown: watch::Receiver<()>) -> JoinHandle<()> {
        tokio::spawn(async move {
            tokio::join!(
                self.due_loop(shutdown.clone()),
                self.maintenance_loop(shutdown)
            );
        })
    }

    async fn due_loop(&self, mut shutdown: watch::Receiver<()>) {
        while matches!(shutdown.has_changed(), Ok(false)) {
            let deadline = match self.runner.run_due_jobs(None).await {
                Ok(run) => run.next_wake_at,
                Err(error) => {
                    tracing::warn!(%error, "Core due job pass failed");
                    Some(OffsetDateTime::now_utc() + RETRY_DELAY)
                }
            };
            // A missing (or later) result must not overwrite a deadline armed during the pass.
            if let Some(deadline) = deadline {
                self.wake.arm_earlier(deadline);
            }
            if !self.wake.wait_for_tick(self.max_wait, &mut shutdown).await {
                break;
            }
        }
    }

    async fn maintenance_loop(&self, mut shutdown: watch::Receiver<()>) {
        let Some(interval) = self.maintenance_interval else {
            return;
        };
        loop {
            tokio::select! {
                biased;
                _ = shutdown.changed() => return,
                () = sleep(interval) => {},
            }
            match self
                .runner
                .maintenance_slice(super::MAX_BATCH_SIZE, interval)
                .await
            {
                Ok(run) => {
                    if let Some(deadline) = run.next_wake_at {
                        self.wake.arm_earlier(deadline);
                    }
                }
                Err(error) => {
                    self.wake
                        .arm_earlier(OffsetDateTime::now_utc() + RETRY_DELAY);
                    if let Some(deadline) = error.maintenance_wake() {
                        self.wake.arm_earlier(deadline);
                    }
                    tracing::warn!(%error, "Core maintenance pass failed");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immediate_only_drain_preserves_hot_wakes_without_arming_future_deadlines() {
        let external = WakeCoordinator::immediate_only();
        let internal = WakeCoordinator::default();
        let now = OffsetDateTime::now_utc();
        let retry = now + time::Duration::seconds(5);
        for wake in [&external, &internal] {
            wake.arm_earlier(retry);
        }
        assert_eq!(*external.0.deadline.lock().unwrap(), None);
        assert_eq!(*internal.0.deadline.lock().unwrap(), Some(retry));
        external.arm_earlier(now);
        external.arm_earlier(retry);
        assert_eq!(*external.0.deadline.lock().unwrap(), Some(now));
    }
}
