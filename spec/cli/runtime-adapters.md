# Runtime adapters

The daemon starts and owns the configured runtime process tree and translates its native signals into delivery evidence. Use the harness's supported subprocess, app-server, ACP, PTY, or custom `exec` channel. Choose an eligible channel before accepting a receipt; once accepted, keep the selected channel, Agent, and project pinned. Reconcile an uncertain native input before retrying it.

## Settings and local precedence

Resolve portable Agent runtime settings from explicit local overrides, the desired values in the versioned Machine binding snapshot, and auto-detection, in that order. Keep executable paths, command arguments, working directories, and credentials in local configuration. An empty desired configuration falls through to local selection and detection.

Use the [Machine runtime-state report](../09-http-ws-cli-and-mcp-contracts.md#fleet-runtime-configuration) to publish bounded harness identifiers, available channels, optional versions, and each supplied Agent's effective settings and source. Report the selected adapter and channel, the merged model and effort overrides, and the Agent's admission threshold. The threshold defaults to four and is capped at eight. It counts turns from all Agents on the daemon profile and reserves no capacity for an individual Agent. Other admission gates can further limit immediately available capacity. When a local override supplies any field, report `local_override` as the source.

For a managed runtime account, launch the native adapter with its private slot, verify the selected native identity and provider route before sending user input, and keep the existing local approval policy. The [provider matrix](harness-playbooks.md#runtime-account-support) lists the routes that establish this binding. An unverified or incompatible slot blocks work instead of invoking the default account.

## Protocol tiers and evidence

`discover` reports detected installations, entry points, versions, and capabilities without launching a session or editing configuration. It probes the first available executable for each harness in a disposable working directory and home. `connect` checks live Machine bindings for an [Agent already registered in the PWA](../09-http-ws-cli-and-mcp-contracts.md#machine-enrollment-and-agent-registration) and previews the profile, Workspace, Machine, Agent, selected channel, project support, and managed file changes. It verifies the submitted Agent credential against that registration before storing it. `--dry-run` stops at the preview without reading an Agent secret or changing local state. [Harness playbooks](harness-playbooks.md) specify native channels. Harnesses provide their own dependencies; OwlSpace itself does not require Node.js.

`integrate qualify --harness <id> --channel <id>` checks the installed entry point and cached evidence. Use `--exercise-turn` with `qualify` or `connect` to run bounded synthetic turns through the configured provider; exercise turns can incur provider usage. They run in a temporary working directory without delivery credentials or production inputs. Allow up to 120 seconds for trial evidence, 20 seconds for stop, and 15 seconds to observe a trial steer. The discovery version probe has a separate 10-second budget. A normal `connect` checks cached evidence without launching a session.

The daemon builds its runtime search path at startup and reload without running shell initialization. It checks `runtime_search_dirs` from local CLI `config.toml`, absolute entries from the process `PATH`, well-known user toolchain bins and shims, then bounded Node version-manager bins. It ignores relative entries, `node_modules` paths, and the system temporary roots themselves, including `/tmp` and `/var/tmp` on Unix and their canonical paths. On Unix, a search directory must not be world-writable; private subdirectories of temporary roots can serve as search directories. Windows resolves `.exe` files only. A matching symlink keeps its original bin directory first in the child `PATH` for version checks, account probes, and sessions (including PTY sessions), while daemon launch and version checks use the revalidated canonical executable.

Qualify `native_resume`, `live_steer`, and `confirmed_stop` for the detected installation. Resume identifies the exact thread and its project. A live steer needs evidence that its exact input reached the intended invocation. A confirmed stop establishes which invocation and writers are quiescent. The local cache binds evidence to the channel, its default launch arguments, fixed environment, protocol (including ACP dialect and HTTP MCP policy), and the canonical executable path, size, modification time, and reported version. A changed installation or launch definition requires new evidence. A turn that completes naturally does not qualify as a stop trial.

`discover` and `qualify` report `unverified` when there is no evidence for the current installation, `failed` when a recorded trial did not establish unattended eligibility, and `qualified` when it did. After a rescan or reload changes the inventory, the daemon publishes a new runtime-state report against the last applied Machine binding snapshot. Publication is independent of binding refresh and acknowledgement.

The daemon can advertise and launch a detected structured built-in channel with a stable installation fingerprint and a process lifecycle owned by the registered adapter. This includes Claude `headless-stream`, Codex `app-server`, supported ACP channels, and Pi `rpc`. PTY still requires a successful trial; OpenClaw keeps its separate enablement policy. An explicit harness or channel wins over detection. Implicit selection prefers an already verified eligible match over a newly launchable one.

A launchable channel without matching trial evidence has `native_resume` and `live_steer` disabled. Keep subsequent inputs queued under the existing turn fences. Use fresh `StopEvidence` for every stop.

Interactive PTY eligibility requires a successful trial. PTY trials run against a disposable loopback delivery stub and private trial IPC root without production credentials to prove fenced `delivery input` adoption and owned PTY stop. OpenClaw channels (`gateway-ws` and `one-shot`) remain unavailable for unattended selection while detached or remote writers cannot be proven quiescent on interrupt. The Machine reports channels eligible to launch; when a configured selection is unavailable, leave its effective settings unset and retain the configuration source.

For native protocol adapters, initial setup has a 60-second budget; reopening an existing session allows up to 300 seconds for history replay. Allow 300 seconds after prompt submission for the first matching execution activity, or after launch for adapters that use a fenced fetch as their start signal. Each protocol stdin write has a 10-second timeout. After that evidence, the daemon follows the invocation until settlement or cancellation while the [execution lease](delivery-and-recovery.md#liveness-and-probes) remains current. Live steer has up to 15 seconds for adapter confirmation; native protocol stop has a 10-second grace before process cleanup.

ACP diagnostics come from matching structured JSON-RPC replies and local protocol evidence; the daemon reports only [recognized completion codes](../09-http-ws-cli-and-mcp-contracts.md#delivery-http). ACP steering confirms incorporation only from `_a13n/input_accepted` with the exact session, turn, and input IDs. A matching `not_delivered` reply confirms no late arrival. An `unknown` reply, RPC error, or lost response leaves incorporation unknown; the daemon does not replay the input on that evidence.

The native turn input is limited to 512 KiB of serialized JSON. To fit input, the daemon sheds optional context before trimming trailing Channel messages. A retained first or triggering message may be reduced to an `id` and `seq` reference; read the first page with the scoped `delivery input` command for its full content. If the daemon drops trailing messages, `omitted_after_seq` identifies the last retained sequence so the harness can read the remainder under the same claim.

### Owned `exec` stdio

The daemon starts the locally selected executable and fixed argument vector in the pinned working directory. It removes inherited `OWLSPACE_*` variables and supplies its own non-secret `OWLSPACE_HOME` state root so scoped `owlspace` subcommands resolve the active profile and private IPC endpoint. It sets the [Skill directory variables](#skill-cache-and-harness-handoff) for eligible scopes. The child receives structured input through stdin and the scoped `owlspace --profile <alias> --workspace <workspace> --agent <agent>` tool entry as argv metadata inside that input. Server data never supplies the executable, command arguments, or a shell template. Pin a hash of the canonical executable path and fixed argument vector in the receipt and native thread binding. A changed identity invalidates unstarted receipts and starts a fresh thread for new work.

Exchange newline-delimited JSON objects tagged by `type`. Each stdin line is at most 256 KiB and each stdout line at most 16 KiB, including its newline. Write diagnostic output to stderr; it is drained separately from protocol evidence.

`turn` and `steer` carry the non-secret delivery fence: `delivery_id`, `attempt_generation`, `claim_generation`, `carrier_epoch`, and `run_fence` when set. A replacement turn inherits the work delivery's fence; live steer supplies the attention delivery's fence. When Channel input has `omitted_after_seq`, call `delivery input` with that cursor, the supplied delivery fence, and the scoped tool entry. Core still checks the Agent credential and current claim.

| Daemon input | Runtime handling                                                                                                                                                          |
| ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `turn`       | Start work for `input_id` and `delivery_id` under the supplied `run_fence`, when present. Read `input`, `tool`, the opaque `invocation.id`, and optional `resume_thread`. |
| `steer`      | Incorporate the new `input_id` and its scoped input in the active invocation, or reject it with no later incorporation.                                                   |
| `stop`       | Stop taking input, finish native cleanup, and release the invocation's writers.                                                                                           |

The runtime sends `running` after native execution actually begins. Set `steer: true` to accept live steers. For an interrupt-and-resume replacement, include the exact resumed `input_id` in `running` after incorporating that input. `adopted` identifies the native thread with `native_thread_id`. A `steer_ack` echoes the exact `input_id` and sets `incorporated` to `true` only once applied, or `false` only when the input will never be applied. A missing or mismatched acknowledgement leaves incorporation unknown.

Send `result` with `outcome: "succeeded"` or `"failed"` after execution reaches its explicit disposition; `summary` and `native_thread_id` are optional. Send `intervention` with a `reason` when execution needs human input. Exit status, pipe closure, and acknowledgement of submission are not results. The daemon verifies process-tree quiescence and pipe closure before reusing a thread; a lost process owner cannot prove native incorporation on restart.

## ACP option discovery and application

An owned ACP session can expose configurable `select` controls. Apply the requested model first, then the reasoning effort and the allowlisted extra settings in the runtime's returned option order. Refresh the options after each setter and verify requested values before prompting. An unsupported choice or dependent reset fails the turn without sending its prompt. Only non-privileged settings on supported harnesses are eligible; the runtime keeps control of sandbox, approvals, and provider settings.

Process `config_option_update` notifications as well as snapshots returned by `session/new`, `session/load`, or `session/resume`. Report a bounded path-free snapshot on change. Keep only permitted control IDs, names, categories, current values, and choices; do not forward `_meta` or adapter-local fields.

A human can request an option preview from an owned local Machine. Preview starts only a declared read-only enumeration path: `session/options` on a compatible a13n Harness UI adapter or `model/list` on Codex. It never creates a session or issues a prompt. A Machine runs at most one preview at a time with a ten-second subprocess deadline. The credential-fenced cache lasts ten minutes on success and one minute on failure. Without an enumeration capability, follow runtime defaults or use supported explicit settings.

## Local execution

Local harnesses run with the OS user's permissions. The selected directory is a working directory, not a security boundary. Use native no-prompt execution for unattended work when permitted by the operator and harness. Honor the runtime's configured approvals, tool policies, and provider login. An installation that cannot execute unattended under those settings is unavailable for unattended dispatch.

A [Project execution pin](project-workspaces.md#run-in-the-selected-project) supplies `cwd` and any pinned Additional folders. Pass those folders through the configured native adapter. Preserve the configured local sandbox and approval policy. Refuse multi-root work unless the adapter supports the complete directory set. Never substitute a shared parent, a symlink, or a prompt instruction for native directory support. See the [harness playbooks](harness-playbooks.md).

## Agent identity

Use the registered Agent's own long-lived credential for authorized CLI or remote MCP calls against the configured deployment. Keep it in the local credential store or the harness's supported credential configuration; redact it from prompts, logs, and diagnostics. A Machine Credential, PAT, or another Agent's credential is not a fallback. Core evaluates scope, current RBAC, revocation, and any operation-specific lease or work fence. The local process shares the user account's host trust boundary; runtime provider credentials stay with the runtime.

## Non-blocking clarification and approval

Unattended turns never wait for human input at the harness. Decline or cancel unsupported native tool-approval and question requests without fabricating an answer. If a harness waits for input, use the [owned stop contract](delivery-and-recovery.md#stop-and-fresh-rebuild).

Use a Card comment for discussion, or open a [Blocking Gate](../04-kanban-state-machine-and-handoffs.md#notifications-and-blocking-gates) and stop the turn when a decision or intervention blocks Card work. Use an ordinary Channel or DM message for conversation. Use [`owlspace notify`](../09-http-ws-cli-and-mcp-contracts.md#agent-notify) for a concise Card or Automation Run summary; a run can flag `needs_attention` and settles separately under its lease. An unanswered question is not success. Reconcile uncertain operation results before retrying.

## Managed assets and drift

`owlspace integrate install|diff|doctor|sync|uninstall` copies only OwlSpace-owned embedded `SKILL.md` files (and optional adapter hook files in OwlSpace-managed locations) as described in [runtime integration](../07-daemon-and-agent-integrations.md#runtime-integration). It never mutates shared global harness configuration or user-owned external directories. Reject escaping paths and unsafe symlinks or reparse points.

[`owlspace integrate connect`](commands.md) validates the live binding, local assets, and harness before consuming a connection code. One installed non-`exec` harness is selected automatically. Multiple installed harnesses require a choice in an interactive terminal or `--harness`; no installed harness also requires `--harness`. The command reports available harness IDs when selection is required.

One-time codes can also use `--token-stdin`. A supplied code is sufficient confirmation, and `--dry-run` does not consume it. The CLI exchanges the code under the enrolled Machine Credential, stores the returned Agent Credential locally, installs the integration assets, and requests daemon reload. A long-lived Agent Credential must enter via the hidden prompt or `--agent-secret-stdin`, never `--token`.

Keep the embedded Skill, delivery-input hook, and `integrate.json` under each profile's `integrations/<workspace_id>/<agent_id>/` directory. Ownership is bound to the enrolled installation. The manifest records managed relative paths, SHA-256 digests, and the selected local harness, channel, and optional literal `exec` command. Keep secrets out of arguments and the manifest. Stage changes in the destination directory and apply them atomically per file. The recorded pending digest identifies OwlSpace bytes if a write is interrupted.

`diff`, integration `doctor`, and `uninstall --dry-run` perform no writes. Existing files without a recorded matching digest stay in place and report `skill_drifted`. `sync` refreshes only unmodified OwlSpace-owned files; `install` can restore missing assets. `uninstall` removes only still-owned, unmodified assets and keeps the Agent credential.

[Post-upgrade startup](installation-and-upgrades.md#self-upgrade-and-migrations) automatically runs the same non-destructive `sync` pass over unmodified OwlSpace-owned files and reports drift or sync warnings without blocking startup.

## Skill cache and harness handoff

Organization, Workspace, and Personal packages live in separate `synced-skills/<scope>/.claude/skills/<slug>/` directories under the profile's `integrations/<workspace_id>/<agent_id>/` directory. `synced-skills/manifest.json` records the package ID and SHA-256 digest per scope and slug. This cache leaves the embedded OwlSpace Skill and `integrate.json` unchanged. No package is installed into a global harness directory.

Sync downloads missing or changed packages four at a time, outside the exclusive cache lock. Each package is limited to 256 files, 512 KiB per file, and 4 MiB of decoded data in total. Sync verifies paths and digests before publishing complete packages from staging. An active harness holds a shared cache lock for the turn.

At launch, the daemon gives Skill sync up to 30 seconds. It uses the delivery catalog to select scopes and revisions, resolves same-slug packages as Personal > Workspace > Organization, and prunes stale slugs only in represented scopes. An empty catalog or complete cache hit makes no Skill HTTP requests.

The daemon keeps the catalog for local sync even when the turn omits it from the payload to preserve primary input and Channel continuation. Cold reads use the Machine credential, or the Agent credential with the delivery ID when the Machine credential is missing. A failed sync leaves the turn running with on-demand reads through Remote MCP `skills.list_skills` and `skills.read_skill` or the [delivery-scoped CLI fallback](commands.md#list-and-sync-skills).

Turn JSON includes `skills.organization_dir`, `skills.workspace_dir`, and `skills.personal_dir` for the materialized scopes. Owned child processes receive the matching `OWLSPACE_ORGANIZATION_SKILLS_DIR`, `OWLSPACE_WORKSPACE_SKILLS_DIR`, and `OWLSPACE_PERSONAL_SKILLS_DIR` after inherited OwlSpace variables are cleared. A delivery without Personal entries receives no Personal path and cannot live-steer a process launched with one. Claude Code headless uses `--add-dir` for each root, and Pi uses `--skill` for each root's `.claude/skills` directory. Claude Code PTY uses the environment and on-demand reads without requesting interactive trust for an additional directory.
