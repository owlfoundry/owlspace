# Local project workspaces

A Workspace project names one or more logical folders. One folder is Primary; it supplies the working directory. Additional folders enter the same native session through the [runtime adapter](runtime-adapters.md#local-execution). A Machine reports its local inventory independently of the logical projects.

## Discover and report projects

On startup and reload, the daemon discovers local projects from the Codex `[projects]` table keys, OpenCode per-project `worktree` metadata, and a13n Harness UI project resource `roots`. For installations with no unambiguous directory metadata, including Claude Code, use `scan_roots` or [`owlspace project add`](commands.md). `scan_roots` is a list of absolute directories in the daemon's local `config.toml`; the daemon discovers Git worktrees inside those roots without reading their contents.

Discovery checks directories up to eight levels below each scan root and inspects at most 16,384 entries across sources. Skip symlinks, reparse points, oversized metadata files, and unsupported formats. Leave prompts, transcripts, and credentials unread. Canonicalize and deduplicate paths, prefer manual entries, and publish at most 2,048 `{name, path}` entries. Each exact path is at most 2,048 UTF-8 bytes. Once published, send a new report when that normalized set changes.

Only the [per-Machine Fleet projection](../09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping) exposes local paths. A path is routing metadata, not a Space File or permission to read a file.

## Select or generate a project

Select the first configured choice for the anchor:

- Card: **Card override → Board selection → Workspace default → greenfield**.
- Channel or Agent DM: **Channel selection → Workspace default → greenfield**.

Each root has a stable ID, a unique display name within the project, and a frozen match name taken from the source Machine's report. Existing projects keep their pre-upgrade name as the match name when renamed. Multiple roots can share a match name.

Resolve each root on the target Machine using the same rules in Core and the daemon. An explicit mapping takes priority and is stale when its exact path is absent from the current report. A stale mapping never falls back to automatic matching. Without a mapping, one reported path with the match name is a match, several are ambiguous, and none is missing. If multiple roots resolve to one canonical path, mark every conflicting root as duplicate.

A single-root project can use greenfield if its root is unavailable. A multi-root offer retains its project ID and requires every root on its target Machine; no lower-precedence project or greenfield directory substitutes. An unavailable root set or unsupported runtime settles the attempt with a [dedicated reason](../09-http-ws-cli-and-mcp-contracts.md#local-project-directory-reporting-and-mapping). An authorized human fixes the mapping and retries or explicitly chooses a different eligible Agent.

### Greenfield directories

`greenfield_root` defaults to `~/opt/owlspace` on macOS/Linux and `%USERPROFILE%\opt\owlspace` on Windows. Work or attention anchored to a Workspace, Board, Card, or Channel (including an Agent DM) uses `<workspace-id>/` under that root. Unanchored automation uses `<workspace-id>/runs/<run-id>/`. Use portable immutable IDs as components; create directories as needed and leave local files in place when project settings change.

## Run in the selected project

Before acknowledging receipt, record the project ID, canonical Primary directory, and complete root-ID-to-canonical-path set for multi-root work. A reported path must still resolve to that exact directory. Recheck the whole pin and the authorized route before claim, launch, restart recovery, and live steer. Duplicate canonical paths invalidate the pin. If a multi-root pin becomes unavailable after receipt, the daemon uses the normal claim fences to report `project_roots_unavailable` and does not invoke the runtime.

Resume and live steer require equality of project identity and the pinned directories. Single-root work records the project ID and the Primary root ID when supplied, even for a greenfield fallback. Historical single-root session records without a project identity retain working-directory matching. A project change or root replacement starts a fresh session even when the working directory is unchanged.

For multi-root work, every root ID and canonical path must also match. Addition, removal, remapping, or a changed Primary starts a fresh session. Rename, presentation order, and mappings changed on another Machine leave the session eligible for reuse. The daemon advances the local receipt ledger and thread schemas when they first persist multi-root state. Older binaries reject those future schemas to avoid resuming with fewer directories.

Parallel turns can share the same pinned directory set within runtime capacity. The OS user and the harness's tool policy determine host access.
