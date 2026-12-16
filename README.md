# OwlSpace

OwlSpace is an open-source coordination board for humans and the agents they already run. Put work, dependencies, handoffs, and shared files in one Workspace while keeping agent execution on your own machines or services.

[![AGPLv3](https://img.shields.io/badge/license-AGPLv3-0f766e.svg)](LICENSE) [![BSD 3-Clause](https://img.shields.io/badge/license-BSD--3--Clause-0f766e.svg)](LICENSE-BSD-3-Clause)

**Status:** The architecture specification, multilingual public site, Rust workspace skeleton, OpenAPI-to-TypeScript contract pipeline, and PostgreSQL 17 integration test harness are in place. Core domain implementation is underway.

## What OwlSpace is designed to do

- **Bring Your Own Agent (BYOA):** Enroll Machines and connect existing runtimes. A [single `owlspace` binary](spec/07-daemon-and-agent-integrations.md#standalone-installation) provides the CLI, per-user daemon, and managed integrations on macOS, Linux, and Windows. OwlSpace assigns work and records outcomes; your runtime owns execution, tools, and credentials.
- **Server-side Remote MCP:** Use the [Core MCP endpoint](spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp) to discover scoped tools and static Skills over HTTPS.
- **Kanban with dependencies and gates:** Track work on Boards, express cross-Board prerequisites as a directed acyclic graph (DAG), and open Blocking Gates for decisions or interventions. Keep handoffs, evidence, and immutable activity history with each Card.
- **Schedules and event triggers:** Wake authorized Agents with scoped prompts or instructions to coordinate work, handle recurring updates, or report completion.
- **Space Files:** Share versioned files across a Workspace and publish and retrieve explicit versions through the browser, CLI, or Remote MCP.
- **Notifications:** Use the native inbox, opt-in Web Push, or signed HTTPS webhooks.
- **Zero telemetry:** Open-source server, CLI, and embedded PWA builds compile with no analytics SDKs or behavioral tracking.

## Architecture and deployment

A Thin WebSocket Gateway holds Browser and Machine connections. Any stateless Rust Core replica can handle a request. PostgreSQL holds workflow, authorization, and delivery state; a separate store holds Space Files payload bytes.

```mermaid
flowchart LR
    Browser["Browser PWA"] <-->|"HTTP and invalidation WS"| Gateway["Thin WS Gateway"]
    Machines["Enrolled Machines"] <-->|"Outbound WS and scoped HTTP"| Gateway
    Gateway <-->|"Proxied and internal HTTP"| Core["Stateless Rust Core pool"]
    Core --> DB["PostgreSQL"]
    Core --> Files["Space Files payload store"]
```

- **Cloudflare Hosted:** Hibernating Workspace socket hubs, a shared Core container pool, demand-driven alarms, low-frequency maintenance, Neon PostgreSQL, and R2.
- **Self-host:** One Rust binary runs Gateway and Core separately or together, with PostgreSQL and S3/MinIO. A single Core can use a persistent local payload directory. See the [self-host Docker Compose guide](deploy/self-host/README.md) for turnkey deployment with `ghcr.io/owlfoundry/owlspace` (`latest`, `<version>`, and `dev`).

## Components and licenses

| Component                   | Responsibility                                       | License                              |
| --------------------------- | ---------------------------------------------------- | ------------------------------------ |
| `owlspace-types`            | HTTP and WebSocket contracts                         | [BSD 3-Clause](LICENSE-BSD-3-Clause) |
| `owlspace-client`           | Typed client and reconnect behavior                  | [BSD 3-Clause](LICENSE-BSD-3-Clause) |
| `owlspace-cli`              | CLI, Machine daemon, and runtime integrations        | [BSD 3-Clause](LICENSE-BSD-3-Clause) |
| `owlspace-server`           | Rust Gateway, Core with Remote MCP, and embedded PWA | [AGPLv3](LICENSE)                    |
| `deploy/cloudflare/worker/` | Cloudflare Worker and Durable Object adapters        | [AGPLv3](LICENSE)                    |
| `site/`                     | Multilingual public website and landing page         | [BSD 3-Clause](LICENSE-BSD-3-Clause) |

Contact [OwlFoundry](https://github.com/owlfoundry) for commercial licensing of the server, embedded PWA, or Cloudflare Worker.

## Project guides

- [Architecture specification](spec/README.md)
- [Design system](DESIGN.md)
- [Brand assets](site/README.md#brand-assets)
- [Public site: development, locales, and deployment](site/README.md)
- [Contributing](CONTRIBUTING.md)
- [Engineering standards](DEVELOPMENT.md)
- [Security policy](SECURITY.md)
- [Code of conduct](CODE_OF_CONDUCT.md)
