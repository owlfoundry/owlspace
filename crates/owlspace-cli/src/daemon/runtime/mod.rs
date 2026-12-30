use std::{io, path::PathBuf, sync::Arc, time::Duration};

use owlspace_types::{
    dispatch::{DeliveryFailureReason, DeliveryOutcome, DeliverySkillEntry},
    skills::SkillScope,
};
use serde::Serialize;

use crate::state::{InvocationRef, qualifications::Qualification, skills::MaterializedSkills};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

pub(super) mod accounts;
mod acp;
mod claude;
mod codex;
mod exec;
mod fetch;
mod native;
mod openclaw;
pub(super) mod options;
mod pi;
mod process;
#[cfg(test)]
mod protocol_tests;
mod pty;
pub(super) mod qualification;
mod registry;
mod rpc;
mod stdio;
mod supervisor;
pub(in crate::daemon) mod toolchain;
mod websocket;
#[cfg(all(test, unix))]
pub(super) use fetch::FetchNotice;
pub(super) use fetch::observed_fetch;
pub(super) use native::RemoteMcp;
#[cfg(windows)]
pub(super) use pty::helper as pty_helper;
pub(super) use registry::resolve;

pub(super) const FIRST_ACTIVITY_TIMEOUT: Duration = Duration::from_secs(300);
pub(super) const STEER_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const NATIVE_TURN_BYTES: usize = 512 * 1024;
// Native protocols wrap the serialized turn in a JSON string, escaping it again.
const NATIVE_INPUT_FRAME_BYTES: usize = 2 * NATIVE_TURN_BYTES + 32 * 1024;
const SETUP_TIMEOUT: Duration = Duration::from_secs(60);
const RESUME_TIMEOUT: Duration = Duration::from_secs(300);

fn setup_timeout(resuming: bool) -> Duration {
    if resuming {
        RESUME_TIMEOUT
    } else {
        SETUP_TIMEOUT
    }
}

#[derive(Clone, Serialize)]
pub(super) struct TurnInput {
    pub input_id: Uuid,
    pub delivery_id: Uuid,
    pub attempt_generation: i64,
    pub claim_generation: Uuid,
    pub carrier_epoch: i64,
    pub run_fence: Option<Uuid>,
    pub resume_thread: Option<String>,
    pub tool: Vec<String>,
    #[serde(skip_serializing_if = "MaterializedSkills::is_empty")]
    pub skills: MaterializedSkills,
    #[serde(skip)]
    pub skill_catalog: Arc<[DeliverySkillEntry]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_delivery_id: Option<Uuid>,
    pub input: serde_json::Value,
}

impl TurnInput {
    #[cfg(test)]
    pub(super) fn fixture(input: serde_json::Value) -> Self {
        Self {
            input_id: Uuid::new_v4(),
            delivery_id: Uuid::new_v4(),
            attempt_generation: 1,
            claim_generation: Uuid::new_v4(),
            carrier_epoch: 1,
            run_fence: None,
            resume_thread: None,
            tool: vec!["owlspace".into()],
            skills: MaterializedSkills::default(),
            skill_catalog: Arc::from([]),
            skill_delivery_id: None,
            input,
        }
    }

    pub fn has_personal_skills(&self) -> bool {
        self.skill_catalog
            .iter()
            .any(|skill| skill.scope == SkillScope::Personal)
    }
}

