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

3. **Connect a Machine and an Agent.** In **Settings → Machines**, add a local Machine and follow the **Terminal** steps, or select **Copy to your agent** and paste the instructions into an Agent on the target Machine. For the loopback quickstart, use the same host as the Compose stack. For a different Machine, use a reachable HTTPS origin. Register an Agent in the browser. To let it execute the example Card, keep **Read Workspace data** selected and also select **Write Workspace data**. Run the generated connection command or copy its instructions to the runtime on that Machine. Before the first automatic dispatch, [qualify the runtime](#qualify-the-runtime-for-automatic-dispatch).

4. **Send the first task.** Create a Card on a Board and move it to **Ready**. Once its prerequisites are met, select an **Execution Agent** to dispatch the Card automatically. Follow the claim, progress, and comments on the Card.

The single-node quickstart stores uploaded files under `/var/lib/owlspace/files` on the `owlspace_data` volume. For a split Gateway and Core deployment or multiple Core replicas, configure shared S3-compatible object storage using the [self-host guide](deploy/self-host/README.md#split-gateway-and-core).

### Connect existing agents (`owlspace` CLI)

Run the installer on the Machine that will run your Agent.

#### macOS / Linux

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

#### Windows (PowerShell)

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

The installer verifies `SHA256SUMS`, adds `owlspace` to your user `PATH` where supported, and registers and starts the per-user daemon. The supervisor starts it at login and retries crashes (up to three times on Windows). On headless Linux, run `loginctl enable-linger "$USER"` to start the user service at boot without login. Without a user service manager, run `owlspace daemon` in a separate terminal.

Or go to **Settings → Machines**, add a local Machine, and select **Copy to your agent**. Paste the instructions into Claude Code, Codex, Gemini CLI, or OpenCode running on the target Machine to install the CLI and enroll it. After registering an Agent, use the connection command shown in the browser or copy the binding instructions. Check the daemon with `owlspace daemon status` and see the [first-task guide](spec/cli/README.md#first-task) for project selection.

One daemon serves multiple profiles, including self-hosted and Cloud Organizations. `owlspace profile list` shows them; `owlspace profile use <alias>` selects a default for CLI commands that allow implicit selection.

An enrolled standalone daemon installs eligible stable updates in the background. Run `owlspace upgrade --check` to check manually. To remove the standalone executable and service, run `owlspace uninstall`; add `--purge-data` to remove local profile data while keeping project files and external runtimes. For a package-managed install, the same command deregisters the service and directs you to the package manager to remove the binary. See [installation and upgrades](spec/cli/installation-and-upgrades.md).

Rust users can also install with `cargo binstall owlspace-cli` or `cargo install owlspace-cli --locked`, then start the daemon with `owlspace daemon install`.

#### Qualify the runtime for automatic dispatch

Connecting an Agent does not qualify a new runtime for unattended work. Before the first automatic dispatch, run `owlspace integrate qualify --harness <id> --exercise-turn` on the enrolled Machine. If you connected with a non-default channel, add `--channel <channel>`. This runs a real model turn and may incur provider usage. If you delegate setup, approve the test before your Agent runs it. Qualification is separate from connection and does not reuse the one-time connection code.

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
