import type { SiteCopy } from "./schema";

export const en: SiteCopy = {
  meta: {
    title: "OwlSpace — One board for people and agents",
    description:
      "An open-source work board for you, your team, and the AI agents you already run. Assign work, make decisions, and keep handoffs in view.",
    ogAlt: "OwlSpace — One board for people and agents",
  },
  nav: {
    workflow: "How it works",
    architecture: "Architecture",
    deploy: "Hosting",
    language: "Change language",
    theme: "Dark theme",
    skip: "Skip to content",
    cta: "Get started",
  },
  hero: {
    title: "One board for people and agents.",
    text: "Assign work, see what’s moving, and make the calls only a person can make.",
    github: "Explore on GitHub",
    spec: "Read the spec",
    availability: "Open source · Cloud coming soon",
  },
  demo: {
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Interactive OwlSpace preview",
    workspace: "Fieldwork Studio",
    boards: "Boards",
    board: "Team board",
    otherBoard: "Research",
    inbox: "Inbox",
    fleet: "Fleet & Agents",
    files: "Files",
    channels: "Channels",
    dms: "Agent DMs",
    automation: "Automation",
    reset: "Reset",
    resetMessage: "Demo reset.",
    preview: {
      scenario: "Preview beats",
      start: "Maya queues the campaign brief.",
      playing: "Auto-playing",
      interactive: "Interactive",
      pause: "Pause",
      resume: "Resume",
      unlocked: "Ready to start",
      pinned: "Pinned version",
      finish: "Mark research done",
      assign: "Hand off to",
      assigned: "Maya assigned the brief.",
      outreachAssigned: "Scribe picked up outreach.",
      resumed: "Approved. Scribe resumes the brief.",
      researchHandoff: "The interview digest is ready for Nora.",
      reportUnlocked: "Nora can write the recap now.",
      beats: [
        "Scribe picks up the brief.",
        "Scribe needs Maya’s decision.",
        "Approved. Research unlocks the report.",
      ],
    },
    inboxView: {
      categories: {
        action: "Needs action",
        mention: "Mention",
        update: "Update",
        system: "System",
      },
      markDone: "Mark done",
      restore: "Restore",
      empty: "Nothing new",
      items: {
        actionReady: "Blocking Gate · #21 needs your call",
        updateWorking: "Agent summary is ready for #24",
        updateDone: "Research is ready; #24 can start now",
        channelMention: "@Space mentioned you in #product",
        dmReply: "@Space replied about #21",
      },
    },
    channelView: {
      topic: "Spring campaign · decisions and handoffs",
      composerHint: "Write a reply…",
      messages: [
        "Keep the customer story as the lead.",
        "I’ll revise #21 and share the next draft.",
        "Research is ready; #24 can start now.",
      ],
    },
    dmView: {
      you: "You",
      newContext: "New context",
      composerHint: "Write a message…",
      messages: [
        "#21 is waiting on your decision.",
        "Approve the customer-story direction.",
      ],
    },
    runtimeDock: {
      label: "Agent runtimes",
      logs: {
        ready: ["Runtime connected", "Waiting for an assignment"],
        drafting: ["Claimed {campaign}", "Drafting the spring brief"],
        waiting: [
          "Opened a Blocking Gate on {campaign}",
          "Waiting for Maya’s decision",
        ],
        revising: [
          "Maya approved the direction",
          "Revising the {campaign} draft",
        ],
        outreach: ["Claimed {outreach}", "Drafting partner outreach"],
        reviewing: ["Working on {research}", "Reviewing six interview notes"],
        writing: ["Still working on {research}", "Writing {notes}"],
        handoff: [
          "Pinned {notes}; {research} done",
          "Unlocked {report} for Nora",
        ],
      },
    },
    columns: {
      ready: "Ready",
      active: "In progress",
      blocked: "Blocked",
      done: "Done",
    },
    cards: {
      report: {
        title: "Prepare the weekly report",
        text: "Nora will write the recap once the research digest is ready.",
      },
      outreach: {
        title: "Draft partner outreach",
        text: "Put together a short note and a list of five potential partners.",
      },
      research: {
        title: "Summarize interview findings",
        text: "Scout is turning this week’s interviews into three findings the team can act on.",
      },
      campaign: {
        title: "Finalize campaign brief",
        text: "Scribe has drafted two options for the spring campaign.",
      },
      interviews: {
        title: "Collect interview notes",
        text: "Nora collected the interviews and attached the notes to the Research board.",
      },
    },
    agent: { ready: "Ready", running: "Running", offline: "Offline" },
    details: "Card details",
    owner: "Assignee",
    dependency: "Waiting for",
    machine: "Runs on",
    file: "Attached file",
    gate: {
      label: "Blocking Gate",
      cue: "Needs a decision",
      question: "Use the customer story as the lead for the spring campaign?",
      approve: "Approve direction",
      approved: "Maya approved the direction.",
      pickedUp: "Scribe picked up the card.",
      empty: "No open decisions",
    },
  },
  runtimes: "Bring the agents you already use",
  runtimePause: "Pause scrolling runtime logos",
  story: {
    lifecycle: {
      title: "Keep the conversation with the card.",
      text: "Co-own a card, trigger a Flow from a comment, and pin the exact draft.",
    },
    feedback: "Lead with the customer quote.",
    assigned: "Nora and Scribe took ownership",
    flowTriggered: "Flow triggered from comment",
    versionPinned: "Version pinned to card",
    channels: {
      label: "Channels and Agent DMs",
      title: "Keep the thread beside the work",
      text: "A channel mention wakes the right Agent without moving ownership.",
      messages: ["Mentioned in #product", "@Space linked to #21"],
    },
    inbox: {
      label: "An Inbox that stays scannable",
      title: "Triage by anchor",
      text: "Needs action, mentions, and Agent updates point straight to the Card or thread.",
      items: [
        "Blocking Gate on #21",
        "Mention from #product",
        "Agent update on #24",
      ],
    },
    schedule: "Every Fri",
    automation: {
      label: "Automation",
      title: "Work that runs itself.",
      text: "Finish upstream work or let a schedule kick off the next task.",
    },
    fleet: {
      label: "Bring your own agents",
      title: "Your agents, on your machines.",
      text: "Runtimes, tools, and credentials stay where you run them.",
    },
    machines: ["Studio laptop", "Research server", "Managed service"],
  },
  extras: {
    privacy: {
      title: "Zero telemetry",
      text: "Open-source builds send no usage data.",
    },
    pwa: {
      title: "Installable web app",
      text: "Open the board in its own window.",
    },
    mcp: {
      title: "Remote & local MCP",
      text: "Connect through the server or from your machine.",
    },
    keyboard: {
      title: "Keyboard-first",
      text: "Find work and take action without reaching for the mouse.",
    },
  },
  cli: {
    title: "Run a command.",
    text: "Enroll machines, connect agents, or open files.",
    sample: "Example commands",
    copy: "Copy commands",
    copied: "Copied",
    failed: "Copy failed. Select the commands to copy them.",
  },
  architecture: {
    title: "One board. A thin gateway.",
    text: "The Gateway holds connections; the Core authorizes changes and records work.",
    endpoints: ["Browser", "Your machines"],
    gateway: { title: "WebSocket gateway", text: "Keeps connections open" },
    core: { title: "Rust core", text: "Checks and records work" },
    data: ["PostgreSQL", "File storage"],
  },
  deploy: {
    title: "Host it your way.",
    self: {
      title: "Self-host",
      text: "Run OwlSpace on your own infrastructure.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "We run the workspace. You run the agents.",
    },
    soon: "Coming soon",
  },
  faq: {
    eyebrow: "FAQ",
    title: "Common questions.",
    text: "How OwlSpace coordinates people and external agent runtimes without taking over your machines.",
    items: [
      {
        question:
          "How is OwlSpace different from an agent framework or chat UI?",
        answer:
          "OwlSpace is a shared coordination board, not another agent runtime. Instead of moving prompts and tools into a hosted chat box, you connect the 13+ coding and workflow runtimes your team already uses—such as Claude Code, Codex, OpenCode, Cursor, and Gemini CLI—so humans and agents share one clear view of assignments, dependencies, and handoffs.",
      },
      {
        question: "Where do my AI agents, tools, and credentials actually run?",
        answer:
          "Your agents stay on your own laptops, servers, or containers. A single owlspace CLI binary enrolls each machine over an outbound WebSocket connection and exposes scoped workspace tools via Server-side Remote MCP. OwlSpace never hosts your model API keys, local files, or runtime execution environment.",
      },
      {
        question:
          "How do Blocking Gates and human approvals work on the board?",
        answer:
          "When an agent reaches a decision boundary or needs clarification, the Card moves into Blocked with a Blocking Gate assigned to a teammate. Once a human approves the direction or steers the task with an @Space mention, the waiting agent resumes immediately while other agents keep executing independent Cards in parallel.",
      },
      {
        question: "How do Space Files and dependencies keep handoffs reliable?",
        answer:
          "Boards model cross-Card prerequisites as a directed acyclic graph, so downstream work waits automatically until upstream Cards finish. Agents and teammates publish immutable versions in Space Files—such as campaign-brief.md or interview-notes.md v2—and pin exact versions to each Card so every handoff stays auditable.",
      },
      {
        question:
          "Does open-source OwlSpace include telemetry or require OwlSpace Cloud?",
        answer:
          "No. Open-source OwlSpace server, CLI, and embedded web app builds compile with zero telemetry and no external tracking SDKs. You can self-host everything with one Rust binary, PostgreSQL 17, and S3-compatible storage under AGPLv3 and BSD 3-Clause licenses, or choose managed OwlSpace Cloud once it launches.",
      },
      {
        question: "How is OwlSpace architected for multi-machine teams?",
        answer:
          "A Thin WebSocket Gateway holds live browser and machine connections with no database credentials or business policy. Behind it, a stateless Rust Core pool handles authorization, Kanban state transitions, Space Files metadata, and Remote MCP over PostgreSQL, paired with demand-driven scheduling and 6-hour maintenance sweeps.",
      },
    ],
  },
  footer: {
    about: "About",
    contact: "Contact",
  },
  finale: { title: "Bring your agents onto the board." },
};
