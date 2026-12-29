use std::{
    env,
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use owlspace_client::OwlSpaceClient;
use owlspace_types::dispatch::DeliveryOutcome;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{process, sync::mpsc, time};

use crate::{
    harnesses::ChannelSpec,
    state::{qualifications::Installation, skills::MaterializedSkills},
};

use super::{
    ActiveInvocation, Command, Event, PinnedTurn, SteerResult, StopEvidence, TurnInput,
    TurnOutcome, stdio::WRITE,
};

use super::toolchain::{self, Executable, executable};

pub(in crate::daemon) struct RemoteMcp {
    pub origin: String,
    pub credentials: crate::state::CredentialStore,
}

impl RemoteMcp {
    pub(super) async fn for_acp(
        &self,
        fence: &crate::daemon::ipc::DeliveryInputFetched,
    ) -> Option<Value> {
        let client = OwlSpaceClient::new(&self.origin).ok()?;
        let expected = format!("{}/api/mcp", self.origin.trim_end_matches('/'));
        let capabilities = time::timeout(Duration::from_secs(10), client.capabilities())
            .await
            .ok()?
            .ok()?;
        let url = capabilities.mcp_url.filter(|url| url == &expected)?;
        let secret = self
            .credentials
            .get(crate::state::CredentialIdentity::Agent {
                workspace_id: fence.workspace_id,
                agent_id: fence.agent_id,
            })
            .ok()?;
        // Never forward a machine credential or externally supplied URL.
        let secret = secret.expose();
        if !secret.starts_with("owls_agent_") {
            return None;
        }
        Some(json!({"type":"http","name":"owlspace","url":url,
            "headers":[{"name":"Authorization","value":format!("Bearer {secret}")}] }))
    }
}

pub(super) struct Launch {
    pub harness: &'static str,
    pub channel: &'static ChannelSpec,
    pub candidates: &'static [&'static str],
    pub installation: Option<Installation>,
    pub args: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub acp_config_options: std::collections::BTreeMap<String, String>,
    pub workspace_directory_mode: Option<owlspace_types::fleet::WorkspaceDirectoryMode>,
}

impl Launch {
    pub(super) fn identity(&self) -> Option<String> {
        Some(self.fingerprint(&self.resolve()?))
    }

    pub(super) fn program(&self) -> Option<PathBuf> {
        Some(self.resolve()?.entry)
    }

    fn resolve(&self) -> Option<Executable> {
        let entry = resolve_candidates(self.candidates)?;
        self.installation
            .as_ref()
            .is_none_or(|installation| {
                installation.matches_executable(&entry.canonical_exe, &entry.entry_dir)
            })
            .then_some(entry)
    }

    fn fingerprint(&self, program: &Executable) -> String {
        let path = &program.canonical_exe;
        let mut hash = Sha256::new();
        for field in [
            self.harness.as_bytes(),
            self.channel.canonical_id.as_bytes(),
            path.as_os_str().as_encoded_bytes(),
        ] {
            hash.update((field.len() as u64).to_le_bytes());
            hash.update(field);
        }
        if path.parent() != Some(program.entry_dir.as_path()) {
            let entry = program.entry_dir.as_os_str().as_encoded_bytes();
            hash.update(b"entry-dir");
            hash.update((entry.len() as u64).to_le_bytes());
            hash.update(entry);
        }
        // An in-place upgrade must invalidate pinned work even when PATH stays the same.
        if let Ok(metadata) = path.metadata() {
            hash.update(metadata.len().to_le_bytes());
            if let Ok(mtime) = metadata.modified() {
                hash.update(format!("{mtime:?}").as_bytes());
            }
        }
        hash.update((self.args.len() as u64).to_le_bytes());
        for field in self
            .args
            .iter()
            .map(String::as_str)
            .map(Some)
            .chain([self.model.as_deref(), self.effort.as_deref()])
        {
            hash.update([u8::from(field.is_some())]);
            if let Some(field) = field {
                hash.update((field.len() as u64).to_le_bytes());
                hash.update(field.as_bytes());
            }
        }
        if !self.acp_config_options.is_empty() {
            hash.update(b"acp-config-options");
            for (key, value) in &self.acp_config_options {
                for field in [key, value] {
                    hash.update((field.len() as u64).to_le_bytes());
                    hash.update(field.as_bytes());
                }
            }
        }
        if self.workspace_directory_mode
            == Some(owlspace_types::fleet::WorkspaceDirectoryMode::Isolated)
        {
            hash.update(b"isolated-workspace-directory");
        }
        if self.channel.has_acp_launch_override() {
            hash.update(self.channel.launch_digest().as_bytes());
        }
        hex::encode(hash.finalize())
    }

