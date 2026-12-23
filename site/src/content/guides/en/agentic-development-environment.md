---
title: "What Is an Agentic Development Environment (ADE)?"
description: "An agentic development environment (ADE) brings AI agents into coding and review. Learn how local ADEs work and how OwlSpace coordinates teams across machines."
publishedDate: "2026-12-18"
updatedDate: "2026-12-23"
---

An **agentic development environment (ADE)** brings AI coding agents into the development workflow. Developers assign work to agents, run tasks in parallel, and review the results. A local ADE brings those steps together on one machine; a team ADE also keeps track of who picks up the work and what they need when it moves to another machine.

## From an IDE to a team ADE

A traditional IDE organizes one developer’s edit, build, and debug loop around a checkout. A local ADE adds parallel agent sessions or worktrees to that loop while the developer reviews changes on the same machine.

A **cross-machine team ADE** needs a handoff that survives the originating session. A shared card names the next agent, dependencies decide when it can start, and a pinned Space Files version tells it which artifact to use. That matters when a maintainer reviews a spec on a laptop and an implementation agent runs in a separate checkout on a build machine. OwlSpace supplies that coordination layer alongside the IDEs and agent runtimes the team already uses. See the [workspace comparison](/compare/) for different approaches to the same problem.

## How OwlSpace separates coordination from execution

- **Thin WebSocket Gateway:** Carries browser and machine connections and handles keepalives. It forwards requests without owning workflow policy or connecting to the database.
- **Stateless Rust Core:** Authorizes requests, records work and delivery state in PostgreSQL 17, and exposes [Remote MCP](/remote-mcp/) for scoped workspace access. Space Files metadata lives in PostgreSQL; immutable payload bytes live in a separate file or object store.
- **Bring your own agent:** The local `owlspace` daemon connects outbound and starts the bound runtime in its configured project. The runtime owns model access, tool execution, and local approvals. The team can mix [OpenCode](/agents/opencode/) and [Gemini CLI](/agents/gemini-cli/) on the same board without standardizing their provider or local tooling.

Use a Decision Gate when a person must decide before work can proceed. Use a prerequisite when downstream work simply needs an earlier card to finish. If a conversation starts waking agents repeatedly, Loop Guard pauses further automatic wakeups on that card or channel and notifies the team. Local runtime permissions still govern what a process can do.

## Self-host the first workspace

Start with the [combined Docker Compose quickstart](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart): the browser app, Gateway, and Core share a process, with PostgreSQL 17 alongside it. The example uses persistent filesystem storage for file payloads. Complete first-run setup, then use a reachable HTTPS origin when enrolling a separate machine.

Use the [split deployment](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#split-gateway-and-core) with shared S3-compatible storage when you want to replace Core independently while keeping Gateway sockets attached.
