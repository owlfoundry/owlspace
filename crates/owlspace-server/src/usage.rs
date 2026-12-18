//! Best-effort delivery of usage facts after Core releases the governing transaction.

use std::{
    error::Error, future::Future, panic::AssertUnwindSafe, pin::Pin, sync::Arc, time::Duration,
};

use futures_util::FutureExt as _;
use owlspace_types::auth::QuotaExceeded;
use uuid::Uuid;

use crate::{authority::WorkspaceScope, files::FileNamespace};

/// The independent file ledgers used by Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoragePool {
    SpaceFiles,
    ChatFiles,
}

/// Durable delivery systems that reserve an attempt before contacting a receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageDelivery {
    Agent { generation: i64 },
    WebPush { token: Uuid },
    Webhook { token: Uuid },
}

/// Active resources counted by Core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageResource {
    Seat,
    Workspace,
    Machine,
    Agent,
}

/// Usage facts from successful commits or, for quota denials, completed rollbacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageEvent {
    StorageDelta {
        scope: FileNamespace,
        pool: StoragePool,
        used: i64,
        reserved: i64,
    },
    /// Bytes authorized by a newly issued download target (not bytes observed on the network).
    Egress {
        scope: FileNamespace,
        pool: StoragePool,
        bytes: i64,
    },
    Delivery {
        scope: WorkspaceScope,
        kind: UsageDelivery,
        delivery_id: Uuid,
    },
    ScheduleRun {
        scope: WorkspaceScope,
        run_id: Uuid,
    },
    TriggerRun {
        scope: WorkspaceScope,
        run_id: Uuid,
    },
    ResourceDelta {
        organization_id: Uuid,
        workspace_id: Option<Uuid>,
        resource: UsageResource,
        delta: i64,
    },
    QuotaRejected {
        organization_id: Uuid,
        workspace_id: Option<Uuid>,
        quota: QuotaExceeded,
    },
}

/// Result of a deployment sink recording a usage fact.
pub type UsageResult = Result<(), Box<dyn Error + Send + Sync>>;
/// Asynchronous sink operation. Core applies a bounded deadline and reports failures separately.
pub type UsageFuture<'a> = Pin<Box<dyn Future<Output = UsageResult> + Send + 'a>>;

/// A deployment-owned, best-effort consumer. Events are not a durable accounting ledger.
pub trait UsageSink: Send + Sync + 'static {
    fn record(&self, event: UsageEvent) -> UsageFuture<'_>;
}

#[derive(Clone, Default)]
pub(crate) struct UsageReporter(Option<Arc<dyn UsageSink>>);

impl UsageReporter {
    pub(crate) fn new(sink: impl UsageSink) -> Self {
        Self(Some(Arc::new(sink)))
    }

    pub(crate) fn enabled(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) async fn record(&self, event: UsageEvent) {
        let Some(sink) = &self.0 else { return };
        match tokio::time::timeout(
            Duration::from_secs(2),
            AssertUnwindSafe(async { sink.record(event).await }).catch_unwind(),
        )
        .await
        {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(_))) => tracing::warn!("usage sink rejected an event"),
            Ok(Err(_)) => tracing::warn!("usage sink panicked"),
            Err(_) => tracing::warn!("usage sink timed out"),
        }
    }
}
