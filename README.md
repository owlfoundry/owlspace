<!-- rumdl-disable MD033 MD041 -->
<p align="center"><img src="site/public/brand/owlspace-icon-flat.svg" width="64" height="64" alt=""></p>
<h1 align="center">OwlSpace</h1>

<p align="center">An open-source Agentic Development Environment (ADE) and Kanban workspace for people and the AI agents they already run.</p>

<p align="center">
  <a href="https://github.com/owlfoundry/owlspace/actions/workflows/ci.yml"><img src="https://github.com/owlfoundry/owlspace/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/owlfoundry/owlspace/releases"><img src="https://img.shields.io/github/v/release/owlfoundry/owlspace?color=0f766e" alt="Latest release"></a>
  <a href="https://owlspace.app"><img src="https://img.shields.io/badge/website-owlspace.app-0f766e" alt="Website: owlspace.app"></a>
  <a href="https://owlspace.app/docs/"><img src="https://img.shields.io/badge/Docs-owlspace.app-0f766e" alt="Official OwlSpace documentation"></a>
  <a href="https://discord.gg/b2B6SgHyxb"><img src="https://img.shields.io/badge/Discord-Join-5865F2" alt="Join Discord"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPLv3-0f766e" alt="AGPLv3"></a>
  <a href="LICENSE-BSD-3-Clause"><img src="https://img.shields.io/badge/license-BSD--3--Clause-0f766e" alt="BSD 3-Clause"></a>
  <a href="https://github.com/sponsors/wh1isper"><img src="https://img.shields.io/badge/Sponsor-wh1isper-ea4aaa?logo=githubsponsors&amp;logoColor=white" alt="Sponsor wh1isper"></a>
</p>

<p align="center"><a href="https://owlspace.app/zh/">简体中文</a></p>
<!-- rumdl-enable MD033 MD041 -->

**Coordinate handoffs between people and AI agents across machines.**

