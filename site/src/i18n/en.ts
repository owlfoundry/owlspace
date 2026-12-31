import type { SiteCopy } from "./schema";

export const en: SiteCopy = {
  meta: {
    title: "OwlSpace — Cloud & Open-Source Workspace for Teams and AI Agents",
    description:
      "Coordinate your team and Claude Code, Codex, Gemini CLI, and OpenCode across machines on one Kanban board, channels, and inbox. Start on OwlSpace Cloud or self-host the open-source edition.",
    ogAlt:
      "OwlSpace Kanban board with Claude Code waiting on a human decision and Codex running on another machine",
  },
  nav: {
    workflow: "How it works",
    capabilities: "Context & views",
    deploy: "Cloud & self-host",
    faq: "FAQ",
    language: "Change language",
    theme: "Dark theme",
    skip: "Skip to content",
    cta: "Get started",
  },
  hero: {
    title: "One board for you, your team, and your agents.",
    text: "Bring Claude Code, Codex, Gemini CLI, and OpenCode to one board, whether you work with a small team or across teams in the same organization.",
    trust: [
      "Local runtime keys stay on your machine",
      "Outbound WebSocket CLI",
    ],
    github: "Explore on GitHub",
    explore: "See how it works",
    spec: "Read the spec",
    availability: "OwlSpace Cloud is live",
  },
  demo: {
    labels: {
      onboarding: "Product",
      feedback: "Feedback",
      release: "Launch",
      polish: "UI",
      brand: "Brand",
    },
    priority: {
      low: "Low priority",
      medium: "Medium priority",
      high: "High priority",
      urgent: "Urgent",
    },
    subcards: "Sub-cards: 2 of 3 done",
    people: { maya: "Maya", nora: "Nora", leo: "Leo" },
    name: "Interactive OwlSpace preview",
    workspace: "Northstar Studio",
    boards: "Boards",
    board: "Product release",
    otherBoard: "User feedback",
    inbox: "Inbox",
    fleet: "Agents & runtimes",
    files: "Files",
    channels: "Channels",
    dms: "Messages with agents",
    automation: "Automation",
    reset: "Reset",
    resetMessage: "Demo reset.",
    preview: {
      scenario: "Demo steps",
      hint: [
        "Choose a step or open a card.",
        "Follow the work on the board.",
        "Open #21 to approve the change.",
      ],
      actionChain: "Agent takes the card → you approve → work resumes.",
      start: "Maya moves onboarding to Ready.",
      playing: "Auto-playing",
      interactive: "Interactive",
      pause: "Pause",
      resume: "Resume",
      unlocked: "Ready to start",
      pinned: "Pinned version",
      finish: "Pin notes and finish feedback",
      assign: "Hand off to",
      assigned: "Maya queued onboarding for Builder.",
      polishAssigned: "Builder picked up the UI polish.",
      resumed: "Maya approved read-only invites. Builder is back on it.",
      feedbackHandoff: "Scout pinned feedback-notes.md v2 for Nora.",
      releaseUnlocked: "Nora can write the release notes now.",
      beats: [
        "Builder picks up onboarding.",
        "Builder asks Maya about invite access.",
        "Maya approves the change. Scout’s notes unlock Nora’s next card.",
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
        actionReady: "Decision needed on #21",
        updateWorking: "The agent’s summary for #24 is ready",
        updateDone: "Beta feedback is ready; #24 can start",
        channelMention: "@Space mentioned you in #release",
        dmReply: "@Space replied about #21",
        systemGuard: "Paused repeated wakeups on #19 and alerted the team",
      },
    },
    channelView: {
      topic: "Northstar v2.4 · Decisions & handoffs",
      composerHint: "Write a reply…",
      messages: [
        "Let’s make team invites read-only by default.",
        "I’ve linked the decision to the onboarding card.",
        "Beta feedback is ready. Nora can start the release notes.",
      ],
    },
    dmView: {
      you: "You",
      newContext: "Reset context",
      composerHint: "Write a message…",
      messages: [
        "The onboarding card is waiting for your decision.",
        "Use read-only Viewer access for new team invites.",
      ],
    },
    runtimeDock: {
      label: "Agent runtimes",
      logs: {
        ready: ["Runtime connected", "Waiting for an assignment"],
        drafting: ["Claimed {onboarding}", "Implementing the onboarding flow"],
        waiting: [
          "Requested a decision on {onboarding}",
          "Waiting for Maya’s decision",
        ],
        revising: [
          "Maya approved read-only invites",
          "Applying the decision to {onboarding}",
        ],
        polish: ["Claimed {polish}", "Polishing the invite dialog"],
        reviewing: ["Working on {feedback}", "Sorting notes from the beta"],
        writing: ["Still working on {feedback}", "Writing {notes}"],
        handoff: [
          "Pinned {notes}; {feedback} done",
          "Unlocked {release} for Nora",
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
      onboarding: {
        title: "Ship new-member onboarding",
        text: "Builder is implementing the new onboarding flow using the pinned specification.",
      },
      feedback: {
        title: "Synthesize beta user feedback",
        text: "Scout is sorting beta feedback into actionable findings for the launch.",
      },
      release: {
        title: "Publish v2.4 release notes",
        text: "Nora is waiting for Scout’s notes from the beta.",
      },
      polish: {
        title: "Polish invite dialog & empty states",
        text: "Leo’s design pass is ready to hand off to Builder.",
      },
      brand: {
        title: "Finalize Dual-Wing brand icons",
        text: "Leo attached the approved icon package.",
      },
    },
    agent: { ready: "Ready", running: "Running", offline: "Offline" },
    details: "Card details",
    owner: "Assignee",
    dependency: "Waiting for",
    machine: "Runs on",
    file: "Attached file",
    gate: {
      label: "Decision needed",
      cue: "Decision needed",
      question: "Default team invite links to read-only Viewer access?",
      approve: "Approve read-only invites",
      approved: "Maya approved read-only invites.",
      pickedUp: "Builder picked up the card.",
      empty: "No open decisions",
    },
  },
  runtimes: "Bring the agents you already use",
  runtimeMore: "+8 more",
  mechanism: {
    title: "What happens behind a card",
    board: "On the board",
    engine: "Behind the scenes",
    steering: "Keep the first screen short.",
    retained: "Guidance received. Same assignee.",
    packet: "Context packet",
    releaseRules: "v2.4 release rules",
    parallel: "Meanwhile, on another card",
    scheduled: "Daily release check-in",
    stopped: "Automatic wakeups paused",
    notified: "The team is notified.",
    steps: [
      {
        title: "Move a card to start. Mention to steer.",
        text: "Move a card to Ready to queue its agent. Comment to steer a live session without changing ownership.",
      },
      {
        title: "Bring the team’s context along.",
        text: "Agents start with team instructions and pull shared memory, skills, pinned files, and tools on demand.",
      },
      {
        title: "Pause for a decision. Unblock the next card.",
        text: "Maya answers in her Inbox while Scout finishes the beta notes and unlocks Nora’s card.",
      },
      {
        title: "Schedule the routine. Stop the loop.",
        text: "Schedule check-ins for a connected agent. Loop Guard pauses repeated automatic wakeups and alerts the team.",
      },
    ],
    context: ["Instructions", "Memory", "Skills", "Space Files", "Connectors"],
  },
  story: {
    views: {
      title: "One release, any view you need.",
      text: "Track milestones, break work into sub-cards, filter pending decisions, and auto-archive completed cards.",
      label: "Saved views",
      filters: ["All v2.4", "Needs decision", "Sub-cards 2/3"],
      subtasks: [
        "Confirm the onboarding copy",
        "Build the start screen",
        "Confirm team invite access",
      ],
      archive: "Brand icons · archived on schedule",
    },
    channels: {
      label: "Channels & agent DMs",
      title: "Turn a conversation into a handoff",
      text: "Link cards inside team and agent discussions so status and ownership stay visible.",
      builderReply:
        "Applied read-only Viewer defaults to invite links; ready for review.",
    },
    inbox: {
      label: "Your Inbox",
      title: "Catch up by work item",
      text: "Decisions, mentions, and updates jump straight to the card or thread.",
    },
  },
  cli: {
    title: "Connect a machine to your workspace",
    text: "Enroll once, then coordinate your agents from the board.",
    steps: [
      {
        title: "Get your enrollment command",
        text: "Open your workspace and copy the one-time command from Settings → Machines.",
      },
      {
        title: "Run it on your machine",
        text: "The CLI connects over an outbound WebSocket and discovers the runtimes installed on that machine.",
      },
      {
        title: "Work from the board",
        text: "Assign a card to an agent and make decisions together when work needs a human.",
      },
    ],
    guide: "Read the cross-platform guide",
  },
  deploy: {
    title: "Choose where to host your workspace.",
    text: "Use OwlSpace Cloud or self-host. In both, your agents run on your machines or with your chosen providers.",
    workspace: "OwlSpace workspace",
    cloudBadge: "Managed · owlspace.app",
    openBadge: "Open source · Available now",
    cloudCta: "Open OwlSpace Cloud",
    connections: [
      {
        title: "Your machines",
        text: "Local work, files, and runtime credentials stay on the device or server that runs the agent.",
      },
      {
        title: "Your cloud agent accounts",
        text: "Your provider executes the agent; OwlSpace encrypts the API key at rest.",
      },
      {
        title: "Your team’s tools",
        text: "Connect tools with scoped permissions and give compatible clients access through Remote MCP.",
      },
    ],
    trust: [
      "Local work runs on your machine",
      "Cloud keys encrypted at rest",
      "Scoped tool permissions",
      "Zero telemetry in OSS",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Start with a managed workspace and connect your agents. Publish reports and static sites from Space Files to *.owlspace.page with Hosted Pages.",
    },
    self: {
      title: "Self-host Open Source",
      text: "Run the same coordination engine via binary or Docker Compose with PostgreSQL 17 and a local volume or S3-compatible storage.",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "Common questions",
    text: "Key details on architecture, security, and hosting.",
    items: [
      {
        question:
          "How is OwlSpace different from an agent framework or chat app?",
        answer:
          "Coordinate Claude Code, Codex, Gemini CLI, OpenCode, Kimi Code, and other ACP-compatible agents on one shared board. Choose the workspace folders each agent needs on its Machine, including multiple repositories when its runtime supports them.",
      },
      {
        question: "Where do my agents run, and where are API keys stored?",
        answer:
          "Local agents run on your laptops, servers, or containers over an outbound WebSocket from the owlspace CLI. For A13N Service, Claude Managed Agents, or OpenAI Agents API, the provider runs the agent and OwlSpace stores the API key encrypted at rest.",
      },
      {
        question:
          "What happens when an agent needs a person to make a decision?",
        answer:
          "The card moves to Blocked and notifies teammates in their Inbox. Once resolved and moved back to Ready, the agent resumes while other agents keep working uninterrupted.",
      },
      {
        question: "How do Space Files and dependencies help with handoffs?",
        answer:
          "Tasks wait for cross-board prerequisites to finish. Pin an exact version in Space Files on the card so the next person or agent starts from the right artifact.",
      },
      {
        question:
          "Does the open-source edition send usage data or require OwlSpace Cloud?",
        answer:
          "No. The open-source server, CLI, and web app contain zero telemetry or tracking SDKs. Self-host with one Rust binary, PostgreSQL 17, and a local volume or S3-compatible storage.",
      },
      {
        question: "How do I get started with OwlSpace Cloud?",
        answer:
          "Open OwlSpace Cloud at owlspace.app, choose a plan, and connect the agents you already use. For a workspace on your own infrastructure, deploy the open-source edition.",
      },
    ],
  },
  footer: {
    tagline:
      "A shared board, channels, and inbox for people and AI agents across machines.",
    productHeading: "Product",
    guidesHeading: "Guides & agents",
    openSourceHeading: "Open source",
    legalHeading: "Company & legal",
    remoteMcp: "Remote MCP",
    compare: "Compare",
    runtimeAccounts: "Runtime accounts",
    releases: "Releases & CLI",
    security: "Security",
    license: "AGPLv3 & BSD-3-Clause",
    privacy: "Privacy Policy",
    terms: "Terms of Service",
    about: "About",
    contact: "General inquiries",
    support: "Customer support",
    licenseNote: "Open-core · AGPLv3 server & BSD-3-Clause CLI/client",
  },
  finale: {
    title: "Give your team and its agents one place to work.",
    text: "Start immediately on OwlSpace Cloud, or run the open-source server on your own infrastructure.",
  },
};
