use serde_json::{Value, json};

use crate::{Command, Scope, integrate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Output {
    Envelope,
    Plain,
    Enroll,
    Connect,
    Status,
}

impl Output {
    pub fn for_command(json: bool, tty: bool, command: Option<&Command>) -> Self {
        if json {
            return Self::Envelope;
        }
        if !tty {
            return Self::Plain;
        }
        match command {
            Some(Command::Enroll(_)) => Self::Enroll,
            Some(Command::Integrate(integrate::Command::Connect(_))) => Self::Connect,
            Some(Command::Status) => Self::Status,
            _ => Self::Plain,
        }
    }

    pub fn stdout(
        self,
        scope: &Scope,
        exit: u8,
        reasons: &[&str],
        next: Option<&str>,
        data: &Value,
        agent: Option<&str>,
    ) -> Option<String> {
        if self == Self::Envelope {
            let disposition = match exit {
                0 => "completed",
                2 => "invalid_input",
                3 => "blocked",
                4 => "unknown_commit",
                _ => "failed",
            };
            return Some(json!({"schema_version": 1, "scope": scope, "disposition": disposition, "reason_codes": reasons, "next_action": next, "data": data}).to_string());
        }
        if exit != 0 {
            return None;
        }
        let alias = scope.profile.as_deref();
        let status = alias.map_or_else(
            || "owlspace status".to_owned(),
            |alias| format!("owlspace status --profile {alias}"),
        );
        let profile = alias.unwrap_or("none");
        Some(match self {
            Self::Enroll if data["discarded_pending"] == true => {
                format!(
                    "Pending enrollment discarded.\nProfile: {profile}\nNext: owlspace enroll --help"
                )
            }
            Self::Enroll => {
                let name = terminal_label(data["name"].as_str().unwrap_or("Local machine"));
                let (daemon, next) = reload_summary(data, &status);
                format!(
                    "Machine enrolled: {name}\nProfile: {profile}\nDaemon: {daemon}\nNext: {next}"
                )
            }
            Self::Connect => {
                let name = agent
                    .map(terminal_label)
                    .or_else(|| scope.agent_id.map(|id| id.to_string()))
                    .unwrap_or_else(|| "Registered agent".into());
                let harness = terminal_label(data["harness"].as_str().unwrap_or("unknown"));
                if data["dry_run"] == true {
                    format!(
                        "Agent connection plan: {name} ({harness})\nProfile: {profile}\nDaemon: unchanged\nNext: rerun owlspace integrate connect without --dry-run"
                    )
                } else {
                    let (daemon, next) = reload_summary(data, &status);
                    format!(
                        "Agent connected: {name} ({harness})\nProfile: {profile}\nDaemon: {daemon}\nNext: {next}"
                    )
                }
            }
            Self::Status => {
                let daemon = data["daemon"]["state"].as_str().unwrap_or("unknown");
                if data["profile"]["state"] == "missing" {
                    format!(
                        "No enrolled machine.\nProfile: {profile}\nDaemon: {}\nNext: owlspace enroll --help",
                        daemon.replace('_', " ")
                    )
                } else {
                    let name =
                        terminal_label(data["profile"]["name"].as_str().unwrap_or("Local machine"));
                    let carrier =
                        terminal_label(data["binding"]["carrier"].as_str().unwrap_or("unknown"))
                            .replace('_', " ");
                    let credential = if data["credential"]["available"] == true {
                        "available"
                    } else {
                        "unavailable"
                    };
                    let next = match daemon {
                        "running" => alias.map_or_else(|| "owlspace doctor".into(), |alias| format!("owlspace doctor --profile {alias}")),
                        _ => "owlspace daemon start (or owlspace daemon install to set up the service)".into(),
                    };
                    format!(
                        "Machine: {name}\nProfile: {profile}\nDaemon: {}\nConnection: {carrier}\nCredential: {credential}\nNext: {next}",
                        daemon.replace('_', " ")
                    )
                }
            }
            Self::Plain | Self::Envelope => format!("{data:#}"),
        })
    }
}

fn reload_summary<'a>(data: &Value, status: &'a str) -> (&'static str, &'a str) {
    match data["daemon_reload"].as_str() {
        Some("scheduled") => ("reload scheduled", status),
        Some("not_running") => (
            "not running",
            "owlspace daemon install (or owlspace daemon start if installed)",
        ),
        _ => ("reload pending", status),
    }
}

pub(super) fn terminal_label(label: &str) -> String {
    label.chars().filter(|ch| !ch.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cli;
    use clap::Parser;

    #[test]
    fn command_and_stdout_select_the_compatible_format() {
        let scope = Scope {
            profile: Some("studio".into()),
            ..Scope::default()
        };
        let data = json!({"name": "Studio", "daemon_reload": "scheduled"});
        for (args, expected) in [
            (&["enroll", "https://example.test"][..], Output::Enroll),
            (&["integrate", "connect"], Output::Connect),
            (&["status"], Output::Status),
            (&["doctor"], Output::Plain),
        ] {
            let cli = Cli::try_parse_from(std::iter::once("owlspace").chain(args.iter().copied()))
                .unwrap();
            let command = Some(&cli.command);
            assert_eq!(Output::for_command(false, true, command), expected);
            for tty in [true, false] {
                let output = Output::for_command(true, tty, command);
                let envelope = json!({"schema_version": 1, "scope": scope, "disposition": "completed", "reason_codes": [], "next_action": null, "data": data});
                assert_eq!(
                    output.stdout(&scope, 0, &[], None, &data, None),
                    Some(envelope.to_string())
                );
            }
            let pipe = Output::for_command(false, false, command);
            assert_eq!(
                pipe.stdout(&scope, 0, &[], None, &data, None),
                Some(format!("{data:#}"))
            );
            assert!(
                pipe.stdout(&scope, 4, &["unknown_commit"], None, &data, None)
                    .is_none()
            );
            assert!(
                expected
                    .stdout(&scope, 4, &["unknown_commit"], None, &data, None)
                    .is_none()
            );
        }
    }

    #[test]
    fn human_summaries_distinguish_missing_dry_run_and_activation() {
        let scope = Scope {
            profile: Some("studio".into()),
            ..Scope::default()
        };
        let render = |mode: Output, data: Value| {
            mode.stdout(&scope, 0, &[], None, &data, Some("Alice\n\u{1b}"))
                .unwrap()
        };
        assert_eq!(
            render(
                Output::Enroll,
                json!({"name":"Dev PC","daemon_reload":"scheduled"})
            ),
            "Machine enrolled: Dev PC\nProfile: studio\nDaemon: reload scheduled\nNext: owlspace status --profile studio"
        );
        assert!(
            render(Output::Enroll, json!({"discarded_pending": true}))
                .starts_with("Pending enrollment discarded.")
        );
        assert!(
            render(Output::Connect, json!({"dry_run":true, "harness":"codex"}))
                .starts_with("Agent connection plan: Alice (codex)")
        );
        assert!(
            render(Output::Connect, json!({"daemon_reload": "not_running"}))
                .contains("Daemon: not running\nNext: owlspace daemon install")
        );
        assert!(
            render(Output::Status, json!({"profile":{"state":"missing"}}))
                .starts_with("No enrolled machine.")
        );
        assert!(render(Output::Status, json!({"profile":{"name":"Dev PC"}, "daemon":{"state":"running"}, "binding":{"carrier":"streaming"}, "credential":{"available":true}})).contains("Connection: streaming\nCredential: available\nNext: owlspace doctor --profile studio"));
    }
}