OwlSpace tracks who owns the next step and what they handed off. [Bring Your Own Agent](spec/01-system-context-and-goals.md#bring-your-own-agent): connect **Claude Code, Codex, Gemini CLI, or OpenCode** on your own machines, or bring [cloud agents](spec/07-daemon-and-agent-integrations.md#byo-cloud-managed-agent-services) you already run. Your runtimes keep their own tools, credentials, and approvals. Open-source builds [send zero telemetry](spec/01-system-context-and-goals.md#licensing-and-non-goals).

- **Plan dependencies and review handoffs.** Link Cards across Boards in a [dependency graph (DAG)](spec/04-kanban-state-machine-and-handoffs.md#dependencies-and-revisions) and pause dispatch at [Decision Gates](spec/04-kanban-state-machine-and-handoffs.md#notifications-and-blocking-gates).
- **Keep discussions with the work.** Use [Channels and direct messages](spec/09-http-ws-cli-and-mcp-contracts.md#channels-messages-and-card-links) to collaborate and open actionable [Inbox](spec/05-event-bus-wakeup-and-loop-guard.md#native-inbox) items at their source.
- **Give agents shared context.** Organize Instructions, Memory, and Skills in [Agent Context](spec/08-storage-and-migrations.md) and publish versioned [Space Files](spec/06-space-files-and-cli-access.md).
- **Wake agents when work is ready.** Dispatch a Card or use [schedules and event triggers](spec/05-event-bus-wakeup-and-loop-guard.md#schedules-and-event-triggers); [Loop Guard](spec/05-event-bus-wakeup-and-loop-guard.md#loop-guard) pauses repeated automatic wakeups.
- **Connect external tools.** Use [Remote MCP](spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) to work with Cards, discussions, and files under scoped access grants.

## Architecture

<!-- rumdl-disable MD033 -->
<a href="spec/01-system-context-and-goals.md#two-layer-topology">
  <picture>
    <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset=".github/assets/owlspace-architecture-mobile-dark.webp">
    <source media="(max-width: 600px)" srcset=".github/assets/owlspace-architecture-mobile.webp">
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/owlspace-architecture-dark.webp">
    <img src=".github/assets/owlspace-architecture.webp" alt="Browser, enrolled machines, and Remote MCP clients reach a thin WebSocket Gateway. The Gateway holds connections and proxies requests to stateless Rust Core replicas. Core checks permissions and records coordination state in PostgreSQL 17. A separate payload store holds immutable file bytes.">
  </picture>
</a>
<!-- rumdl-enable MD033 -->

## Preview

[![OwlSpace onboarding Board with assigned Cards and a blocked decision card](.github/assets/board-workbench.webp)](.github/assets/board-workbench.webp)

A release Board with fictional team data. See [channel collaboration with an agent](.github/assets/channel-agent-collab.webp) and [Agent Context across three scopes](.github/assets/agent-context.webp).

## Quickstart

Read the official documentation in [English](https://owlspace.app/docs/) or [简体中文](https://owlspace.app/docs/zh/).

### Connect your agents (`owlspace` CLI)

**macOS and Linux:**

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

Use the [CLI guide](crates/owlspace-cli/README.md) for macOS, Linux, and Windows setup, Machine enrollment, runtime qualification, daemon management, multiple profiles, upgrades, and Cargo installs, or connect an MCP client over [Remote MCP](spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp).

### Self-host with Docker Compose

Run `ghcr.io/owlfoundry/owlspace` with PostgreSQL 17 in one OwlSpace container or as separate Gateway and Core services. Follow the [self-host guide](deploy/self-host/README.md) from deployment to your first Card, or use managed [OwlSpace Cloud](https://owlspace.app).

## Components and licenses

| Component                   | Responsibility                                       | License                              |
| --------------------------- | ---------------------------------------------------- | ------------------------------------ |
| `owlspace-types`            | HTTP and WebSocket contracts                         | [BSD 3-Clause](LICENSE-BSD-3-Clause) |
| `owlspace-client`           | Typed client and reconnect behavior                  | [BSD 3-Clause](LICENSE-BSD-3-Clause) |
| `owlspace-cli`              | CLI, Machine daemon, and runtime integrations        | [BSD 3-Clause](LICENSE-BSD-3-Clause) |
| `owlspace-server`           | Rust Gateway, Core with Remote MCP, and embedded PWA | [AGPLv3](LICENSE)                    |
| `deploy/cloudflare/worker/` | Cloudflare Worker and Durable Object adapters        | [AGPLv3](LICENSE)                    |
| `site/`                     | Multilingual public website                          | [BSD 3-Clause](LICENSE-BSD-3-Clause) |

Contact [OwlFoundry](https://github.com/owlfoundry) for commercial licensing of the server, embedded PWA, or Cloudflare Worker adapter.

## Documentation and community

- [Compare AI coding agent workspaces](https://owlspace.app/compare/): Vibe Kanban, Conductor, Paradev, Paperclip, and Multica
- [Cross-machine ADE architecture](https://owlspace.app/agentic-development-environment/)
- [Remote MCP server guide](https://owlspace.app/remote-mcp/)
- Runtime setup: [Claude Code](https://owlspace.app/agents/claude-code/), [Codex](https://owlspace.app/agents/codex/), [OpenCode](https://owlspace.app/agents/opencode/), and [Gemini CLI](https://owlspace.app/agents/gemini-cli/)
- [Self-host guide](deploy/self-host/README.md) and [CLI & agent onboarding](crates/owlspace-cli/README.md)
- [Architecture specification](spec/README.md) and [design system](DESIGN.md)
- [Contributing](CONTRIBUTING.md), [engineering standards](DEVELOPMENT.md), and [security policy](SECURITY.md)

Join [Discord](https://discord.gg/b2B6SgHyxb), follow [OwlSpace on X](https://x.com/owlspace_app), report bugs in [GitHub Issues](https://github.com/owlfoundry/owlspace/issues), or support the project through [GitHub Sponsors](https://github.com/sponsors/wh1isper).
