# Local project workspaces

Pick a project in the PWA and let the Agent work in the matching local directory. Most projects appear automatically; a Machine without a copy can use a visible greenfield directory. Multiple invocations can share a directory within runtime capacity.

| Step   | What happens                                                                                                                          |
| ------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| Find   | The daemon discovers likely project directories when discovery is enabled. The Machine Owner can also register a directory manually.  |
| Share  | Attached Workspaces can use discovered project names by default; the Owner can narrow the share and choose whether paths are visible. |
| Select | Choose a logical project on a Card, Board, or Workspace. Each Machine resolves its own confirmed mapping.                             |
| Run    | Pin the resolved project or greenfield directory before receipt; never change directories behind an accepted invocation.              |

## Discover and share projects

On startup and reload, discover installed harnesses. Scan projects only when the [effective discovery policy](profiles-and-daemon.md#binding-reconciliation) permits this Organization profile. Read directory metadata from supported Codex, Claude Code, a13n Harness UI, and OpenCode histories and optional scan roots. Bound the scan; skip unsupported formats and leave prompts, transcripts, and credentials unread. Assign opaque Machine-scoped catalog IDs and never reuse one for a different directory.

Project paths originate on the Machine. The Owner can add or remove a manual entry with [local `owlspace project` commands](commands.md) even when discovery is off, and sees the full catalog and paths in the PWA. Per attachment, `project_sharing_mode = all` (default) shares every active discovered or manual entry unless excluded; `selected_only` uses an explicit allowlist. `show_project_paths` defaults to `false`, exposing the project name/slug and availability only. Paths require the Owner's opt-in and an authorized Workspace project read. An unshared entry or hidden path remains private even from Organization and Workspace admins.

## Select or generate a project

Choose the first selection that exists: **Card override → Board selection → Workspace default project → greenfield**. A selection references a logical Workspace project; each local Machine uses its confirmed mapping to a shared catalog entry. Selecting on one Machine creates or reuses its mapping in one action. The PWA may suggest matching shared names or slugs on additional Machines; an authorized editor confirms each mapping. Never infer a mapping from a name alone.

When the selected project has no permitted or available mapping on the target Machine, apply the Machine Owner's `unmapped_project_policy`. `fallback_to_greenfield` (default) uses the deterministic greenfield path and reports `route_resolution = greenfield_fallback` to authorized readers. `fail_unmapped` refuses the attempt before receipt with `not_accepted(project_unmapped)`. Do not try a lower-priority selection after a higher one fails to map. Non-executing notifications need no directory; notifications that launch a turn use the Workspace default project or its greenfield directory.

### Greenfield directories

`greenfield_root` defaults to `~/opt/owlspace` on macOS/Linux and `%USERPROFILE%\opt\owlspace` on Windows. Hidden or XDG paths hold daemon configuration, state, and sockets only. Create working directories on demand under the visible root:

- Workspace, Board, and Card runs use `<org-slug>/<workspace-slug>/`.
- Unanchored automation that resolves to greenfield uses `<org-slug>/<workspace-slug>/runs/<run-id>/`.

Use stable lowercase ASCII kebab-case Organization and Workspace slugs from the authorized binding snapshot, plus the opaque run ID when needed. All segments must be portable path components, excluding reserved device names. Keep each local path bound to its immutable identity; do not reuse it for a different identity. On an Organization slug collision across deployments, append a short deterministic suffix derived from the canonical deployment and immutable Organization ID to the new colliding slug. Keep an existing local allocation stable so retries and Agent switches reuse the directory. Board and Card titles and the daemon's working directory play no part in path selection. Changing project selections leaves local files in place; share them through authorized [Space Files](../06-space-files-and-cli-access.md) operations.

## Run in the selected project

Resolve the frozen logical route to a permitted directory before acknowledging receipt. Pin the resolution in the local receipt. Before launch, resume, or reattachment, check the pinned project and path. A changed selection, redirect, or revoked share does not retarget an accepted invocation. On revocation, stop further input and use the native stop path; report uncertainty separately.

For shared servers, verify that the authenticated runtime uses the selected local project. A changed project or directory creates a fresh [executor context](../07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates). Parallel runs use the same capacity limits as separate projects; use Git worktrees or subfolders if edits need isolation. Directory selection sets the starting directory. The [execution trust policy and runtime environment](runtime-adapters.md#execution-trust) bound host access.
