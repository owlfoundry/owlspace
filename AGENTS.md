# OwlSpace repository guide

OwlSpace coordinates humans and their existing agents across Machines. A Thin WebSocket Gateway carries connections; a stateless Rust Core owns authorization and workflow. PostgreSQL is the sole mutable authority for coordination state.

## Sources of truth

### Product and engineering

- [README.md](README.md): product overview, repository status, and component licenses.
- [spec/README.md](spec/README.md): accepted architecture, domain rules, and transport contracts.
- [DEVELOPMENT.md](DEVELOPMENT.md): engineering boundaries and testing standards.

### Collaboration and licensing

- [CONTRIBUTING.md](CONTRIBUTING.md): setup, local checks, and the contribution workflow.
- [SECURITY.md](SECURITY.md): private vulnerability reporting and security boundaries.
- [LICENSE](LICENSE): GNU Affero General Public License v3.0.
- [LICENSE-BSD-3-Clause](LICENSE-BSD-3-Clause): BSD 3-Clause License.

## Core invariants

### Runtime topology

- **Bring Your Own Agent:** OwlSpace owns coordination. External runtimes own execution, tools, runtime credentials, and local approvals.
- **Gateway and Core:** The Gateway owns socket transport and local keepalives. It has no database connection or business policy. The Core handles authorization, durable operations, and [Server-side Remote MCP](spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp), with no long-lived client sockets.
- **Scheduling:** A stateless Core pool serves all Workspaces. Select `--scheduler internal|external` at startup. Both modes share the same `run_due_jobs()` and `run_maintenance()` (default 6h) contracts. Keep Cloudflare branches out of business logic and high-frequency polling out of hosted scheduling.

### Authority and storage

- **Durable state:** PostgreSQL owns workflow, authorization, delivery, and Space Files metadata. The payload store owns immutable file bytes. Runtime storage uses no session-level state, `LISTEN/NOTIFY`, or business triggers.
- **Permissions:** Machine dispatch grants and principal data/action grants are orthogonal. Scope durable operations to their Workspace and preserve revision, epoch, and lease fences.
- **Contracts:** `owlspace-types` owns wire schemas. The CLI and client do not link to the server. The PWA uses generated Browser API bindings only.

### Repository rules

- **Licensing:** `owlspace-types`, `owlspace-client`, and `owlspace-cli` use BSD-3-Clause. The server, embedded PWA, and Cloudflare Worker use AGPLv3 with a separate commercial licensing path.
- **Language:** Write canonical repository content in English. Use Mermaid for diagrams.

## Scope and validation

### Changes

Read the owning specification and relevant engineering guidance before changing a contract. Update affected documentation and validation together. Keep proposals and unresolved design questions separate from accepted specifications. When drafting or updating Issue and PR titles and bodies, follow [Writing issues and pull requests](CONTRIBUTING.md#writing-issues-and-pull-requests).

### Checks

- Count coverage across the repository. When consolidating tests, identify the remaining assertion that protects each required behavior.
- Use the [testing strategy](DEVELOPMENT.md#testing-strategy) to choose the cheapest layer that exposes the regression. Use real databases, subprocesses, native platforms, browsers, and containers for boundaries only they can exercise.
- Validate declarative configuration with linters, schemas, and contract exports. Test executable routing and failure propagation without mirroring YAML expressions, step names, or path lists.
- Scope expensive PR and `main` push jobs to their direct inputs. Keep full applicable coverage on weekly scheduled, manual, and release workflows.
- Follow [local validation](CONTRIBUTING.md#local-validation) and report the checks that ran and any material gaps.
