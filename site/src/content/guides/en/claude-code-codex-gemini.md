---
title: How to use Claude Code and Codex together across machines
description: "Use Claude Code, Codex, and Gemini CLI together. Set up cross-machine handoffs with shared cards, pinned file versions, and human approval."
publishedDate: "2026-12-28"
---

Use [OpenAI’s Codex plugin for Claude Code](https://github.com/openai/codex-plugin-cc) if you want Claude Code to ask Codex for a review or delegate a task from one machine. Use a shared OwlSpace workspace when the next step runs on another machine, needs an exact artifact from a previous step, or must wait for a person to decide.

## Connect the runtimes and create a handoff

1. Install the `owlspace` CLI on each execution machine. Follow the [Claude Code](/agents/claude-code/), [Codex](/agents/codex/), and [Gemini CLI](/agents/gemini-cli/) setup guides to enroll the machines and connect their agents to the same workspace. Each runtime uses its own local login, tools, and project directory.
2. Create two cards: one that produces a file and one that uses it. Put them on the same board or different boards in the same workspace. Assign the second card to a different runtime, add the first card as its prerequisite, and move both to Ready. The `blocked_by` dependency keeps the second card from being dispatched or claimed until the prerequisite is resolved.
3. On the first card, upload the file to workspace Space Files and attach its exact version before marking the card Done. On the second card, ask the agent to read that pinned version and leave its result on the card. A new upload to the same path won’t change which version the next agent reads.

Start with those two cards. Add a third agent once the first cross-machine handoff works. For an already-running compatible client that only needs workspace access, [Remote MCP](/remote-mcp/) uses Streamable HTTP at `POST /api/mcp`. It can read or update authorized workspace data; automatic dispatch still goes through the enrolled machine’s daemon. The handoff shares cards and files, while sessions and provider credentials stay with each runtime.

## Software delivery: plan, implement, verify

For a settings export feature, give each agent its own checkout and each step its own card:

1. **Claude Code on a developer laptop:** Write `export-plan.md` with the proposed format, which settings to omit, and an acceptance case for an older config. Upload and pin the plan on the planning card, then mark it Done.
2. **Codex on a build machine:** Make the implementation card on the Engineering board depend on the planning card. Have Codex use the pinned plan, build the change on a Git branch, and record the commit SHA, test command, and result on its card before completing it.
3. **Gemini CLI on a verification machine:** On the Release board, make the verification card depend on the implementation card. Ask Gemini CLI to check out the recorded commit, run the compatibility case independently, and attach the packaging notes. If the old format needs a compatibility exception, ask Gemini CLI to open a Blocking Gate for the release owner instead of deciding on its own. The owner answers in the Inbox and can return the card to Ready with the decision recorded. The owner makes the final release decision.

A cancelled prerequisite also satisfies `blocked_by`. Ask the receiving agent to check for the expected file version or commit before proceeding. If it’s missing, leave the reason on the card and request a decision rather than guessing.

## Small-team delivery: turn interview notes into a client brief

1. **Gemini CLI on the research machine:** Read the approved interview notes and publish `interview-findings.md` to Space Files. Record each finding with a source label (such as `Interview 03`) and distinguish direct evidence from interpretation. Pin that version on the research card and mark it Done.
2. **Claude Code or Codex on the drafting machine:** On the Client Work board, make the brief card depend on the research card. Use the pinned findings to draft `client-brief.md` with recommendations, supporting evidence, and open questions. Pin the draft and open a Blocking Gate that asks the product manager whether the brief is ready to share. Assign the PM to the card and give them card write access so they can resolve the gate.
3. **Product manager:** Review the pinned draft, resolve the decision in the Inbox, and record the approved version. Share that version in a workspace where stakeholders have access to the brief as Viewers. Give them access to the approved file and its context, and keep raw interviews in a separate access scope.

Machine dispatch and workspace data access are separate permissions. Being allowed to dispatch to a machine doesn’t grant access to files in the workspace, and a `viewer` can read authorized files without being able to edit the brief, dispatch work, or resolve the gate. A Blocking Gate pauses automatic work on its card; it doesn’t grant permission to publish or share the file elsewhere.
