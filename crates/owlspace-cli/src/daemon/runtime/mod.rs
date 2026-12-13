use std::{io, path::PathBuf, time::Duration};

use owlspace_types::dispatch::DeliveryOutcome;
use serde::Serialize;

use crate::state::{InvocationRef, qualifications::Qualification};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

mod acp;
mod claude;
mod codex;
mod exec;
mod fetch;
mod native;
mod openclaw;
mod pi;
mod process;
#[cfg(test)]
mod protocol_tests;
mod pty;
pub(super) mod qualification;
mod registry;
mod rpc;
mod stdio;
mod websocket;
pub(super) use fetch::observed_fetch;
pub(super) use native::RemoteMcp;
#[cfg(windows)]
pub(super) use pty::helper as pty_helper;
pub(super) use registry::resolve;

pub(super) const FIRST_ACTIVITY_TIMEOUT: Duration = Duration::from_secs(120);
pub(super) const STEER_TIMEOUT: Duration = Duration::from_secs(15);
const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
const RESUME_TIMEOUT: Duration = Duration::from_secs(120);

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
    pub input: serde_json::Value,
}

pub(super) struct PinnedTurn {
    pub invocation: InvocationRef,
    pub cwd: PathBuf,
    pub state_root: Option<PathBuf>,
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
    Steer(TurnInput, oneshot::Sender<SteerResult>),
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
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
}

pub(super) trait RuntimeAdapter: Send + Sync {
    /// Return the identity of the available, locally configured runtime.
    fn probe(&self) -> Option<String>;
    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation>;
    fn reconcile(&self, invocation: &InvocationRef, input_id: Uuid) -> SteerResult;

    fn allows_resume(&self) -> bool {
        true
    }

    fn allows_steer(&self) -> bool {
        true
    }
}

pub(super) fn qualified(
    adapter: Box<dyn RuntimeAdapter>,
    capabilities: Qualification,
) -> Box<dyn RuntimeAdapter> {
    Box::new(Qualified {
        adapter,
        capabilities,
    })
}

struct Qualified {
    adapter: Box<dyn RuntimeAdapter>,
    capabilities: Qualification,
}

impl RuntimeAdapter for Qualified {
    fn probe(&self) -> Option<String> {
        self.adapter.probe()
    }

    fn start(&self, turn: PinnedTurn) -> io::Result<ActiveInvocation> {
        self.adapter.start(turn)
    }

    fn reconcile(&self, invocation: &InvocationRef, input_id: Uuid) -> SteerResult {
        self.adapter.reconcile(invocation, input_id)
    }

    fn allows_resume(&self) -> bool {
        self.capabilities.native_resume
    }

    fn allows_steer(&self) -> bool {
        self.capabilities.live_steer
    }
}
