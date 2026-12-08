# Local project workspaces

Pick a project on the Board and let the Agent work there. The daemon finds existing projects on the Machine; the PWA offers a visible greenfield directory when no project is selected. Several runs can work in the same directory, just as several people can.

| Step     | What happens                                                                                              |
| -------- | --------------------------------------------------------------------------------------------------------- |
| Discover | The daemon finds installed harnesses and likely project roots on startup and reload.                      |
| Share    | The Machine Owner chooses which projects each attached Workspace can see and whether to show their paths. |
| Select   | An authorized editor selects a Board default or a Card override in the PWA.                               |
| Run      | The daemon resolves the selected project locally and admits the invocation under its runtime capacity.    |

## Discover and share projects

Use project-directory metadata from supported Codex, Claude Code, a13n Harness UI, and OpenCode local history formats, plus optional operator-configured scan roots. Keep discovery bounded. Read only directory metadata; skip unsupported formats and do not ingest prompts, transcripts, or credentials. A discovered project is a suggestion, not a grant. Give each catalog entry an opaque Machine-scoped ID that survives refresh without reusing it for another directory. Sync availability and the catalog through the [Machine contract](../09-http-ws-cli-and-mcp-contracts.md#local-project-catalog-and-execution-settings).

The Machine Owner sees the full catalog for that Machine in the PWA, including absolute paths. Share each project explicitly with an attached Workspace. The default shared view exposes a project name/slug (never a full path) and availability; the Owner may explicitly include the path for authorized Workspace project readers. A dispatch grant, project selection, or Workspace admin role does not expose the owner's private catalog. No project paths appear in wakeups, Board/Card status, events, diagnostics, or Agent bootstrap. Project sharing and path visibility follow the [two-plane permission model](../03-identity-permissions-and-privacy.md#two-permission-planes-and-rbac-evaluator).

## Select or generate a project

Resolve execution in this order: Card override, Board selection, then the Machine's greenfield directory for that Workspace and Board. The PWA can suggest a shared project by name, but a suggestion does not select it. An explicit selection that has disappeared, was unshared, or cannot run on the chosen Machine reports `project_unmapped`; ask the operator to repair it or select a different project. No implicit fallback may reroute an explicit selection. An unanchored automation uses the Workspace default or its generated run directory. A notification adapter that starts a managed turn uses the explicitly configured Workspace default; non-executing alert redemption needs no project.

The default greenfield path is `~/OwlSpace/<workspace>/<board>/`; an operator may choose another visible root. Use stable, path-safe segments (the Workspace segment distinguishes Organization and deployment) and keep generated paths under the configured root. Unanchored automation uses `<workspace>/runs/<run>/`. Create a generated directory on demand and reuse it across retries and Agent changes on the same route and Machine. Never derive segments from Card titles or use the daemon's working directory as a fallback.

Selections change routing, not files. Moving a Card or changing its project leaves its files in place. Local edits stay local unless explicitly shared through authorized [Space Files](../06-space-files-and-cli-access.md) operations.

## Run in the selected project

Resolve the frozen logical route to a permitted directory before acknowledging the receipt. Pin that route and selected directory on the receipt. Revalidate the selected project and path before launch, resume, or shared-server reattachment. A revoked share, edited selection, or redirect does not retarget an accepted invocation. Stop further input to an invocation whose share is revoked; use the native stop path and report uncertainty separately. For a shared server, verify that the authenticated runtime executes in the selected local project. An unverified or remote filesystem is not a local project route. A changed project or directory creates a fresh [executor context](../07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates).

Admit parallel runs on the same directory subject to global and per-runtime capacity. Use project instructions, Git worktrees, or separate subfolders when independent edits need isolation. Directory selection sets the starting project; the actual host access is bounded by the [execution trust policy and runtime environment](runtime-adapters.md#execution-trust). Use separate OS accounts or execution environments where local projects require isolation from each other. A Core claim fence cannot stop a local process or undo local edits.
