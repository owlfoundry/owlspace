# Local project workspaces

A Workspace project names one or more logical folders. One folder is Primary; it supplies the working directory. Additional folders enter the same native session through the [runtime adapter](runtime-adapters.md#local-execution). A Machine reports its local inventory independently of the logical projects.

## Discover and report projects

On startup and reload, the daemon discovers local projects from the Codex `[projects]` table keys, OpenCode per-project `worktree` metadata, and a13n Harness UI project resource `roots`. For installations with no unambiguous directory metadata, including Claude Code, use `scan_roots` or [`owlspace project add`](commands.md). `scan_roots` is a list of absolute directories in the daemon's local `config.toml`; the daemon discovers Git worktrees inside those roots without reading their contents.

Discovery checks directories up to eight levels below each scan root and inspects at most 16,384 entries across sources. Skip symlinks, reparse points, oversized metadata files, and unsupported formats. Leave prompts, transcripts, and credentials unread. Canonicalize and deduplicate paths, prefer manual entries, and publish at most 2,048 `{name, path}` entries. Each exact path is at most 2,048 UTF-8 bytes. The replacement report has a 10 MiB JSON body budget. HTTP 413 stops retries of that inventory and records an actionable daemon log. After reducing discovery roots or correcting the ingress body limit, reload with a changed inventory or restart the daemon to resend unchanged paths.

Only the [per-Machine Fleet projection](../09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping) exposes local paths. A path is routing metadata, not a Space File or permission to read a file.

## Select or generate a project

Select the first configured choice for the anchor:

- Card: **Card override → Board selection → Workspace default → greenfield**.
- Channel or Agent DM: **Channel selection → Workspace default → greenfield**.

Each root has a stable ID, a unique display name within the project, and a frozen match name taken from the source Machine's report. Existing projects keep their pre-upgrade name as the match name when renamed. Multiple roots can share a match name.

Resolve each root on the target Machine using the same rules in Core and the daemon. An explicit mapping takes priority and is stale when its exact path is absent from the current report. A stale mapping never falls back to automatic matching. Without a mapping, one reported path with the match name is a match, several are ambiguous, and none is missing. If multiple roots resolve to one canonical path, mark every conflicting root as duplicate.

An offer retains the selected project ID regardless of local availability. A single-root project can use greenfield if its root is unavailable; a multi-root project requires every root on the target Machine. No lower-precedence project substitutes. An unavailable root set or unsupported runtime settles the attempt with a [dedicated reason](../09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping). An authorized human fixes the mapping and retries or explicitly chooses a different eligible Agent.

### Greenfield directories

`greenfield_root` defaults to `~/opt/owlspace` on macOS/Linux and `%USERPROFILE%\opt\owlspace` on Windows. Work or attention anchored to a Workspace, Board, Card, or Channel (including an Agent DM) uses `<workspace-id>/` under that root. Unanchored automation uses `<workspace-id>/runs/<run-id>/`. Use portable immutable IDs as components; create directories as needed and leave local files in place when project settings change.

## Run in the selected project

Before acknowledging receipt, pin the canonical working directory. For a selected project, also pin the project ID, Primary root ID, and complete root-ID-to-canonical-path set. A single-root fallback retains both IDs, with a greenfield working directory and no resolved roots. Recheck the authorized route and pin before claim, launch, restart recovery, and live steer. Each reported path must still resolve to the exact directory; duplicate canonical paths invalidate the pin. If a multi-root pin becomes unavailable after receipt, the daemon uses the normal claim fences to report `project_roots_unavailable` without invoking the runtime.

Resume and live steer require the same complete pin. Changing the project, Primary, resolved folder set, or working directory starts a fresh session. A rename, presentation order change, or mapping on another Machine leaves the session eligible for reuse. The local receipt ledger and thread map use schema version 2 for all records and reject other versions.

Parallel turns can share the same pinned directory set within runtime capacity. The OS user and the harness's tool policy determine host access.
