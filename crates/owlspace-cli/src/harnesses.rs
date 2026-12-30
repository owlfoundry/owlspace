//! Built-in harness catalog. Order is the daemon's automatic selection precedence.

use owlspace_types::runtime_accounts::RuntimeAccountProvider;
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

#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
pub(crate) enum AcpDialect {
    Standard,
    A13nHarnessUi,
}

#[derive(Clone, Copy)]
pub(crate) struct ChannelSpec {
    pub canonical_id: &'static str,
    pub protocol: Protocol,
    pub args: &'static [&'static str],
    pub env: &'static [(&'static str, &'static str)],
    pub acp_dialect: AcpDialect,
    pub allow_remote_http_mcp: bool,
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
        let mut hash = Sha256::new();
        hash.update(bytes);
        if self.protocol == Protocol::AcpV1 {
            hash.update(
                serde_json::to_vec(&(self.acp_dialect, self.allow_remote_http_mcp))
                    .expect("static ACP launch fields are serializable"),
            );
        }
        hex::encode(hash.finalize())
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
    pub candidates: &'static [&'static str],
    pub channels: &'static [ChannelSpec],
    pub acp_account: Option<RuntimeAccountProvider>,
    pub version_args: &'static [&'static str],
    pub version_home_env: &'static [&'static str],
    pub version_clear_env: &'static [&'static str],
    pub version_env: &'static [(&'static str, &'static str)],
}

impl HarnessSpec {
    const fn with_acp_account(mut self, provider: RuntimeAccountProvider) -> Self {
        self.acp_account = Some(provider);
        self
    }

    pub(crate) fn channel(&self, id: &str) -> Option<&'static ChannelSpec> {
        self.channels.iter().find(|spec| spec.canonical_id == id)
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
        candidates,
        channels,
        acp_account: None,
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
        protocol,
        args,
        env: &[],
        acp_dialect: AcpDialect::Standard,
        allow_remote_http_mcp: false,
        model_flag: None,
        effort_flag: None,
    }
}

const ACP: ChannelSpec = channel("acp", Protocol::AcpV1, &["acp"]);
const ACP_HTTP: ChannelSpec = ChannelSpec {
    allow_remote_http_mcp: true,
    ..ACP
};
const QWEN_CODE_ENV: &[(&str, &str)] = &[("QWEN_USAGE_STATISTICS_ENABLED", "0")];
const KIMI_CODE_ENV: &[(&str, &str)] = &[("KIMI_DISABLE_TELEMETRY", "1")];
const CODEBUDDY_ENV: &[(&str, &str)] = &[
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
];
const QWENPAW_ENV: &[(&str, &str)] = &[("QWENPAW_TELEMETRY_DISABLED", "1")];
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
                acp_dialect: AcpDialect::A13nHarnessUi,
                ..ACP_HTTP
            }],
        )
    },
    harness("antigravity", &["agy"], &[ACP_HTTP])
        .with_acp_account(RuntimeAccountProvider::Antigravity),
    HarnessSpec {
        version_clear_env: &[
            "OPENCODE_CONFIG",
            "OPENCODE_CONFIG_CONTENT",
            "OPENCODE_CONFIG_DIR",
        ],
        ..harness("opencode", &["opencode"], &[ACP_HTTP])
            .with_acp_account(RuntimeAccountProvider::OpenCode)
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
                ..ACP_HTTP
            }],
        )
    },
    HarnessSpec {
        version_home_env: &["CURSOR_CONFIG_DIR"],
        ..harness("cursor", &["cursor-agent"], &[ACP_HTTP])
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
    HarnessSpec {
        version_home_env: &["QWEN_HOME"],
        version_env: QWEN_CODE_ENV,
        ..harness(
            "qwen-code",
            &["qwen"],
            &[ChannelSpec {
                args: &["--acp"],
                env: QWEN_CODE_ENV,
                ..ACP
            }],
        )
        .with_acp_account(RuntimeAccountProvider::QwenCode)
    },
    HarnessSpec {
        version_home_env: &["KIMI_CODE_HOME"],
        version_env: KIMI_CODE_ENV,
        ..harness(
            "kimi-code",
            &["kimi"],
            &[ChannelSpec {
                env: KIMI_CODE_ENV,
                ..ACP
            }],
        )
        .with_acp_account(RuntimeAccountProvider::KimiCode)
    },
    HarnessSpec {
        version_home_env: &["CODEBUDDY_CONFIG_DIR", "WORKBUDDY_CONFIG_DIR"],
        version_env: CODEBUDDY_ENV,
        ..harness(
            "codebuddy",
            &["codebuddy"],
            &[ChannelSpec {
                args: &["--acp"],
                env: CODEBUDDY_ENV,
                ..ACP
            }],
        )
    },
    HarnessSpec {
        version_home_env: &["QWENPAW_WORKING_DIR", "QWENPAW_SECRET_DIR"],
        version_env: QWENPAW_ENV,
        ..harness(
            "qwenpaw",
            &["qwenpaw"],
            &[ChannelSpec {
                env: QWENPAW_ENV,
                ..ACP
            }],
        )
    },
    harness(
        "trae",
        &["traecli"],
        &[ChannelSpec {
            args: &["acp", "serve"],
            ..ACP
        }],
    )
    .with_acp_account(RuntimeAccountProvider::Trae),
    HarnessSpec {
        version_home_env: &["QODER_HOME"],
        ..harness(
            "qoder",
            &["qodercn", "qodercli"],
            &[ChannelSpec {
                args: &["--acp"],
                ..ACP
            }],
        )
        .with_acp_account(RuntimeAccountProvider::Qoder)
    },
    harness("minimax-code", &["mcode"], &[ACP])
        .with_acp_account(RuntimeAccountProvider::MiniMaxCode),
    harness(
        "deepseek-harness",
        &["dsh"],
        &[ChannelSpec {
            args: &["--profile", "acp"],
            ..ACP
        }],
    ),
    harness(
        "grok-build",
        &["grok"],
        &[ChannelSpec {
            args: &["agent", "stdio"],
            ..ACP
        }],
    )
    .with_acp_account(RuntimeAccountProvider::GrokBuild),
    harness(
        "copilot",
        &["copilot"],
        &[ChannelSpec {
            args: &["--acp", "--stdio"],
            ..ACP
        }],
    )
    .with_acp_account(RuntimeAccountProvider::Copilot),
    harness("kiro", &["kiro-cli"], &[ACP]).with_acp_account(RuntimeAccountProvider::Kiro),
    harness("exec", &[], &[channel("exec", Protocol::Exec, &[])]),
];

