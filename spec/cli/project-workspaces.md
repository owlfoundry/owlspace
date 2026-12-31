# Agent folders and local workspaces

An attached Local Daemon Agent has an ordered folder selection owned by its Machine owner. Core stores the selection; the daemon resolves and pins it before accepting a wakeup. The same folder selection applies to Card work, Channel and DM attention, and automation.

## Discover and report folders

The daemon and `owlspace folder list`, `folder add`, and `folder remove` use the same complete Machine inventory. Manual entries in the profile’s `folders.json` (`folders` array) supplement canonical paths read from existing native indexes. Removing a manual entry leaves directory contents intact. Discovery preserves ordered root suggestions where a native index supplies groups; a suggestion grants no authority and has no independent identity.

| Harness         | Sources                                                                                                      |
| --------------- | ------------------------------------------------------------------------------------------------------------ |
| a13n Harness UI | Typed Project YAML/JSON and ordered roots; automatically generated cwd projects contribute directories only. |
| Claude Code     | `.claude.json` projects and the native session index.                                                        |
| Codex           | `config.toml` project keys, named groups and thread cwd in the local state database.                         |
| Antigravity     | Local workspace and project indexes.                                                                         |
| OpenCode        | Project JSON worktrees and the local project table.                                                          |
| Gemini CLI      | `projects.json` paths.                                                                                       |
| Kimi Code       | Local `projects.json` paths.                                                                                 |

Report existing canonical directories and indexed suggestions through [the Machine inventory API](../09-http-ws-cli-and-mcp-contracts.md#local-agent-folders). Exclude the daemon's private work root and its descendants from discovery.

## Resolve and pin a workspace

For a local wakeup, resolve every ordered `folder_key` against the current complete local inventory. Compare the original canonical path exactly; check that the path is absolute, still exists as a directory, is still canonical, and stays outside the private work root. Missing, ambiguous, duplicate, or invalid canonical paths invalidate the whole offer. Return `folders_unavailable` without launching a partial or substitute workspace.

The private built-in directory is `P/workspaces/<machine>/<workspace>/<agent>/work` under the local state root `P`. Create it on demand; switching folders preserves its contents. The selection determines `cwd` and the complete native `additional_dirs` set:

| Selected | `cwd`              | `additional_dirs`        |
| -------- | ------------------ | ------------------------ |
| 0        | Built-in directory | Empty                    |
| 1        | Selected directory | Empty                    |
| 2–64     | Built-in directory | All selected directories |

A shared Harness/lane policy bounds selection, and the daemon checks the actual selected lane (including local overrides) and runtime negotiation. Unsupported multi-root requests fail with `multi_root_unsupported`. See [runtime adapters](runtime-adapters.md#local-execution) for native transport requirements.

Persist `{cwd, additional_dirs}` with canonical additional paths sorted for comparison. A display order edit, new folders revision, or a newer Machine binding leaves an equivalent pin eligible for native resume. A different pin starts a fresh session and cannot steer or interrupt an older active invocation. A physically invalid frozen path can require a stop; a settings edit alone does not.

Parallel turns can use the same pin within adapter capacity. OS and runtime sandbox policies govern access to local files.
