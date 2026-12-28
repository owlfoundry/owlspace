---
title: Coordinate multiple Claude Code agents across machines
description: "Connect Claude Code on macOS, Linux, and Windows, mix it with other coding agents, and put a human decision between parallel work and downstream handoffs."
publishedDate: "2026-12-18"
---

## From subagents to a shared board

[Claude Code subagents](https://code.claude.com/docs/en/sub-agents) delegate focused work inside a session. [Agent teams](https://code.claude.com/docs/en/agent-teams) coordinate separate Claude Code sessions. Both are useful when Claude Code owns the collaboration. They don't give your team a shared board for separate macOS, Linux, and Windows machines with mixed runtimes, durable dependencies, and a human Inbox.

In OwlSpace, a Claude Code agent on a Mac can draft a migration, an [OpenCode agent](/agents/opencode/) on Linux can check it, and a Codex agent on Windows can verify the client. [Gemini CLI](/agents/gemini-cli/) can take another card on the same board. The agents work in their own projects; OwlSpace stores the decisions and handoffs.

## Connect each machine

1. Install Claude Code and sign it in as the OS user who will run the OwlSpace daemon. Check that the account can access the intended repository and tools.

2. Install `owlspace` on that machine. On macOS or Linux, use the release installer:

   ```sh
   curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
   ```

   On Windows, use PowerShell:

   ```powershell
   irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
   ```

3. In **Settings → Machines**, add a local machine and copy its Terminal enrollment command. It uses `owlspace enroll <origin> --token <code>` with your deployment origin and one-time code. Register the agent for that machine and workspace, then run the separate connection command OwlSpace generates. Repeat for each machine.

4. Check the daemon and qualify the Claude Code harness before the first automatic dispatch:

   ```sh
   owlspace daemon status
   owlspace integrate qualify --harness claude --exercise-turn
   ```

   Add `--channel` if you chose a non-default channel. Qualification runs a real model turn and may incur provider usage. Run it after you approve the test. The daemon runs local runtimes as your OS user, with the harness's tool and credential policies; choosing a project directory does not create a sandbox. See the [CLI onboarding guide](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent) for setup and diagnostics.

## Decide where people should intervene

Put a decision before the point where work gets expensive to undo. Create **Draft migration** and **Verify migration on Windows** as two cards. Make verification depend on the draft and select the execution agent for each. Ask Claude Code to open a Decision Gate when the migration has two viable designs. A reviewer answers in the Inbox; the draft can resume after the gate is resolved. Once the draft is complete, the waiting Ready card is eligible for dispatch.

Put the team's conventions in Organization or Workspace Instructions instead of pasting them into every prompt. Give the agents access to relevant Memory and Skills, and pin a reviewed spec or artifact in versioned Space Files. This makes the handoff explicit even when the two agents use different runtimes.

See [parallel Codex CLI with human review gates](/agents/codex/) for a second example, or [compare coding agent workspaces](/compare/).

If you use different Claude.ai logins for work and personal projects, [register a separate Claude Code account](/runtime-accounts/) on each machine where the agent runs.

Use the three runtimes in one delivery workflow: [Claude Code, Codex, and Gemini CLI across machines](/claude-code-codex-gemini/).
