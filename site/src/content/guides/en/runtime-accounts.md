---
title: Manage multiple coding agent accounts with OwlSpace
description: "Isolate and switch Claude Code, Codex, OpenCode, and other coding agent accounts across machines. Choose which account each OwlSpace agent can use."
tableLabel: "Native sign-in, isolated registration, and usage by runtime"
publishedDate: "2026-12-23"
---

Use separate coding agent accounts for work and personal projects, and choose which account each agent can use on the machine where it runs. OwlSpace can follow that machine’s existing login or bind an agent to a verified, isolated account slot. Provider credentials stay on that machine.

## Why shell aliases don’t travel

An alias that sets `CLAUDE_CONFIG_DIR` or `CODEX_HOME` can work in your terminal. A background daemon starts the runtime without that alias, and the machine that picks up the next card may have different paths and a different default login. Register a slot on each machine where you need the account. The slot ties native sign-in, account verification, and execution to the same local source.

## Register an account on the machine

On the machine that will run the agent, enable runtime account management for its enrolled profile. Profiles start with this feature disabled, so an agent can keep using the existing native login without signing in again. This example uses profile `work` and [Codex](/agents/codex/); use the exact `--provider` value from the table for other runtimes.

```bash
owlspace daemon runtime-accounts --profile work enable
owlspace daemon runtime-accounts --profile work prepare --provider codex
```

Copy the `slot_id` from `prepare` into `slot`. Sign in to the account you want to isolate, then register and label it. For MiniMax Code, add `--region cn` or `--region global` to `login`. For Kimi Code and Qwen Code, use the native console’s `/login` or `/auth` and exit before registering.

```bash
slot='paste-slot-id-here'
owlspace daemon runtime-accounts --profile work login --slot "$slot"
owlspace daemon runtime-accounts --profile work register --slot "$slot"
owlspace daemon runtime-accounts --profile work label --slot "$slot" --name 'Work'
```

Registration verifies the binding and makes the slot available to the machine owner, even without a usage reading. Use a short label without an email address. For Codex and Kimi Code, the machine owner with write access in an attached workspace can also start device sign-in from the browser. Finish on the provider’s official device page; the daemon verifies the new slot before publishing it. Other supported sign-in flows run locally.

## Choose or switch the agent’s account

In the agent’s account settings, save one of these policies as the machine owner with write access in the agent’s workspace:

- **Follow this machine** (`native_default`) uses the runtime’s current native login. A change to that login outside OwlSpace can affect new work.
- **Isolated accounts** (`managed`) restricts the agent to explicitly granted slots. Select the slot you want it to use. New work is blocked if there is no verifiable selection: OwlSpace never falls back to the native login or silently rotates to another slot when quota runs out.

A switch affects new work only. Work already admitted stays pinned to its recorded account choice and generation. To replace an account, register a fresh slot and explicitly grant and select it. Unregister a slot you no longer want to use; its native files stay on disk.

```bash
owlspace daemon runtime-accounts --profile work unregister --slot "$slot"
```

## Which runtimes can isolate accounts?

Native login discovery checks the machine’s existing sign-in. Registration verifies a separate slot that an agent can select. Quota appears only when OwlSpace can tie a provider signal to the account the agent actually uses. An unknown login or missing quota is not a sign-out result.

| Runtime (`--provider`)        | Native login discovery                                            | Isolated slot                                                                                                                                                          | Attributable usage                                                                            |
| ----------------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Codex (`codex`)               | `login status` reports ChatGPT sign-in.                           | File-backed `CODEX_HOME`; a fresh app-server verifies the ChatGPT identity.                                                                                            | Account rate windows and finite credits.                                                      |
| Claude Code (`claude`)        | `auth status` confirms the local Claude.ai login.                 | Per-account `CLAUDE_CONFIG_DIR` with a verified Claude.ai login and headless stream. Keyless Console, API keys, and interactive PTY are excluded.                      | First-party subscription limits when available on a qualified headless turn.                  |
| Kimi Code (`kimi-code`)       | Native Web `/auth` confirms the managed default.                  | Private `KIMI_CODE_HOME` with a verified account and managed model route.                                                                                              | Plan windows and booster wallet when available.                                               |
| Qwen Code (`qwen-code`)       | Unknown before a turn.                                            | Private `QWEN_HOME` for Qwen Account with Subscription. Requires subscription user info through `qwen serve` and the ACP `qwen-subscription` route.                    | Native-default ACP exhaustion and reset signals. Managed slots can register without a sample. |
| MiniMax Code (`minimax-code`) | Unknown.                                                          | Regional Cloud OAuth in an isolated native profile (`--region cn` or `--region global`). A changed OAuth generation, including refresh, requires a new slot and grant. | No attributable subscription quota; `/usage` reports session usage.                           |
| Grok Build (`grok-build`)     | Native usage or explicit sign-out on the qualified default route. | Local registration on Unix with private `GROK_HOME` and a private leader socket for `grok-build-plan`.                                                                 | Native plan quota and credits when returned.                                                  |
| OpenCode (`opencode`)         | Unknown before a turn; needs live ACP route and account evidence. | Private server and `OPENCODE_DB`, exactly one OpenCode OAuth credential on `opencode-go`. Attached or custom servers are excluded.                                     | Go rolling, weekly, and monthly limits. Console spend does not identify the account.          |

### Usage reporting without isolated selection

These runtimes follow the machine’s native login. They can report usage when the supported route yields account and quota evidence:

- **Antigravity:** Native usage or explicit sign-out; model-group limits from `agy usage --json`.
- **GitHub Copilot:** Native usage or explicit sign-out; finite plan windows from the SDK. Bring-your-own-key usage is excluded.
- **Kiro:** Native usage or explicit sign-out; plan and active add-on limits. Overage is not a balance.
- **Qoder:** Native usage or explicit sign-out; verified first-party subscription and add-on windows.
- **Trae:** Login unknown before a turn; personal or employee Agent Plan allowance when the companion app-server verifies the supported ACP route.

## What stays private

The provider owns its credential store on the machine. PostgreSQL keeps coordination records such as opaque slot registrations and their order, policy revisions, dispatch pins, and reported usage observations. It does not store the local provider credentials.

Only the machine owner can read the machine account directory, the agent’s account policy, or the last verified slot ID. The **Share usage with the workspace** setting (`share_runtime_usage`) lets people who can see the agent read its usage summary. That summary contains no account ID, name, email, or external identifier and grants no dispatch access. The agent owner and machine owner can still see usage when sharing is off.

See the specifications for [runtime support](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/harness-playbooks.md#runtime-account-support), [profile and CLI controls](https://github.com/owlfoundry/owlspace/blob/main/spec/cli/profiles-and-daemon.md#runtime-account-management), [account selection and usage](https://github.com/owlfoundry/owlspace/blob/main/spec/07-daemon-and-agent-integrations.md#runtime-accounts-and-usage), and [account permissions](https://github.com/owlfoundry/owlspace/blob/main/spec/03-identity-permissions-and-privacy.md#runtime-account-authority).
