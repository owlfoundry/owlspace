# Local project workspaces

A Workspace project names one or more logical folders. One folder is Primary; it supplies the working directory. Additional folders enter the same native session through the [runtime adapter](runtime-adapters.md#local-execution). A Machine reports its local inventory independently of the logical projects.

## Discover and report projects

On startup and reload, the daemon considers manual directories, structured harness indexes, then Git worktrees under `scan_roots` from local `config.toml`. Manual names win when sources resolve to the same canonical path. Each structured source has an independent quota. The scan excludes OwlSpace's per-Agent work directories.

| Harness         | Local metadata                                                                                                                                   |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| a13n Harness UI | Typed Project YAML/JSON, with ordered roots and the user-defined project name. Automatically generated cwd projects contribute directories only. |
| Claude Code     | Top-level `projects` keys in `.claude.json`.                                                                                                     |
| Codex           | Project keys in `config.toml`, named ordered project roots and thread cwd in `state_5.sqlite`.                                                   |
| Antigravity     | Local `file:` workspace URIs from Desktop and CLI conversation summary indexes.                                                                  |
| OpenCode        | `worktree` from project JSON metadata and the local project table.                                                                               |
| Gemini CLI      | `projects` path keys in `projects.json`.                                                                                                         |
| Kimi Code       | The local `projects.json` index and local `work_dirs` in legacy `kimi.json`.                                                                     |

The daemon inspects at most 16,384 entries, descends up to eight levels during the Git scan, and reads metadata files up to 4 MiB. Symlinks, reparse points, non-local URIs, transcripts, prompts, and credentials are outside discovery. Fixed SQLite queries run in a blocking worker with read-only flags, a 200 ms busy timeout, a query deadline, and row limits. Active WAL databases require readable WAL and SHM files; rollback databases require no hot journal. An inaccessible or unrecognized source contributes no results.

The daemon publishes at most 2,048 directories, each with an exact path at most 2,048 UTF-8 bytes. The replacement request is limited to 10 MiB. Version 2 groups directory indices into ordered harness suggestions. An older server returning 404 or 405 gets the version 1 inventory until the next reload; other failures do not downgrade. HTTP 413 stops retries of that inventory. Reduce discovery roots or correct the ingress body limit and reload with a changed inventory, or restart to resend it unchanged.

Only the [per-Machine Fleet projection](../09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping) exposes local paths. A path is routing metadata, not a Space File or permission to read a file.

## Select or generate a project

Select the first configured choice for the anchor:

- Card: **Card override → Board selection → Workspace default → greenfield**.
- Channel: **Channel selection → Workspace default → greenfield**.
- Local Agent DM: **DM selection → Agent default → Workspace default → greenfield**.

Each root has a stable ID, a unique display name within the project, and a frozen match name taken from the source Machine's report. Existing projects keep their pre-upgrade name as the match name when renamed. Multiple roots can share a match name.

Resolve each root on the target Machine using the same rules in Core and the daemon. An explicit mapping takes priority and is stale when its exact path is absent from the current report. A stale mapping never falls back to automatic matching. Without a mapping, one reported path with the match name is a match, several are ambiguous, and none is missing. If multiple roots resolve to one canonical path, mark every conflicting root as duplicate.

An offer retains the selected project ID regardless of local availability. A single-root project can use greenfield if its root is unavailable, except when the offer requires an exact Project pin. New daemons treat selected projects on local Agent DMs as strict. A multi-root project always requires every root on the target Machine. No lower-precedence project substitutes. An unavailable root set or unsupported runtime settles the attempt with a [dedicated reason](../09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping). An authorized human fixes the mapping and retries or explicitly chooses a different eligible Agent.

### Greenfield directories

`greenfield_root` defaults to `~/opt/owlspace` on macOS/Linux and `%USERPROFILE%\opt\owlspace` on Windows. Work or attention anchored to a Workspace, Board, Card, or Channel (including an Agent DM) uses `<workspace-id>/` under that root. Unanchored automation uses `<workspace-id>/runs/<run-id>/`. Use portable immutable IDs as components; create directories as needed and leave local files in place when project settings change.

## Run in the selected project

Before acknowledging receipt, pin the canonical working directory. For a selected project, also pin the project ID, Primary root ID, and complete root-ID-to-canonical-path set. A single-root fallback retains both IDs, with a greenfield working directory and no resolved roots. Recheck the authorized route and pin before claim, launch, restart recovery, and live steer. Each reported path must still resolve to the exact directory; duplicate canonical paths invalidate the pin. If a multi-root pin becomes unavailable after receipt, the daemon uses the normal claim fences to report `project_roots_unavailable` without invoking the runtime.

A logical Project pin identifies the Primary and maps the root IDs to canonical paths. The Route pin combines it with a directory mode and the effective working directory. `direct` uses the Primary as `cwd` and the other roots as Additional folders. `isolated` uses the profile's `P/workspaces/<machine>/<workspace>/<agent>/work/` directory as `cwd` and passes every resolved Project root as an Additional folder. Native multi-root support is required when that Additional set is nonempty. Isolated directories persist locally and are excluded from discovery.

Resume and live steer require the same complete pin. Changing directory mode starts a new native session. Old persisted pins without a mode read as `direct`. Changing the project, Primary, resolved folder set, or working directory starts a fresh session. A rename, presentation order change, or mapping on another Machine leaves the session eligible for reuse. The local receipt ledger and thread map use schema version 2 for all records and reject other versions.

Parallel turns can share the same pinned directory set within runtime capacity. The OS user and the harness's tool policy determine host access.