pub(super) struct PinnedTurn {
    pub invocation: InvocationRef,
    pub cwd: PathBuf,
    pub additional_dirs: Vec<PathBuf>,
    pub state_root: Option<PathBuf>,
    pub account: Option<crate::state::NativeAccount>,
    pub observed_usage: Option<accounts::observed::Sink>,
    pub session_options: Option<options::Sink>,
    pub runtime_identity: String,
    pub fetched: super::ipc::DeliveryInputFetched,
    pub remote_mcp: Option<RemoteMcp>,
    pub input: TurnInput,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SteerResult {
    Incorporated(Uuid),
    NotIncorporatedNoLateArrival,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StopEvidence {
    NotStarted,
    Quiescent,
    Unknown,
}

#[derive(Debug)]
pub(super) enum TurnOutcome {
    ExplicitResult {
        outcome: DeliveryOutcome,
        summary: Option<String>,
    },
    Interrupted,
    AcpFailure(DeliveryFailureReason),
    Intervention {
        reason: String,
    },
    Uncertain,
}

#[derive(Debug)]
pub(super) enum Event {
    Running {
        steer: bool,
        confirmed_input: Option<Uuid>,
    },
    Adopted {
        native_thread_id: String,
    },
    Finished {
        outcome: TurnOutcome,
        stop: StopEvidence,
    },
}

pub(super) enum Command {
    Steer(Box<TurnInput>, oneshot::Sender<SteerResult>),
    Stop(Option<oneshot::Sender<()>>),
}

impl Command {
    // A stop can be queued while the driver is already cleaning up a natural terminal result.
    async fn recv(commands: &mut mpsc::Receiver<Self>) -> Option<Self> {
        let mut command = commands.recv().await?;
        if let Self::Stop(reply) = &mut command
            && let Some(reply) = reply.take()
        {
            let _ = reply.send(());
        }
        Some(command)
    }
}

pub(super) struct ActiveInvocation {
    pub invocation: InvocationRef,
    pub personal_skills_mounted: bool,
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MultiRootSupport {
    Unsupported,
    NewOnly,
    Resume,
}

pub(super) trait RuntimeAdapter: Send + Sync {
    /// Return the identity of the available, locally configured runtime.
    fn probe(&self) -> Option<String>;

    fn shared_account_program(
        &self,
    ) -> Option<(
        owlspace_types::runtime_accounts::RuntimeAccountProvider,
        PathBuf,
    )> {
        None
    }

    fn codex_account_program(&self) -> Option<PathBuf> {
        None
    }
    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation>;
    fn reconcile(&self, invocation: &InvocationRef, input_id: Uuid) -> SteerResult;

    fn turn_input_budget(&self) -> usize {
        NATIVE_TURN_BYTES
    }

    fn allows_resume(&self) -> bool {
        true
    }

    fn multi_root_support(&self) -> MultiRootSupport {
        MultiRootSupport::Unsupported
    }

    fn allows_steer(&self) -> bool {
        true
    }
}

pub(super) fn with_capability_evidence(
    adapter: Box<dyn RuntimeAdapter>,
    evidence: Option<&Qualification>,
) -> Box<dyn RuntimeAdapter> {
    Box::new(CapabilityLimited {
        adapter,
        native_resume: evidence.is_some_and(|proof| proof.native_resume),
        live_steer: evidence.is_some_and(|proof| proof.live_steer),
    })
}

struct CapabilityLimited {
    adapter: Box<dyn RuntimeAdapter>,
    native_resume: bool,
    live_steer: bool,
}

impl RuntimeAdapter for CapabilityLimited {
    fn probe(&self) -> Option<String> {
        self.adapter.probe()
    }

    fn shared_account_program(
        &self,
    ) -> Option<(
        owlspace_types::runtime_accounts::RuntimeAccountProvider,
        PathBuf,
    )> {
        self.adapter.shared_account_program()
    }

    fn codex_account_program(&self) -> Option<PathBuf> {
        self.adapter.codex_account_program()
    }

    fn turn_input_budget(&self) -> usize {
        self.adapter.turn_input_budget()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        self.adapter.start(turn)
    }

    fn reconcile(&self, invocation: &InvocationRef, input_id: Uuid) -> SteerResult {
        self.adapter.reconcile(invocation, input_id)
    }

    fn allows_resume(&self) -> bool {
        self.native_resume && self.adapter.allows_resume()
    }

    fn multi_root_support(&self) -> MultiRootSupport {
        self.adapter.multi_root_support()
    }

    fn allows_steer(&self) -> bool {
        self.live_steer && self.adapter.allows_steer()
    }
}
