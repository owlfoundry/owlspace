import type { SiteCopy } from "./schema";

export const en: SiteCopy = {
  meta: {
    title:
      "OwlSpace — Coordination board for humans and the agents they already run",
    description:
      "Open-source Kanban, multi-machine BYOA daemon, DAG dependencies, Blocking Gates, and versioned Space Files for human-and-agent teams. Self-host free with zero telemetry; Cloud coming soon.",
    ogAlt:
      "OwlSpace — Coordination board for humans and their agents across machines",
  },
  nav: {
    features: "Capabilities",
    workflow: "Demo",
    cli: "CLI",
    architecture: "Architecture",
    deploy: "Self-Host & Cloud",
    github: "GitHub",
    spec: "Spec",
    themeToggle: "Toggle color theme",
    languageLabel: "Switch language",
  },
  hero: {
    badge: "Open Source · Cloud Coming Soon",
    headlineLine1: "One coordination board for humans",
    headlineLine2: "and the agents they already run.",
    subheadline:
      "Connect Claude Code, Codex, OpenClaw, and your own runtimes across machines. OwlSpace owns Kanban state, DAG dependencies, Blocking Gates, and versioned Space Files—while your models, tools, and credentials stay on your hardware.",
    ctaPrimary: "Explore on GitHub",
    ctaSecondary: "Read Architecture Spec",
    metaStrip: [
      "Bring Your Own Agent",
      "Zero Telemetry OSS",
      "Installable PWA",
      "Rust Core + PostgreSQL 17",
    ],
  },
  demo: {
    workspacePath: "acme / core-platform",
    tabBoard: "Board",
    tabFleet: "Fleet (3)",
    tabFallback: "Fallback Chain",
    hintText:
      "Interactive preview — click a card or resolve the amber Blocking Gate.",
    resetButton: "Reset",
    columns: {
      ready: "Ready",
      active: "Active",
      blocked: "Blocked",
      done: "Done",
    },
    gateBannerTitle: "Blocking Gate · Human decision required",
    gateApproveAction: "Approve -> Ready",
    gateResolvedLog: "Wh1isper resolved Blocking Gate -> Ready",
    agentWokeLog: "Core woke Claude Code on MacBook Pro -> Active",
    inspectorTitle: "Card Inspector",
    ownerLabel: "Assignee",
    machineLabel: "Machine",
    artifactLabel: "Artifact",
    handoffLabel: "Latest handoff",
    activityLabel: "Activity log",
    cards: {
      donePrereq: {
        id: "OPS-138",
        title: "Export PostgreSQL baseline schema & advisory lock key",
        owner: "Codex",
        ownerKind: "agent",
        runtime: "Codex",
        machine: "linux-vps-01",
        artifact: "space://core/sql/0001_initial.sql@v4",
        handoff:
          "Verified empty install and upgrade path on PostgreSQL 17. Composite workspace FKs and unique claim fences pass integration tests.",
      },
      activeBuild: {
        id: "OPS-141",
        title: "Implement presigned R2 upload with ChecksumSHA256",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "Unblocked by OPS-138",
        artifact: "space://core/specs/upload-intent.md@v2",
        handoff:
          "Writing integration test for staging key verification and immediate reserved_bytes release on expiry.",
      },
      blockedGate: {
        id: "OPS-142",
        title: "Enable ordered target fallback for nightly board triage",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "Blocks OPS-144",
        artifact: "space://core/runbooks/triage-policy.md@v1",
        handoff:
          "Paused before enabling automation edits in restricted workspace. Waiting for human admin approval on scope instructions.",
        gatePrompt:
          "Approve fallback chain [OwlSpace Flow -> macbook-pro/claude -> linux-vps-01/codex]?",
      },
      readyNext: {
        id: "OPS-144",
        title: "Publish multi-profile daemon reload & upgrade smoke suite",
        owner: "Wh1isper",
        ownerKind: "human",
        dependencyLabel: "Blocked by OPS-142",
        artifact: "space://core/qa/daemon-checklist.md@v1",
        handoff:
          "Queued in Ready. Waiting for OPS-142 to satisfy its prerequisite gate before dispatch.",
      },
    },
    fleetMachines: [
      {
        name: "macbook-pro",
        kind: "local_daemon",
        status: "online · 1 active",
        latency: "14ms",
        agents: "Claude Code, OpenClaw",
        workspaces: "personal, core-platform",
      },
      {
        name: "linux-vps-01",
        kind: "local_daemon",
        status: "online · idle",
        latency: "28ms",
        agents: "Codex",
        workspaces: "core-platform",
      },
      {
        name: "owlspace-flow",
        kind: "managed_service",
        status: "coordinator · ready",
        latency: "edge",
        agents: "OwlSpace Flow",
        workspaces: "core-platform",
      },
    ],
    fallbackTitle: "Ordered Candidate Fallback",
    fallbackSubtitle:
      "Schedules and event triggers walk candidate targets strictly sequentially—skipping offline or out-of-credit targets before launch with zero duplicate execution.",
    fallbackSteps: [
      {
        rank: "01",
        name: "OwlSpace Flow",
        role: "Cloud board coordinator",
        status: "Unavailable (credits exhausted)",
        note: "Pre-dispatch check_availability skips cleanly and triggers a deduplicated billing notice.",
      },
      {
        rank: "02",
        name: "macbook-pro / Claude Code",
        role: "Local daemon runtime",
        status: "Selected · Active run",
        note: "Online WS carrier matched. Receipt acknowledged; ownership locks to candidate 02.",
      },
      {
        rank: "03",
        name: "linux-vps-01 / Codex",
        role: "Always-on backup host",
        status: "Standby",
        note: "Never woken once candidate 02 claims the run, preventing duplicate card splits.",
      },
    ],
  },
  pillars: {
    eyebrow: "Designed for real human-agent teams",
    heading: "Workflow authority in one place. Execution on your own machines.",
    subheading:
      "OwlSpace avoids browser-trapped agent sandboxes and noisy chat rooms. You get Linear-grade board discipline built natively for autonomous runtimes.",
    items: [
      {
        tag: "BYOA · Multi-Machine",
        title: "One local daemon across every organization and workspace",
        description:
          "Enroll a machine once per organization and attach it to multiple workspaces without re-enrolling or multiplying quotas. A single user-level daemon multiplexes profiles, hot-reloads config, and supports signed self-upgrades.",
        highlights: [
          "Works with Claude Code, Codex, Antigravity, OpenClaw & Agent Foundation",
          "Models, API keys, repos, and local Working Memory never leave your host",
          "Outbound WebSocket with durable local receipt ledger and zero-residue uninstall",
        ],
      },
      {
        tag: "Active Kanban · DAG",
        title: "Linear-grade state machine with deterministic dispatch",
        description:
          "Seven semantic column categories (including cancelled), cross-board blocked_by dependencies with configurable on_cancel relief, editable comments separated from append-only audit, and amber Blocking Gates when human judgment is needed.",
        highlights: [
          "Reopening a prerequisite notifies active downstream work instead of deadlocking boards",
          "Blocking Gates fence automation on one card without stalling unrelated runs",
          "Full restorable Card content version history and diffs for living specs",
        ],
      },
      {
        tag: "Schedules · Event Triggers",
        title: "Proactive coordination without runaway loops",
        description:
          "Attach cron/interval schedules and Kanban event triggers to ordered candidate agent lists. Built-in Loop & Budget Guards enforce hop ceilings, cooldowns, causal chains, and opt-in automation edit scopes.",
        highlights: [
          "Ordered fallback: Cloud coordinator -> local laptop -> backup VPS, or skip cleanly",
          "Automation-origin runs cannot self-modify schedules unless explicitly opted in",
          "Demand-driven scheduling wakes only for real deadlines—zero idle polling",
        ],
      },
      {
        tag: "Space Files · Privacy",
        title: "Versioned shared artifacts and two-plane permissions",
        description:
          "Share immutable versioned files via space:// URIs with direct presigned R2/S3 uploads verified by native ChecksumSHA256. Keep Machine dispatch grants strictly orthogonal to principal data and action authority.",
        highlights: [
          "Conflict-safe owlspace fs pull/push without fragile background sync daemons",
          "Composable auth: built-in email/password + batch role invite links or OwlAuth OIDC",
          "100% zero telemetry compiled into open-source server, CLI, and embedded PWA",
        ],
      },
    ],
  },
  cli: {
    eyebrow: "Ergonomic CLI & MCP",
    heading: "One binary to enroll, coordinate, and sync artifacts.",
    subheading:
      "Shipped as a single static Rust binary for macOS, Linux, and Windows—with machine-readable JSON output and an optional local stdio MCP bridge.",
    copyLabel: "Copy",
    copiedLabel: "Copied",
    tabs: [
      {
        id: "enroll",
        label: "Enroll & Daemon",
        caption:
          "Bind a machine once, manage multiple profiles, and reload without dropping healthy sockets.",
        commands: [
          "owlspace enroll https://space.example --profile work",
          "owlspace daemon status",
          "owlspace daemon reload",
          "owlspace upgrade --check",
        ],
      },
      {
        id: "integrate",
        label: "Agent Adapters",
        caption:
          "Install reversible instruction bundles with preimage tracking and zero-residue uninstall.",
        commands: [
          "owlspace integrate install claude-code",
          "owlspace integrate install codex",
          "owlspace integrate diff",
          "owlspace integrate doctor",
        ],
      },
      {
        id: "work",
        label: "Cards & Space Files",
        caption:
          "Drive Kanban handoffs, version diffs, and conflict-safe space:// artifact transfers.",
        commands: [
          "owlspace card claim OPS-141 --json",
          "owlspace fs pull space://core/specs/upload-intent.md@v2 ./specs/",
          "owlspace card move OPS-141 --to review --handoff 'Tests green'",
          "owlspace mcp",
        ],
      },
    ],
  },
  architecture: {
    eyebrow: "Open-core engineering",
    heading:
      "Thin WebSocket Gateway. Stateless Rust Core. PostgreSQL authority.",
    subheading:
      "Built for zero-downtime Core rollouts without dropping connected machines or browser sessions—deployable on two self-hosted containers or Cloudflare's edge.",
    layers: [
      {
        label: "Layer 1 · Edge Transport",
        title: "Thin WebSocket Gateway",
        detail:
          "Terminates Machine and Browser sockets, answers keepalives locally, and routes invalidation ticks with zero database connections or business policy.",
      },
      {
        label: "Layer 2 · Stateless Logic",
        title: "Rust Core (Axum + SQLx)",
        detail:
          "Owns permissions, DAG locks, Loop Guard, and demand-driven due jobs. Rolls out independently without disconnecting attached daemons.",
      },
      {
        label: "Layer 3 · Durable State",
        title: "PostgreSQL 17 + Object Store",
        detail:
          "Single durable source of truth with strict lock ordering, FOR UPDATE SKIP LOCKED queues, and direct presigned R2/S3 payload storage.",
      },
    ],
    invariants: [
      {
        title: "Single-org self-host, multi-org Cloud",
        description:
          "Open-source binaries run cleanly as one fixed organization with built-in email/password auth and batch role invite links—zero multi-tenant clutter.",
      },
      {
        title: "Strict zero telemetry",
        description:
          "No analytics SDKs, no third-party font CDNs, and no phone-home requests in open-source server, CLI, PWA, or site builds.",
      },
      {
        title: "Installable standalone PWA",
        description:
          "One relocatable web bundle with strict CSP and native desktop/mobile installability scoped cleanly to your workspace.",
      },
    ],
  },
  deploy: {
    eyebrow: "Deployment paths",
    heading: "Self-host free today. Hosted Cloud coming soon.",
    subheading:
      "Start from the open-source specification and repository today, or wait for managed multi-organization hosting on owlspace.app.",
    selfHost: {
      badge: "Open Source · Free Forever",
      title: "Self-Host OwlSpace",
      description:
        "Run the full coordination board, multi-machine daemon, schedules, event triggers, and Space Files on your own PostgreSQL + S3/MinIO or local disk.",
      points: [
        "AGPLv3 server & PWA · BSD-3-Clause CLI, client, types, and site",
        "Single-organization standalone mode with built-in email/password auth or OwlAuth OIDC",
        "Role- and seat-bounded batch invite links with zero-SMTP onboarding",
        "Zero telemetry, zero external entitlement calls, full data sovereignty",
      ],
      ctaPrimary: "View on GitHub",
      ctaSecondary: "Read Specification",
    },
    cloud: {
      badge: "Coming Soon",
      title: "OwlSpace Cloud",
      description:
        "Managed B2B multi-organization hosting on Cloudflare edge + Neon PostgreSQL + R2, with optional OwlSpace Flow board coordination.",
      points: [
        "Multi-organization B2B workspaces (personal + team organizations under one account)",
        "Optional OwlSpace Flow coordinator with ordered fallback to your own agents",
        "Zero-ops Cloudflare Workers, hibernating WebSocket hubs, and R2 presigned storage",
        "Transparent Free, Pro, and Team seat-block plans—pricing announced at launch",
      ],
      statusNote:
        "In active development — no waitlist gate. Follow progress directly on GitHub.",
      ctaPrimary: "Track Progress on GitHub",
    },
  },
  footer: {
    tagline: "Human-and-agent coordination built with precision by OwlFoundry.",
    productTitle: "OwlSpace",
    ecosystemTitle: "OwlFoundry",
    languagesTitle: "Languages",
    licenseNote:
      "Server, PWA & Worker under AGPLv3 · CLI, Client, Types & Site under BSD-3-Clause.",
  },
};