    pub(super) fn command(&self, turn: &PinnedTurn) -> io::Result<process::Command> {
        let program = self.resolve().ok_or(io::ErrorKind::NotFound)?;
        if self.fingerprint(&program) != turn.runtime_identity {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut command = process::Command::new(program.canonical_exe);
        command.args(&self.args).current_dir(&turn.cwd);
        scrub_with_home(&mut command, turn.state_root.as_deref());
        command.envs(self.channel.env.iter().copied());
        command.env("PATH", program.child_path);
        skill_env(&mut command, &turn.input.skills);
        Ok(command)
    }
}

pub(super) fn resolve_candidates(candidates: &[&str]) -> Option<Executable> {
    candidates.iter().find_map(executable)
}

pub(super) fn owlspace_key(key: &OsStr) -> bool {
    key.as_encoded_bytes()
        .get(..9)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"OWLSPACE_"))
}

pub(super) fn scrub(command: &mut process::Command) {
    for (key, _) in env::vars_os() {
        if owlspace_key(&key) {
            command.env_remove(key);
        }
    }
    let program = Path::new(command.as_std().get_program());
    let entry = program.is_absolute().then(|| program.parent()).flatten();
    if let Some(path) = toolchain::child_path(entry) {
        command.env("PATH", path);
    }
}

pub(super) fn scrub_with_home(command: &mut process::Command, state_root: Option<&Path>) {
    scrub(command);
    if let Some(root) = state_root {
        command.env("OWLSPACE_HOME", root);
    }
}

pub(super) const ORGANIZATION_SKILLS_ENV: &str = "OWLSPACE_ORGANIZATION_SKILLS_DIR";
pub(super) const WORKSPACE_SKILLS_ENV: &str = "OWLSPACE_WORKSPACE_SKILLS_DIR";
pub(super) const PERSONAL_SKILLS_ENV: &str = "OWLSPACE_PERSONAL_SKILLS_DIR";

pub(super) fn skill_env(command: &mut process::Command, skills: &MaterializedSkills) {
    for (key, dir) in skill_paths(skills) {
        if let Some(dir) = dir {
            command.env(key, dir);
        } else {
            command.env_remove(key);
        }
    }
}

