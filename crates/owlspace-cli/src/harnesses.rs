//! Built-in harness catalog. Order is the daemon's automatic selection precedence.

use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
pub(crate) enum Protocol {
    ClaudeStream,
    ClaudePty,
    CodexAppServer,
    AcpV1,
    PiRpc,
    OpenClawGatewayV3,
    OpenClawOneShot,
    Exec,
}

#[derive(Clone, Copy)]
pub(crate) struct ChannelSpec {
    pub canonical_id: &'static str,
    pub aliases: &'static [&'static str],
    pub protocol: Protocol,
    pub args: &'static [&'static str],
    pub env: &'static [(&'static str, &'static str)],
    pub model_flag: Option<&'static str>,
    pub effort_flag: Option<&'static str>,
}

impl ChannelSpec {
    pub(crate) fn launch_args(&self, model: Option<&str>, effort: Option<&str>) -> Vec<String> {
        let mut args: Vec<_> = self.args.iter().map(ToString::to_string).collect();
        for (flag, value) in [(self.model_flag, model), (self.effort_flag, effort)] {
            if let (Some(flag), Some(value)) = (flag, value) {
                args.push(format!("{flag}={value}"));
            }
        }
        args
    }

    pub(crate) fn launch_digest(&self) -> String {
        // Qualification exercises the default model and effort. Include the flag
        // definitions so changes to how overrides are passed invalidate evidence too.
        let bytes = serde_json::to_vec(&(
            self.protocol,
            self.args,
            self.env,
            self.model_flag,
            self.effort_flag,
        ))
        .expect("static launch fields are serializable");
        hex::encode(Sha256::digest(bytes))
    }

    pub(crate) fn qualification_blocker(&self) -> Option<&'static str> {
        match self.protocol {
            Protocol::OpenClawGatewayV3 | Protocol::OpenClawOneShot => {
                Some("openclaw_remote_writer_quiescence_unproven")
            }
            _ => None,
        }
    }
}

pub(crate) struct HarnessSpec {
    pub canonical_id: &'static str,
    pub aliases: &'static [&'static str],
    pub candidates: &'static [&'static str],
    pub channels: &'static [ChannelSpec],
    pub version_args: &'static [&'static str],
    pub version_home_env: &'static [&'static str],
    pub version_clear_env: &'static [&'static str],
    pub version_env: &'static [(&'static str, &'static str)],
}

impl HarnessSpec {
    pub(crate) fn channel(&self, id: &str) -> Option<&'static ChannelSpec> {
        self.channels
            .iter()
            .find(|spec| spec.canonical_id == id || spec.aliases.contains(&id))
    }

    pub(crate) fn is_exec(&self) -> bool {
        self.channels[0].protocol == Protocol::Exec
    }
}

const fn harness(
    canonical_id: &'static str,
    candidates: &'static [&'static str],
    channels: &'static [ChannelSpec],
) -> HarnessSpec {
    HarnessSpec {
        canonical_id,
        aliases: &[],
        candidates,
        channels,
        version_args: &["--version"],
        version_home_env: &[],
        version_clear_env: &[],
        version_env: &[],
    }
}

const fn channel(
    canonical_id: &'static str,
    protocol: Protocol,
    args: &'static [&'static str],
) -> ChannelSpec {
    ChannelSpec {
        canonical_id,
        aliases: &[],
        protocol,
        args,
        env: &[],
        model_flag: None,
        effort_flag: None,
    }
}

const ACP: ChannelSpec = channel("acp", Protocol::AcpV1, &["acp"]);
const OPENCLAW_ENV: &[(&str, &str)] = &[
    ("OPENCLAW_SKIP_CHANNELS", "1"),
    ("OPENCLAW_SKIP_CRON", "1"),
    ("OPENCLAW_SKIP_GMAIL_WATCHER", "1"),
    ("OPENCLAW_NO_RESPAWN", "1"),
];

