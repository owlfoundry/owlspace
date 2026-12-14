use super::{PreparedSkills, SkillSnapshot, skills::A13nRunSkills};
use std::{collections::BTreeMap, future::Future, pin::Pin, sync::Arc};

use owlspace_types::cloud_agents::{CloudAgentBinding, CloudProviderCatalog, CloudProviderKind};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    authority::WorkspaceScope,
    config::SecretValue,
    dispatch::{Availability, ExecutorFuture},
};

/// A decrypted connection snapshot for use outside database transactions.
pub struct DecryptedCloudConnection {
    pub organization_id: Uuid,
    pub machine_id: Uuid,
    pub provider_kind: CloudProviderKind,
    /// Preserve the configured path prefix when building provider endpoints.
    pub base_url: String,
    pub external_scope_id: Option<String>,
    pub api_key: SecretValue,
}

pub struct CloudBindingVerification<'a> {
    pub scope: WorkspaceScope,
    pub agent_id: Uuid,
    pub mcp_url: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloudDriverError {
    /// Inconclusive; the caller can retry the same operation key.
    Unavailable,
    /// Definitively rejected without creating remote work.
    Rejected,
    /// Recovery authoritatively found no remote side effect.
    Absent,
}

pub type CloudDriverFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, CloudDriverError>> + Send + 'a>>;
pub type CloudCatalog = CloudProviderCatalog;

#[derive(Clone, Copy, Default)]
pub struct CloudDriverCapabilities {
    pub requires_empty_context_first: bool,
    pub steer_mode: SteerMode,
    pub supports_cancel: bool,
}

#[derive(Clone, Copy, Default)]
pub enum SteerMode {
    #[default]
    Unsupported,
    Append,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmissionMode {
    StartOrRecover,
    RecoverOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteContextRef {
    Session(String),
    Thread(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextCreateAttempt {
    /// The first worker was durably authorized to call create.
    Fresh,
    /// A previous call may have reached the provider. Reconcile by key before creating.
    RecoverUncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnSubmitAttempt {
    /// The first worker was durably authorized to submit this turn.
    Fresh,
    /// A previous submit may have reached the provider. Reconcile by submission key.
    RecoverUncertain,
}

pub struct ContextCreateRequest<'a> {
    pub binding: &'a CloudAgentBinding,
    pub key: Uuid,
    pub mode: SubmissionMode,
    pub attempt_mode: ContextCreateAttempt,
    pub skills: &'a [Value],
}

pub struct CloudTurnSubmit<'a> {
    pub binding: &'a CloudAgentBinding,
    pub submission_key: &'a str,
    pub mode: SubmissionMode,
    pub attempt_mode: TurnSubmitAttempt,
    pub input: &'a Value,
    pub a13n_skill_override: Option<&'a A13nRunSkills>,
}

pub struct CloudSteerSubmit<'a> {
    pub submission_key: &'a str,
    pub input: &'a Value,
}

pub struct CloudSteerReceipt {
    pub entry_ref: String,
}

pub struct CloudSubmitReceipt {
    pub context_ref: RemoteContextRef,
    pub run_ref: Option<String>,
    pub entry_ref: Option<String>,
    pub state: RemoteRunState,
}

/// Identifies the exact invocation. A context can exist before its first invocation.
#[derive(Clone, Debug)]
pub struct RemoteRunHandle {
    pub context_ref: RemoteContextRef,
    pub run_ref: Option<String>,
    pub entry_ref: Option<String>,
}

pub struct RemoteRunObservation {
    pub state: RemoteRunState,
}

pub type PendingApprovals = Vec<String>;

pub enum RemoteRunState {
    Queued,
    Running,
    AwaitingApproval { pending_approvals: PendingApprovals },
    Intervention { reason: String },
    Completed { summary: Option<String> },
    Failed { reason: String },
    Cancelled,
}

pub struct ApprovalResumeReceipt {
    pub successor_run_ref: Option<String>,
}

pub enum StopDisposition {
    ConfirmedStopped,
    StopRequested,
    Unknown,
}

/// Provider catalog, binding verification, and the lifecycle of one exact invocation.
/// Send credentials only to the configured origin. Errors must not contain provider bodies.
pub trait CloudAgentDriver: Send + Sync + 'static {
    fn provider_kind(&self) -> CloudProviderKind;
    fn capabilities(&self) -> CloudDriverCapabilities;
    fn check_health<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
    ) -> ExecutorFuture<'a, Availability>;
    fn discover_catalog<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
    ) -> CloudDriverFuture<'a, CloudCatalog>;
    /// Verify the remote Agent's MCP identity; catalog membership alone is insufficient.
    fn verify_binding<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        binding: &'a CloudAgentBinding,
        expected: CloudBindingVerification<'a>,
    ) -> CloudDriverFuture<'a, ()>;
    /// Best-effort native attachments; delivery can proceed without them.
    fn prepare_skills<'a>(
        &'a self,
        _connection: &'a DecryptedCloudConnection,
        _binding: &'a CloudAgentBinding,
        _skills: &'a mut SkillSnapshot,
    ) -> CloudDriverFuture<'a, PreparedSkills> {
        Box::pin(async { Ok(PreparedSkills::None) })
    }
    /// Recover ambiguous creation by key. `RecoverOnly` must not create a context.
    fn create_context<'a>(
        &'a self,
        _connection: &'a DecryptedCloudConnection,
        _request: ContextCreateRequest<'a>,
    ) -> CloudDriverFuture<'a, RemoteContextRef> {
        Box::pin(async { Err(CloudDriverError::Rejected) })
    }
    /// Recover ambiguous submission by the immutable attempt key. `RecoverOnly` must not start work.
    fn submit_turn<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        context: Option<&'a RemoteContextRef>,
        request: CloudTurnSubmit<'a>,
    ) -> CloudDriverFuture<'a, CloudSubmitReceipt>;
    fn submit_steer<'a>(
        &'a self,
        _connection: &'a DecryptedCloudConnection,
        _context: &'a RemoteContextRef,
        _request: CloudSteerSubmit<'a>,
    ) -> CloudDriverFuture<'a, CloudSteerReceipt> {
        Box::pin(async { Err(CloudDriverError::Rejected) })
    }
    fn observe_run<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, RemoteRunObservation>;
    /// Repeating an approval for the same invocation and IDs must recover any successor.
    fn approve_pending<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
        pending: &'a PendingApprovals,
        mode: SubmissionMode,
    ) -> CloudDriverFuture<'a, ApprovalResumeReceipt>;
    fn request_stop<'a>(
        &'a self,
        connection: &'a DecryptedCloudConnection,
        run: &'a RemoteRunHandle,
    ) -> CloudDriverFuture<'a, StopDisposition>;
}

#[derive(Clone, Default)]
pub struct CloudDriverRegistry(BTreeMap<&'static str, Arc<dyn CloudAgentDriver>>);

impl CloudDriverRegistry {
    pub fn register(&mut self, driver: impl CloudAgentDriver) {
        self.0
            .insert(driver.provider_kind().as_str(), Arc::new(driver));
    }

    #[must_use]
    pub fn get(&self, kind: CloudProviderKind) -> Option<&dyn CloudAgentDriver> {
        self.0.get(kind.as_str()).map(AsRef::as_ref)
    }
}