pub(super) fn skill_paths(skills: &MaterializedSkills) -> [(&'static str, Option<&Path>); 3] {
    [
        (ORGANIZATION_SKILLS_ENV, skills.organization_dir.as_deref()),
        (WORKSPACE_SKILLS_ENV, skills.workspace_dir.as_deref()),
        (PERSONAL_SKILLS_ENV, skills.personal_dir.as_deref()),
    ]
}

impl TurnInput {
    pub(super) fn input_locator(&self) -> String {
        // The tool vector contains a validated profile alias and typed selectors;
        // all appended fields are typed fences. No work content or credentials.
        format!(
            "{} --non-interactive --json delivery input --delivery {} --attempt-generation {} --claim-generation {} --carrier-epoch {}",
            self.tool.join(" "),
            self.delivery_id,
            self.attempt_generation,
            self.claim_generation,
            self.carrier_epoch
        )
    }

    pub(super) fn prompt(&self) -> String {
        if self.tool.is_empty() {
            // Synthetic qualification carries no deployment scope or tool entry point.
            return format!(
                "{} Qualification input: {}",
                self.input["qualification"].as_str().unwrap_or_default(),
                self.input_id
            );
        }
        format!(
            "Handle this OwlSpace delivery. Use the scoped OwlSpace CLI for updates and never wait for interactive input. To reload delivery input or read omitted pages, run {} and add --cursor with omitted_after_seq for continuation.\n{}\n{}\n\n{}",
            self.input_locator(),
            self.channel_read_hint(),
            self.context_access(),
            serde_json::to_string(self).expect("serializable turn input")
        )
    }

    pub(super) fn channel_read_hint(&self) -> String {
        if self.input["kind"] != "channel" {
            return String::new();
        }
        let tool = self.tool.join(" ");
        let mut hint = format!(
            "Read the full body of a message reference or an off-page trigger with `{tool} --non-interactive --json --channel <channel_id> channel message <message-id> --expected-revision <revision>`. Use the reference's ID and revision."
        );
        let uuid = |value: &Value| value.as_str()?.parse::<uuid::Uuid>().ok();
        if let (Some(channel), Some(epoch)) = (
            uuid(&self.input["channel_id"]),
            self.input["thread_epoch"].as_i64(),
        ) {
            use std::fmt::Write as _;
            let reply = uuid(&self.input["trigger_ref"]["id"])
                .map_or_else(String::new, |id| format!(" --reply-to-message-id {id}"));
            let _ = write!(
                hint,
                "\nRead the claimed range and address the request. Send your answer to this conversation with `{tool} --non-interactive --json --channel {channel} channel send --expected-thread-epoch {epoch} --idempotency-key reply:{}{reply} --body '<answer>'`. Replace the placeholder, quote the body safely, and verify the returned message. Your final runtime text alone is not visible there. Reuse this key only for a retry of the same answer; stop on stale context.",
                self.delivery_id
            );
        }
        hint
    }

    pub(super) fn context_access(&self) -> String {
        let delivery = self.skill_delivery_id.unwrap_or(self.delivery_id);
        let tool = self.tool.join(" ");
        let mut hint = format!(
            "Use Skills from the supplied local roots, with packages under `.claude/skills/`. \
             For remote access use MCP `call_read_tool` with `skills.list_skills` and `skills.read_skill` and delivery ID {delivery}, \
             or run `{tool} --non-interactive --json skills list --delivery {delivery}` then \
             `{tool} --non-interactive --json skills read --delivery {delivery} --skill <skill-id>`."
        );
        if self.input["context"]["connectors"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
        {
            use std::fmt::Write as _;
            let workspace = self
                .tool
                .windows(2)
                .find(|pair| pair[0] == "--workspace")
                .map_or("<workspace_id>", |pair| pair[1].as_str());
            let _ = write!(
                hint,
                "\nDiscover Connector tools with MCP `discover_connector_tools` (`workspace_id: {workspace}`, `delivery_id: {delivery}`) or `{tool} --non-interactive --json connectors discover <query> --delivery {delivery}`. Describe a tool before calling it; inspect external state if execution is uncertain."
            );
        }
        hint
    }
}

pub(super) struct Driver {
    pub commands: mpsc::Receiver<Command>,
    pub events: mpsc::Sender<Event>,
}

impl Driver {
    pub(super) fn open(turn: &PinnedTurn) -> (ActiveInvocation, Self) {
        let (commands, rx) = mpsc::channel(4);
        let (tx, events) = mpsc::channel(8);
        (
            ActiveInvocation {
                invocation: turn.invocation.clone(),
                personal_skills_mounted: turn.input.skills.personal_dir.is_some(),
                commands,
                events,
            },
            Self {
                commands: rx,
                events: tx,
            },
        )
    }

    pub(super) fn adopt(&self, id: String) -> io::Result<()> {
        self.events
            .try_send(Event::Adopted {
                native_thread_id: id,
            })
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    pub(super) fn running(&self, input: &TurnInput, steer: bool) -> io::Result<()> {
        self.events
            .try_send(Event::Running {
                steer,
                confirmed_input: Some(input.input_id),
            })
            .map_err(|_| io::ErrorKind::BrokenPipe.into())
    }

    // This channel does not support live steer. Read and reject each command
    // that was never sent before waiting for an actual stop or owner exit.
    pub(super) async fn stop(&mut self) {
        while let Some(Command::Steer(_, reply)) = Command::recv(&mut self.commands).await {
            let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival);
        }
    }

    pub(super) async fn finish(self, outcome: TurnOutcome, stop: StopEvidence) {
        let _ = time::timeout(WRITE, self.events.send(Event::Finished { outcome, stop })).await;
    }
}

pub(super) fn explicit(success: bool) -> TurnOutcome {
    TurnOutcome::ExplicitResult {
        outcome: if success {
            DeliveryOutcome::Succeeded
        } else {
            DeliveryOutcome::Failed
        },
        summary: None,
    }
}

#[derive(Debug, thiserror::Error)]
#[error("runtime did not confirm the project root set")]
pub(super) struct MultiRootUnsupported;

impl MultiRootUnsupported {
    pub(super) fn error() -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, Self)
    }

    pub(super) fn matches(error: &io::Error) -> bool {
        error
            .get_ref()
            .is_some_and(<dyn std::error::Error + Send + Sync>::is::<Self>)
    }

    pub(super) const fn outcome() -> TurnOutcome {
        TurnOutcome::ExplicitResult {
            outcome: DeliveryOutcome::MultiRootUnsupported,
            summary: None,
        }
    }
}

pub(super) fn intervention(reason: &'static str) -> TurnOutcome {
    TurnOutcome::Intervention {
        reason: reason.to_owned(),
    }
}

pub(super) fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

pub(super) fn required_str(value: &Value) -> io::Result<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control))
        .ok_or_else(invalid)
}

pub(super) const STOP_GRACE: Duration = Duration::from_secs(10);
