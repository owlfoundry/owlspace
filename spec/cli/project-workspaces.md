# Local project workspaces

The daemon reports local project directories for its Machine. The PWA uses that list to select projects on Workspaces, Boards, Cards, public and private Channels, and Agent DMs. A Machine without a matching directory can start work in a visible greenfield directory.

## Discover and report projects

On startup and reload, the daemon discovers local projects from the Codex `[projects]` table keys, OpenCode per-project `worktree` metadata, and a13n Harness UI project resource `roots`. For installations with no unambiguous directory metadata, including Claude Code, use `scan_roots` or [`owlspace project add`](commands.md). `scan_roots` is a list of absolute directories in the daemon's local `config.toml`; the daemon discovers Git worktrees inside those roots without reading their contents.

Discovery checks directories up to eight levels below each scan root and inspects at most 16,384 entries across sources. Skip symlinks, reparse points, oversized metadata files, and unsupported formats. Leave prompts, transcripts, and credentials unread. Canonicalize and deduplicate paths, prefer manual entries, and publish at most 2,048 `{name, path}` entries. Each exact path is at most 2,048 UTF-8 bytes. Once published, send a new report when that normalized set changes.

A workspace-scoped project read exposes paths only for Machines the caller is authorized to view in that Workspace. Project paths are Machine-local metadata, not Shared Files or permission to read a file.

## Select or generate a project

Select the first configured choice for the anchor:

- Card: **Card override → Board selection → Workspace default → greenfield**.
- Channel or Agent DM: **Channel selection → Workspace default → greenfield**.

On the target Machine use the explicitly mapped path, or the unique available directory with the matching project name. The PWA can set the mapping when an authorized user selects a directory and can disambiguate duplicate names by path. If the highest-priority project is missing, ambiguous, or unavailable on the target Machine, use greenfield. Do not switch to a different logical project from a lower-priority setting.

### Greenfield directories

`greenfield_root` defaults to `~/opt/owlspace` on macOS/Linux and `%USERPROFILE%\opt\owlspace` on Windows. Work or attention anchored to a Workspace, Board, Card, or Channel (including an Agent DM) uses `<workspace-id>/` under that root. Unanchored automation uses `<workspace-id>/runs/<run-id>/`. Use portable immutable IDs as components; create directories as needed and leave local files in place when project settings change.

## Run in the selected project

Before acknowledging receipt, resolve and record the actual directory. Recheck that directory and the authorized route before claim and launch; a stale route settles the receipt without silently changing directories. The selected directory is the subprocess working directory. Parallel turns can use the same directory within runtime capacity. The OS user and the harness's own tool policy determine host access.
