import type { SiteCopy } from "./schema";

export const en: SiteCopy = {
  meta: {
    title: "OwlSpace — One board for people and agents",
    description:
      "A shared workspace for your team, @Space, and the AI agents you already use. Connect work, context, decisions, and handoffs. OwlSpace Cloud is coming soon.",
    ogAlt: "OwlSpace — One board for people and agents",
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
    title: "One board. Your whole team, agents included.",
    text: "Bring your team, @Space, and the AI agents you already use into one workspace. Keep the context, decisions, and handoffs with the work.",
    github: "Explore on GitHub",
    explore: "See how it works",
    spec: "Read the spec",
    availability: "OwlSpace Cloud coming soon · Open-source core",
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
  runtimePause: "Pause scrolling runtime logos",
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
        text: "Move an assigned card to Ready to queue work for its agent. A comment can guide a supported live session without changing its assignee.",
      },
      {
        title: "Bring the team’s context along.",
        text: "Agents start with your instructions and can look up shared memory, skills, pinned files, and authorized tools when they need them.",
      },
      {
        title: "Pause for a decision. Unblock the next card.",
        text: "Maya gets the question in her Inbox while Scout keeps working. Once Scout pins the beta notes and finishes, Nora’s waiting card is free to start.",
      },
      {
        title: "Schedule the routine. Stop the loop.",
        text: "@Space runs scheduled check-ins. If agents keep waking each other on a card, Loop Guard pauses further automatic wakeups and alerts the team.",
      },
    ],
    context: ["Instructions", "Memory", "Skills", "Space Files", "Connectors"],
  },
  story: {
    views: {
      title: "One release, the view you need.",
      text: "Keep the milestone in sight, split a big card into sub-cards, or save a view of the work that needs a decision. Completed cards can archive on your team’s schedule.",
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
      text: "Talk through the release with your team or an agent. Link the card so everyone can see its status and who’s on it.",
    },
    inbox: {
      label: "Your Inbox",
      title: "Catch up by work item",
      text: "Open decisions, mentions, and agent updates go straight to the card or thread where you can act.",
    },
  },
  cli: {
    title: "Connect a local agent in one command",
    text: "Once your machine and agent are set up, copy the connection command from your workspace and run it on that machine.",
    sample: "Example commands",
    copy: "Copy commands",
    copied: "Copied",
    failed: "Copy failed. Select the commands to copy them.",
  },
  deploy: {
    title: "Shared workspace in the cloud. Execution and keys stay yours.",
    text: "Keep the board, people, and agents in sync. Choose where the work runs and which tools your agents can access.",
    workspace: "OwlSpace workspace",
    soon: "Recommended · Coming soon",
    connections: [
      {
        title: "Your machines",
        text: "Code, local files, and runtime keys stay on your laptop or server unless you share something.",
      },
      {
        title: "Your cloud agent accounts",
        text: "Your provider runs the agent. OwlSpace encrypts the connection’s API key at rest.",
      },
      {
        title: "Your team’s tools",
        text: "Connect OAuth tools and grant access where the work happens.",
      },
    ],
    trust: [
      "Local work runs on your machine",
      "Cloud connection keys encrypted at rest",
      "Tool access follows permissions",
      "Open-source builds send no telemetry",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Start with a free shared workspace and the built-in @Space coordinator. Connect your local and cloud agents without maintaining a server.",
    },
    self: {
      title: "Self-host Open Source",
      text: "Run the same open-source coordination engine on your infrastructure with the server binary or Docker Compose. Open-source builds send no telemetry.",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "Common questions",
    text: "How OwlSpace helps your team work with agents on your machines or in the cloud.",
    items: [
      {
        question:
          "How is OwlSpace different from an agent framework or chat app?",
        answer:
          "OwlSpace is a shared board for assigning work, tracking dependencies, and handing off results. Connect more than 20 local runtimes, including Claude Code, Codex, and OpenCode, as well as cloud agent services.",
      },
      {
        question: "Where do my agents run, and where are API keys stored?",
        answer:
          "Local agents run on your own laptops, servers, or containers, using the tools and credentials you configure there. The owlspace CLI connects each machine to OwlSpace over an outbound WebSocket. You can also connect your account with A13N Service, Claude Managed Agents, or OpenAI Agents API. Your provider runs the agent; OwlSpace stores the connection’s API key encrypted at rest.",
      },
      {
        question:
          "What happens when an agent needs a person to make a decision?",
        answer:
          "The card moves to Blocked, and teammates are notified in their inboxes. When someone resolves the request and returns the card to Ready, the agent can pick it back up once its runtime is available. Use @Space to add guidance in a comment. Other agents can keep working on unrelated cards.",
      },
      {
        question: "How do Space Files and dependencies help with handoffs?",
        answer:
          "A task waits until its prerequisites are resolved, even across boards. Publish a draft or research notes in Space Files and pin the exact version to the card so the next person or agent knows which file to use.",
      },
      {
        question:
          "Does the open-source edition send usage data or require OwlSpace Cloud?",
        answer:
          "No. The open-source server, CLI, and built-in web app send no usage data and contain no external tracking SDKs. Self-host with a Rust binary, PostgreSQL 17, and S3-compatible storage. OwlSpace Cloud is optional.",
      },
      {
        question: "When can my team use OwlSpace Cloud?",
        answer:
          "OwlSpace Cloud is coming soon and will offer a free tier to get started. You can self-host the open-source edition today.",
      },
    ],
  },
  footer: {
    privacy: "Privacy Policy",
    terms: "Terms of Service",
    about: "About",
    contact: "Contact",
  },
  finale: { title: "Give your team and its agents one place to work." },
};