pub(crate) static HARNESSES: &[HarnessSpec] = &[
    HarnessSpec {
        version_home_env: &["CLAUDE_CONFIG_DIR"],
        version_env: &[("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")],
        ..harness(
            "claude",
            &["claude"],
            &[
                ChannelSpec {
                    model_flag: Some("--model"),
                    effort_flag: Some("--effort"),
                    ..channel(
                        "headless-stream",
                        Protocol::ClaudeStream,
                        &[
                            "-p",
                            "--input-format",
                            "stream-json",
                            "--output-format",
                            "stream-json",
                            "--verbose",
                            "--permission-prompts",
                            "none",
                            "--permission-mode=dontAsk",
                            "--disallowedTools=AskUserQuestion",
                            "--strict-mcp-config",
                            "--mcp-config={\"mcpServers\":{}}",
                        ],
                    )
                },
                ChannelSpec {
                    model_flag: Some("--model"),
                    effort_flag: Some("--effort"),
                    ..channel(
                        "interactive-pty",
                        Protocol::ClaudePty,
                        &[
                            "--permission-mode=dontAsk",
                            "--disallowedTools=AskUserQuestion",
                            "--strict-mcp-config",
                            "--mcp-config={\"mcpServers\":{}}",
                        ],
                    )
                },
            ],
        )
    },
    HarnessSpec {
        version_home_env: &["CODEX_HOME"],
        ..harness(
            "codex",
            &["codex"],
            &[channel(
                "app-server",
                Protocol::CodexAppServer,
                &["app-server", "--listen", "stdio://"],
            )],
        )
    },
    HarnessSpec {
        version_home_env: &["A13N_HARNESS_UI_DATA_ROOT"],
        ..harness(
            "a13n-harness-ui",
            &["a13n-harness-ui"],
            &[ChannelSpec {
                args: &["--no-update-check", "acp", "--unattended"],
                ..ACP
            }],
        )
    },
    HarnessSpec {
        aliases: &["agy"],
        ..harness("antigravity", &["agy"], &[ACP])
    },
    HarnessSpec {
        version_clear_env: &[
            "OPENCODE_CONFIG",
            "OPENCODE_CONFIG_CONTENT",
            "OPENCODE_CONFIG_DIR",
        ],
        ..harness("opencode", &["opencode"], &[ACP])
    },
    HarnessSpec {
        version_home_env: &["GEMINI_CLI_HOME"],
        version_clear_env: &[
            "GEMINI_CLI_SYSTEM_SETTINGS_PATH",
            "GEMINI_CLI_TRUSTED_FOLDERS_PATH",
        ],
        version_env: &[("GEMINI_TELEMETRY_ENABLED", "false")],
        ..harness(
            "gemini",
            &["gemini"],
            &[ChannelSpec {
                args: &["--acp"],
                ..ACP
            }],
        )
    },
    HarnessSpec {
        version_home_env: &["CURSOR_CONFIG_DIR"],
        ..harness("cursor", &["cursor-agent"], &[ACP])
    },
    HarnessSpec {
        version_home_env: &["PI_CODING_AGENT_DIR"],
        ..harness(
            "pi",
            &["pi"],
            &[ChannelSpec {
                model_flag: Some("--model"),
                ..channel("rpc", Protocol::PiRpc, &["--mode", "rpc"])
            }],
        )
    },
    HarnessSpec {
        version_home_env: &["OPENCLAW_HOME", "OPENCLAW_STATE_DIR"],
        version_clear_env: &["OPENCLAW_CONFIG_PATH"],
        ..harness(
            "openclaw",
            &["openclaw"],
            &[
                ChannelSpec {
                    aliases: &["gateway"],
                    env: OPENCLAW_ENV,
                    ..channel(
                        "gateway-ws",
                        Protocol::OpenClawGatewayV3,
                        &[
                            "gateway",
                            "run",
                            "--bind",
                            "loopback",
                            "--auth",
                            "token",
                            "--tailscale",
                            "off",
                        ],
                    )
                },
                ChannelSpec {
                    env: OPENCLAW_ENV,
                    ..channel(
                        "one-shot",
                        Protocol::OpenClawOneShot,
                        &["agent", "--local", "--json"],
                    )
                },
            ],
        )
    },
    harness("exec", &[], &[channel("exec", Protocol::Exec, &[])]),
];

pub(crate) fn find(id: &str) -> Option<&'static HarnessSpec> {
    HARNESSES
        .iter()
        .find(|spec| spec.canonical_id == id || spec.aliases.contains(&id))
}

pub(crate) fn canonical_harness(id: &str) -> &str {
    find(id).map_or(id, |spec| spec.canonical_id)
}

/// The first channel for a recognized harness ID or legacy alias.
#[must_use]
pub fn default_channel(harness: &str) -> Option<&'static str> {
    Some(find(harness)?.channels.first()?.canonical_id)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn registry_keys_and_candidates_are_unique() {
        assert_eq!(HARNESSES.len(), 10);
        let mut harnesses = HashSet::new();
        let mut candidates = HashSet::new();
        for spec in HARNESSES {
            assert!(!spec.channels.is_empty());
            assert_eq!(spec.candidates.is_empty(), spec.is_exec());
            for id in std::iter::once(&spec.canonical_id).chain(spec.aliases) {
                assert!(harnesses.insert(id), "duplicate harness ID {id}");
                assert!(std::ptr::eq(find(id).unwrap(), spec));
            }
            for candidate in spec.candidates {
                assert!(candidates.insert(candidate), "duplicate binary {candidate}");
            }
            let mut channels = HashSet::new();
            for channel in spec.channels {
                for id in std::iter::once(&channel.canonical_id).chain(channel.aliases) {
                    assert!(channels.insert(id), "duplicate channel ID {id}");
                    assert!(std::ptr::eq(spec.channel(id).unwrap(), channel));
                }
            }
        }
    }

    #[test]
    fn preserves_harness_and_channel_aliases() {
        assert_eq!(canonical_harness("agy"), "antigravity");
        assert_eq!(default_channel("agy"), Some("acp"));
        assert_eq!(
            find("openclaw")
                .unwrap()
                .channel("gateway")
                .unwrap()
                .canonical_id,
            "gateway-ws"
        );
    }
}
