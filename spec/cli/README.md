# CLI and local daemon

OwlSpace ships one `owlspace` binary. `owlspace daemon` runs the **Local Task Manager**, one process per OS user with isolated Organization profiles. It bridges two protocols: northbound, Core authorizes and commits work; southbound, an attached shared server or an owned subprocess executes in a selected local directory under its own provider identity and policy. The Task Manager records local custody and execution evidence. A managed service follows the same [shared executor rules](../07-daemon-and-agent-integrations.md) without the local service and directory contracts.

```mermaid
flowchart LR
    PWA[OwlSpace PWA] --> Core[Server Core]
    Core <--> Gateway[Gateway]
    Gateway <-->|Northbound delivery and carrier| TM[Local Task Manager]
    TM <-->|Northbound authenticated claims and results| Core
    TM <-->|Southbound scoped sessions and status| Shared[Attached Shared Server]
    TM <-->|Southbound input and native observations| Owned[Owned Subprocess]
    App[User native app] <-->|Native live view| Shared
    TM --- Registry[Private local project registry]
    Shared --- Directory[Selected local project directory]
    Owned --- Directory
```

| Contract                                                  | Owns                                                                                      |
| --------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| [Commands and diagnostics](commands.md)                   | Scope selection, command behavior, readiness, and automation output                       |
| [Profiles and daemon](profiles-and-daemon.md)             | Enrollment, isolated local state, service control, and binding reconciliation             |
| [Project workspaces](project-workspaces.md)               | Private Board mappings, visible work directories, and exclusive directory custody         |
| [Delivery and recovery](delivery-and-recovery.md)         | Northbound lifecycle, liveness, replay, and settlement                                    |
| [Runtime adapters](runtime-adapters.md)                   | Shared southbound capabilities, per-run identity, unattended behavior, and managed assets |
| [Harness playbooks](harness-playbooks.md)                 | Native protocols, runtime-specific evidence, and compatibility tests                      |
| [Installation and upgrades](installation-and-upgrades.md) | Distribution provenance, drain, replacement, rollback, and removal                        |

## First task

1. Install `owlspace`. The installer reports the installed executable, whether the current shell resolves it, the service state, and the next command. If a user service is unavailable, run `owlspace daemon` in the foreground.
2. In the PWA, select the Organization and any initial Workspaces, then generate a Machine enrollment code. Run `owlspace enroll <origin> --profile <name>` on the target machine and enter the code at the hidden prompt. If no Workspace was bound, attach one in the PWA before connecting an Agent.
3. Run `owlspace integrate discover`, then `owlspace integrate connect --profile <name> --workspace <id>`. Select the detected runtime installation, review the scope and local changes, and pair the Agent with a code issued by an authorized human in the PWA. Connect preserves the runtime's existing approval policy.
4. Map the intended Board to an existing directory with `owlspace project bind`, or configure and confirm a visible greenfield root with `owlspace project root`. In either case select the intended profile and Workspace explicitly.
5. Run `owlspace doctor --profile <name> --workspace <id> --board <id> --probe`. Follow the reported next action until the Agent is ready to receive work. The probe does not launch a model turn or create a test Card.
6. Open a real Card in the PWA and dispatch it to the connected Agent. The [Board and Card indicators](../10-pwa-ui-operations-and-tech-stack.md#board-agent-and-card-execution-indicators) separate readiness, claim, execution, and the committed outcome. An eligible shared session streams in the user’s native app. A connected carrier or delivery receipt alone does not establish execution.

The [permission model](../03-identity-permissions-and-privacy.md) governs each action. The [transport chapter](../09-http-ws-cli-and-mcp-contracts.md) owns network exchanges, and [Space Files](../06-space-files-and-cli-access.md) owns local file materialization and conflict rules.
