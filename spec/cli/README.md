# CLI and local daemon

`owlspace daemon` is the **Local Task Manager**. Northbound it receives work, claims it as the selected Agent, and reports what happened; southbound it runs the Agent in a local project. By default, one daemon per OS account serves separate Organization profiles; see [Profiles and daemon](profiles-and-daemon.md) for state root isolation.

```mermaid
flowchart LR
    PWA[Board and Card] <-->|Authorized snapshots| Core[Server Core]
    Core <-->|Socket routing| G[Gateway]
    G -->|Status ticks| PWA
    G <-->|Northbound delivery| TM[Local Task Manager]
    TM <-->|Northbound claims and outcomes| Core
    TM <-->|Supported native channel| Owned[Daemon-managed adapter]
    Owned --> Project[Selected local project]
```

Select and qualify a daemon-managed channel for the installed harness. The Task Manager pins that channel, Agent, and project at receipt. Managed services share Core's [executor rules](../07-daemon-and-agent-integrations.md) without the local daemon or project contract.

Read progress on three independent axes: **delivery and claim** say whether Core granted authority; **native invocation** says what the harness observed; **business outcome** says what Core committed. A socket ACK is not a run, and a disconnected Agent is not a stopped process. The [Board and Card indicators](../10-pwa-ui-operations-and-tech-stack.md#board-agent-and-card-execution-indicators) combine evidence without hiding those distinctions.

## First task

1. **Install and enroll.** Install `owlspace`; start the user service or run `owlspace daemon`. In the PWA, generate a Machine enrollment code for the intended Organization and Workspaces, then enter it at `owlspace enroll <origin> --profile <name>`.
2. **Register an Agent.** In the PWA register it under the Machine and attached Workspace. Choose a discovered harness with `owlspace integrate connect --profile <name> --workspace <id>` and provision the returned Agent Credential locally. Review the selected channel and the runtime's ability to execute as the OS user.
3. **Dispatch a Card.** Use the automatically selected project or choose one on the Workspace, Board, or Card. If the Machine has no mapped directory, use the [greenfield directory](project-workspaces.md#greenfield-directories). Watch the Card's workflow and separate Agent task status. Use `owlspace doctor --profile <name> --workspace <id> --board <id> --probe` to diagnose setup without launching a model turn.

## Read the contracts

| Page                                                      | Start here for                                         |
| --------------------------------------------------------- | ------------------------------------------------------ |
| [CLI and local daemon](README.md)                         | The mental model and first task                        |
| [Commands and diagnostics](commands.md)                   | What to run and what the results establish             |
| [Profiles and daemon](profiles-and-daemon.md)             | Enrollment, service control, and hot-applied settings  |
| [Project workspaces](project-workspaces.md)               | Directory discovery, mapping, and greenfield runs      |
| [Delivery and recovery](delivery-and-recovery.md)         | The receipt-to-result lifecycle and uncertain outcomes |
| [Runtime adapters](runtime-adapters.md)                   | Daemon-managed channels and Agent credentials          |
| [Harness playbooks](harness-playbooks.md)                 | Native protocols and evidence by harness               |
| [Installation and upgrades](installation-and-upgrades.md) | Installation, SHA-256 upgrades, drain, and removal     |

The [permission model](../03-identity-permissions-and-privacy.md) governs access, the [transport chapter](../09-http-ws-cli-and-mcp-contracts.md) owns network exchanges, and [Space Files](../06-space-files-and-cli-access.md) owns file publication and local overwrite rules.
