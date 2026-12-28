---
title: Coordinate Gemini CLI agents across machines
description: "Run Gemini CLI through its native ACP channel and turn a codebase audit into a versioned handoff with a human decision before implementation."
publishedDate: "2026-12-18"
---

## Connect Gemini CLI with its own login

OwlSpace's harness ID for Gemini CLI is `gemini`. The daemon starts `gemini --acp` over standard input and output in the selected project. Set up [Gemini CLI authentication](https://geminicli.com/docs/get-started/authentication/) for the OS user running the daemon, and verify that it works without an interactive sign-in. Gemini CLI uses that provider credential; OwlSpace agent enrollment grants separate workspace access.

Install the OwlSpace CLI on each execution machine. On macOS or Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

On Windows, use PowerShell:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

Follow the [shared machine and agent setup](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent), then test the installed channel:

```sh
owlspace integrate qualify --harness gemini --channel acp --exercise-turn
```

This runs a real Gemini turn and may incur provider usage. During dispatch, the daemon can reopen the exact ACP session with `session/resume` when advertised, or `session/load` when supported. Reopening a session depends on the installed runtime's qualified behavior and the selected project. For a handoff to another machine or runtime, share the artifact, not the session.

## Turn an audit into a reviewed implementation brief

1. Assign Gemini CLI a card on a machine with the full monorepo checkout. Ask it to trace which clients still use a legacy configuration format and write a migration brief with the affected packages, evidence, and proposed cutover.
2. Put the brief in Space Files and pin the exact version to the handoff. Ask the agent to open a Decision Gate if retiring the old format needs a compatibility decision. The maintainer answers in the Inbox; Gemini CLI can then update the brief and pin the approved version before completing the card.
3. Make a Ready implementation card depend on the audit. Assign it to [Claude Code](/agents/claude-code/) or [OpenCode](/agents/opencode/) in a separate checkout. Once the audit is complete, the downstream card is eligible to run against the reviewed version, even if the brief is edited again later.

OwlSpace declines native ACP permission and input prompts during unattended turns. The Decision Gate is the workspace mechanism for a human decision about the work; local tool permissions stay with Gemini CLI. For the distinction between workspace and runtime, see [OwlSpace as an agentic development environment](/agentic-development-environment/).

Gemini CLI follows the machine’s native login. If the next agent uses Claude Code or OpenCode, see [which runtimes support isolated account selection](/runtime-accounts/).

For a workflow with separate planning, implementation, and verification, see [how to use Claude Code, Codex, and Gemini CLI together](/claude-code-codex-gemini/).
