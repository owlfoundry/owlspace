use owlspace_types::fleet::AgentRuntimeConfig;

use crate::state::integrations::IntegrationSelection;

use super::{
    RuntimeAdapter, acp::Acp, claude::Claude, codex::Codex, exec::Exec, native::Launch,
    openclaw::OpenClaw, pi::Pi,
};

type Adapter = Box<dyn RuntimeAdapter>;

fn flag(args: &mut Vec<String>, name: &str, value: Option<&str>) {
    if let Some(value) = value {
        args.push(format!("{name}={value}"));
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "literal command declarations for verified protocol entry points"
)]
pub(in crate::daemon) fn resolve(
    selection: &IntegrationSelection,
    config: &AgentRuntimeConfig,
) -> Option<Adapter> {
    let model = config.model.clone();
    let effort = config.reasoning_effort.clone();
    let (harness, channel, executable, launch_args, make): (_, _, _, &[_], fn(Launch) -> Adapter) =
        match (selection.harness.as_str(), selection.channel.as_str()) {
            ("exec", "exec") => return Some(Box::new(Exec(selection.exec.clone()?))),
            ("claude", "headless-stream") => (
                "claude",
                "headless-stream",
                "claude",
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
                |launch| Box::new(Claude(launch)),
            ),
            ("claude", "interactive-pty") => (
                "claude",
                "interactive-pty",
                "claude",
                &[
                    "--permission-mode=dontAsk",
                    "--disallowedTools=AskUserQuestion",
                    "--strict-mcp-config",
                    "--mcp-config={\"mcpServers\":{}}",
                ],
                |launch| Box::new(Claude(launch)),
            ),
            ("codex", "app-server") => (
                "codex",
                "app-server",
                "codex",
                &["app-server", "--listen", "stdio://"],
                |launch| Box::new(Codex(launch)),
            ),
            ("a13n-harness-ui", "acp") => (
                "a13n-harness-ui",
                "acp",
                "a13n-harness-ui",
                &["--no-update-check", "acp", "--unattended"],
                |launch| Box::new(Acp(launch)),
            ),
            ("agy" | "antigravity", "acp") => ("antigravity", "acp", "agy", &["acp"], |launch| {
                Box::new(Acp(launch))
            }),
            ("opencode", "acp") => ("opencode", "acp", "opencode", &["acp"], |launch| {
                Box::new(Acp(launch))
            }),
            ("gemini", "acp") => ("gemini", "acp", "gemini", &["--acp"], |launch| {
                Box::new(Acp(launch))
            }),
            ("cursor", "acp") => ("cursor", "acp", "cursor-agent", &["acp"], |launch| {
                Box::new(Acp(launch))
            }),
            ("pi", "rpc") => ("pi", "rpc", "pi", &["--mode", "rpc"], |launch| {
                Box::new(Pi(launch))
            }),
            ("openclaw", "gateway" | "gateway-ws") => (
                "openclaw",
                "gateway-ws",
                "openclaw",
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
                |launch| Box::new(OpenClaw(launch)),
            ),
            ("openclaw", "one-shot") if model.is_none() => (
                "openclaw",
                "one-shot",
                "openclaw",
                &["agent", "--local", "--json"],
                |launch| Box::new(OpenClaw(launch)),
            ),
            _ => return None,
        };
    let mut args = launch_args.iter().map(ToString::to_string).collect();
    match harness {
        "claude" => {
            flag(&mut args, "--model", model.as_deref());
            flag(&mut args, "--effort", effort.as_deref());
        }
        "pi" => flag(&mut args, "--model", model.as_deref()),
        _ => (),
    }
    Some(make(Launch {
        harness,
        channel,
        executable,
        args,
        model,
        effort,
    }))
}
