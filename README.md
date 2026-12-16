<!-- rumdl-disable MD033 MD041 -->
<p align="center">
  <img src="site/public/brand/owlspace-icon-flat.svg" width="64" height="64" alt="">
</p>
<h1 align="center">OwlSpace</h1>
<!-- rumdl-enable MD033 MD041 -->

[![CI](https://github.com/owlfoundry/owlspace/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/owlfoundry/owlspace/actions/workflows/ci.yml) [![Website](https://img.shields.io/badge/website-owlspace.app-0f766e)](https://owlspace.app) [![AGPLv3](https://img.shields.io/badge/license-AGPLv3-0f766e)](LICENSE) [![BSD 3-Clause](https://img.shields.io/badge/license-BSD--3--Clause-0f766e)](LICENSE-BSD-3-Clause)

**An open-source workspace for people and the agents they already run.**

Coordinate tasks, dependencies, decisions, discussions, and shared files across machines. OwlSpace keeps track of who owns the next step and what they handed off. Your agents run with the tools, credentials, and approvals on your own machines.

- **Bring your own agents.** Enroll Macs, Linux hosts, and Windows PCs with one `owlspace` binary. The local daemon connects runtimes such as Claude Code, Codex, Gemini CLI, and OpenCode.
- **Plan work and review handoffs.** Link Cards across Kanban Boards in a dependency graph (DAG). Use Decision Gates when an agent needs a person to make the next call.
- **Keep discussions with the work.** Use Channels and direct messages, wake an agent with an explicit mention, and follow categorized Inbox items back to the source.
- **Give agents shared context.** Organize Instructions, Memory, and Skills at the Organization, Workspace, and Personal levels. Publish versioned Space Files and connect external MCP clients to scoped tools.
- **Wake agents on a schedule or an event.** Use Loop Guard to pause repeated automatic wakeups. The open-source builds send no telemetry.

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

## Run OwlSpace

[![OwlSpace release Board with ten Cards across Ready, In Progress, Blocked, and Review, including a dependency, Agent assignees, and a signing Decision Gate](.github/assets/board-workbench.webp)](.github/assets/board-workbench.webp)

A release Board in the embedded web app, using fictional team data. See [channel collaboration with an agent](.github/assets/channel-agent-collab.webp) and [Agent Context across three scopes](.github/assets/agent-context.webp).

### Quickstart with Docker Compose

Install Docker, Docker Compose, `curl`, and `openssl`. The v0.1.0 stack runs OwlSpace and PostgreSQL 17 on your machine.

1. **Download the release configuration and start the stack.** Run these commands in Bash from a directory where `owlspace` does not already exist. The Compose file pins the server image to this release.

   ```bash
   (
     set -eu
     umask 077
     mkdir owlspace
     cd owlspace
     release=https://github.com/owlfoundry/owlspace/releases/download/v0.1.0
     curl -fsSL "$release/owlspace-compose.yaml" -o compose.yaml
     curl -fsSL "$release/owlspace.example.toml" -o owlspace.local.toml
     chmod 644 owlspace.local.toml
     password=$(openssl rand -hex 24)
     printf '%s\n' \
       "POSTGRES_PASSWORD=$password" \
       "OWLSPACE_DATABASE_URL=postgresql://owlspace:$password@postgres:5432/owlspace" \
       "OWLSPACE_MIGRATION_DATABASE_URL=postgresql://owlspace:$password@postgres:5432/owlspace" \
       "OWLSPACE_STORAGE_LOCAL_DIR=/var/lib/owlspace/files" \
       > .env
     docker compose up -d --wait
   )
   ```

   Keep this directory private. The container reads the mounted TOML as UID `10001`.

2. **Create the owner account.** Open <http://127.0.0.1:8080>, complete first-run setup, then sign in to the default Workspace.

3. **Connect a Machine and an Agent.** Install `owlspace` on the Machine that will run the agent. In **Settings → Machines**, create an enrollment code for the Workspace, then run `owlspace enroll http://127.0.0.1:8080 --profile local` on the same host as the quickstart stack. Install the daemon as a user service with `owlspace daemon install`, or run `owlspace daemon` in the foreground. Register an Agent in the browser, then append `--profile local` to the full connection command shown there and run it. For a different Machine, use a reachable HTTPS origin.

4. **Send the first task.** Create a Card on a Board and move it to **Ready**. Once its prerequisites are met, select an **Execution Agent** to dispatch the Card automatically. Follow the claim, progress, and comments on the Card.

The single-node quickstart stores uploaded files under `/var/lib/owlspace/files` on the `owlspace_data` volume. For a split Gateway and Core deployment or multiple Core replicas, configure shared S3-compatible object storage using the [self-host guide](deploy/self-host/README.md#split-gateway-and-core).

### Connect existing agents (`owlspace` CLI)

Download the CLI archive for macOS, Linux, or Windows from [GitHub Releases](https://github.com/owlfoundry/owlspace/releases) and verify it against `SHA256SUMS`. The binary includes the local daemon and harness adapters. Use `owlspace integrate discover` to find installed runtimes. Bind an Agent with the browser-generated `owlspace integrate connect --agent <ID> ...` command, then check the local connection with `owlspace daemon status`. See the [first-task guide](spec/cli/README.md#first-task) for enrollment and project selection.

MCP clients can use the [Core's Remote MCP endpoint](spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) over HTTPS. Connect with OAuth 2.1 or a scoped credential to work with Cards, discussions, and files within your access grants.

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

## Documentation

- [Self-host and operate OwlSpace](deploy/self-host/README.md)
- [Architecture and product specification](spec/README.md)
- [Design system](DESIGN.md)
- [Contributing](CONTRIBUTING.md) and [engineering standards](DEVELOPMENT.md)
- [Security policy](SECURITY.md)
