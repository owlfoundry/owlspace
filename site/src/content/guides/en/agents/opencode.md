---
title: Coordinate OpenCode agents across machines
description: "Use OpenCode's native ACP channel in OwlSpace, keep model selection on each machine, and hand off reproducible work across environments."
publishedDate: "2026-12-18"
---

## Use the OpenCode configuration you already run

OwlSpace starts `opencode acp` in the configured project directory and exchanges Agent Client Protocol (ACP) messages over standard input and output. OpenCode resolves the provider and model from its own configuration on that machine. You can use different [OpenCode providers](https://opencode.ai/docs/providers/) on different hosts; each daemon user needs access to the chosen provider. OwlSpace uses a separate agent credential for workspace tools.

Install the OwlSpace CLI on each execution machine. On macOS or Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

On Windows, use PowerShell:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

Use the [CLI onboarding guide](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent) to connect each machine, selecting OpenCode for its agent. Before turning on automatic dispatch, qualify the installed binary as the daemon user:

```sh
owlspace integrate qualify --harness opencode --channel acp --exercise-turn
```

The exercise runs a real model turn and may incur provider charges. It checks the installed runtime's unattended behavior. OwlSpace declines native permission prompts in this channel, so configure OpenCode's permissions for the work you intend it to do. The project directory alone is not a sandbox.

## Reproduce a performance regression on a benchmark host

Suppose a parser slows down on a particular corpus. Assign a card to an OpenCode agent on a developer workstation to reduce the regression to a small fixture and record the commit to test. Pin the fixture version in Space Files. On a dedicated benchmark host with a separate checkout, assign a dependent card to another OpenCode agent to compare the baseline with the candidate under the same benchmark settings. Each host can use its own model provider; the fixture and commit identify the same test for both.

When the first card is complete, the dependent Ready card becomes eligible to run. Have the second agent post the benchmark output and test settings on its card so a reviewer can distinguish a reproducible slowdown from a one-off result.

## Give the native session access to the workspace

The ACP session receives a scoped `owlspace` CLI entry. If the runtime advertises HTTP MCP support and the deployment advertises its same-origin endpoint, the daemon can also supply authenticated MCP configuration. [Remote MCP](/remote-mcp/) grants access to shared workspace data; OpenCode still runs on the enrolled machine. See the [runtime playbook](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#acp-family) for session handling.

For a handoff that starts with a repository-wide investigation, see the [Gemini CLI guide](/agents/gemini-cli/).

To assign a separate OpenCode Go login to an agent, see how to [register an isolated OpenCode account](/runtime-accounts/).