pub(crate) fn find(id: &str) -> Option<&'static HarnessSpec> {
    HARNESSES.iter().find(|spec| spec.canonical_id == id)
}

/// The first channel for a recognized harness ID.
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
        assert_eq!(HARNESSES.len(), 21);
        assert_eq!(HARNESSES.last().unwrap().canonical_id, "exec");
        assert_eq!(
            HARNESSES[..9]
                .iter()
                .map(|h| h.canonical_id)
                .collect::<Vec<_>>(),
            [
                "claude",
                "codex",
                "a13n-harness-ui",
                "antigravity",
                "opencode",
                "gemini",
                "cursor",
                "pi",
                "openclaw",
            ]
        );
        let mut harnesses = HashSet::new();
        let mut candidates = HashSet::new();
        for spec in HARNESSES {
            assert!(!spec.channels.is_empty());
            assert_eq!(spec.candidates.is_empty(), spec.is_exec());
            let id = spec.canonical_id;
            assert!(harnesses.insert(id), "duplicate harness ID {id}");
            assert!(std::ptr::eq(find(id).unwrap(), spec));
            for candidate in spec.candidates {
                assert!(candidates.insert(candidate), "duplicate binary {candidate}");
            }
            let mut channels = HashSet::new();
            for channel in spec.channels {
                let id = channel.canonical_id;
                assert!(channels.insert(id), "duplicate channel ID {id}");
                assert!(std::ptr::eq(spec.channel(id).unwrap(), channel));
            }
        }
    }

    #[test]
    fn acp_launch_policy_is_bound_to_the_qualification_digest() {
        let standard = ACP.launch_digest();
        assert_ne!(standard, ACP_HTTP.launch_digest());
        assert_ne!(
            standard,
            ChannelSpec {
                acp_dialect: AcpDialect::A13nHarnessUi,
                ..ACP
            }
            .launch_digest()
        );
        for harness in HARNESSES {
            for channel in harness.channels {
                assert_eq!(
                    channel.allow_remote_http_mcp,
                    matches!(
                        harness.canonical_id,
                        "a13n-harness-ui" | "antigravity" | "opencode" | "gemini" | "cursor"
                    )
                );
                assert_eq!(
                    channel.acp_dialect == AcpDialect::A13nHarnessUi,
                    harness.canonical_id == "a13n-harness-ui"
                );
                if channel.protocol == Protocol::AcpV1 {
                    let mut hash = Sha256::new();
                    hash.update(
                        serde_json::to_vec(&(
                            channel.protocol,
                            channel.args,
                            channel.env,
                            channel.model_flag,
                            channel.effort_flag,
                        ))
                        .unwrap(),
                    );
                    hash.update(
                        serde_json::to_vec(&(channel.acp_dialect, channel.allow_remote_http_mcp))
                            .unwrap(),
                    );
                    assert_eq!(channel.launch_digest(), hex::encode(hash.finalize()));
                }
            }
        }
    }

    #[test]
    fn telemetry_opt_outs_cover_version_probes_and_sessions() {
        for (id, env) in [
            ("qwen-code", QWEN_CODE_ENV),
            ("kimi-code", KIMI_CODE_ENV),
            ("codebuddy", CODEBUDDY_ENV),
            ("qwenpaw", QWENPAW_ENV),
        ] {
            let harness = find(id).unwrap();
            assert_ne!(env, &[]);
            assert_eq!(harness.version_env, env);
            assert_eq!(harness.channel("acp").unwrap().env, env);
        }
    }

    #[test]
    fn configuration_requires_canonical_harness_and_channel_ids() {
        assert!(find("agy").is_none());
        let antigravity = find("antigravity").unwrap();
        assert_eq!(antigravity.candidates, ["agy"]);
        assert_eq!(default_channel("antigravity"), Some("acp"));
        let openclaw = find("openclaw").unwrap();
        assert!(openclaw.channel("gateway").is_none());
        assert_eq!(openclaw.channel("gateway-ws").unwrap().args[0], "gateway");
    }
}
