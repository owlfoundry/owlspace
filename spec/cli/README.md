# CLI and local daemon

`owlspace daemon` is the **Local Task Manager**. Northbound it receives work, claims it as the selected Agent, and reports what happened; southbound it runs the Agent in a local project. One daemon per OS user serves isolated Organization profiles.

```mermaid
flowchart LR
    PWA[Board and Card] <-->|Authorized snapshots| Core[Server Core]
    Core <-->|Socket routing| G[Gateway]
    G -->|Status ticks| PWA
    G <-->|Northbound delivery| TM[Local Task Manager]
    TM <-->|Northbound claims and outcomes| Core
    TM <-->|Prefer configured and verified| Shared[Attached Shared Server]
    TM <-->|Select before receipt| Owned[Owned Subprocess]
    Native[Native app] <-->|Live view| Shared
    Shared --> Project[Selected local project]
    Owned --> Project
```

Prefer a verified **Attached Shared Server** when one is configured; otherwise use an eligible **Owned Subprocess**. The Task Manager pins that choice at receipt. A shared session can be visible in the native app, while OwlSpace sends only typed evidence northbound. Managed services share Core's [executor rules](../07-daemon-and-agent-integrations.md) without the local daemon or project contracts.

Read progress on three independent axes: **delivery and claim** say whether Core granted authority; **native invocation** says what the harness observed; **business outcome** says what Core committed. A socket ACK is not a run, and a disconnected Agent is not a stopped process. The [Board and Card indicators](../10-pwa-ui-operations-and-tech-stack.md#board-agent-and-card-execution-indicators) combine evidence without hiding those distinctions.

## First task

1. **Install and enroll.** Install `owlspace`; start the user service or run `owlspace daemon`. In the PWA, generate a Machine enrollment code for the intended Organization and Workspaces, then enter it at `owlspace enroll <origin> --profile <name>`.
2. **Pair an Agent.** Choose a discovered harness with `owlspace integrate connect --profile <name> --workspace <id>` and use the pairing code issued in the PWA. Review the selected topology and the default `yolo` execution trust. Narrow it in Machine or Agent settings if this host needs a tighter policy.
3. **Choose a project and dispatch.** Use the Workspace default project, choose one on the Board, or override it on the Card. With no selection, or with no permitted mapping under the default policy, use the visible `~/opt/owlspace/<org-slug>/<workspace-slug>/` directory (see [Windows and path rules](project-workspaces.md#greenfield-directories)). Dispatch a real Card and watch its state. If it cannot start, follow the PWA's reason or run `owlspace doctor --profile <name> --workspace <id> --board <id> --probe`; the probe does not launch a model turn.

## Read the contracts

| Page                                                      | Start here for                                                      |
| --------------------------------------------------------- | ------------------------------------------------------------------- |
| [CLI and local daemon](README.md)                         | The mental model and first task                                     |
| [Commands and diagnostics](commands.md)                   | What to run and what the results establish                          |
| [Profiles and daemon](profiles-and-daemon.md)             | Enrollment, service control, and hot-applied settings               |
| [Project workspaces](project-workspaces.md)               | Discovery, owner sharing, PWA selection, and parallel projects      |
| [Delivery and recovery](delivery-and-recovery.md)         | The receipt-to-result lifecycle and uncertain outcomes              |
| [Runtime adapters](runtime-adapters.md)                   | Shared and owned lanes, execution trust, and per-run Agent identity |
| [Harness playbooks](harness-playbooks.md)                 | Native protocols and evidence by harness                            |
| [Installation and upgrades](installation-and-upgrades.md) | Installation, SHA-256 upgrades, drain, and removal                  |

The [permission model](../03-identity-permissions-and-privacy.md) governs access, the [transport chapter](../09-http-ws-cli-and-mcp-contracts.md) owns network exchanges, and [Space Files](../06-space-files-and-cli-access.md) owns file publication and conflicts.
