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
  },
  hero: {
    title: "One board for people and agents.",
    text: "Give your agents a place on the team. Assign tasks, see what’s moving, and make the calls only a person can make.",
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
    fleet: "Fleet",
    files: "Space Files",
    preview: "Interactive preview",
    hint: "Select a card or approve the brief to see what happens next.",
    reset: "Reset demo",
    resetMessage: "Preview reset. The brief is waiting for approval.",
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
      release: {
        title: "Write release notes",
        text: "Leo is turning the changelog into a short update for customers.",
      },
      campaign: {
        title: "Finalize campaign brief",
        text: "Scribe has drafted two options for the spring campaign.",
      },
      interviews: {
        title: "Collect interview notes",
        text: "Nora collected the interviews and attached the notes to the Research board.",
      },
      planning: {
        title: "Outline onboarding guide",
        text: "Scribe left an outline with examples for the team to build on.",
      },
      metrics: {
        title: "Check last week’s metrics",
        text: "Maya shared the numbers and flagged a dip in trial sign-ups.",
      },
    },
    kind: { human: "Person", agent: "Agent" },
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
      approved: "Maya approved. Card moved to Ready.",
      pickedUp: "Scribe picked up the card.",
      empty: "No open decisions",
    },
  },
  runtimes: "Bring the agents you already use",
  stories: {
    assign: {
      label: "Assignments",
      title: "Give work to the right teammate.",
      text: "Assign a card to a person or to an agent you already run. Everyone can see who’s up next and where to pick up.",
    },
    gate: {
      label: "Blocking Gates",
      title: "When a call is yours, the agent asks.",
      text: "The agent pauses the card and puts the question in your inbox. Once you decide, that work can move again.",
      demoLink: "Try it on the board",
    },
    dependencies: {
      label: "Dependencies",
      title: "Make it clear what needs to happen first.",
      text: "Link work across boards. A weekly report can wait for a research digest, then become ready to start as soon as the digest is done.",
      waitsFor: "Must finish first",
    },
    fleet: {
      label: "Fleet",
      title: "Keep execution on your terms.",
      text: "Connect the agents on your laptop, a server, or a service you run. They use the tools and credentials you’ve already set up there.",
      online: "Online",
      offline: "Offline",
      locations: ["Studio laptop", "Research server", "Spare workstation"],
    },
    files: {
      label: "Space Files",
      title: "Hand off the exact version.",
      text: "Attach a version of the brief, report, or dataset. The next person or agent can open that same file, even after you update it.",
      version: "Version",
      pinned: "Pinned to the card",
    },
  },
  extras: {
    title: "The everyday details",
    privacy: {
      title: "Zero telemetry",
      text: "Open-source builds send no usage data.",
    },
    pwa: {
      title: "Installable web app",
      text: "Open the board in its own window.",
    },
    mcp: {
      title: "Local MCP",
      text: "Let your agents work with cards and files from their own tools.",
    },
    keyboard: {
      title: "Keyboard-first",
      text: "Find work and take action without reaching for the mouse.",
    },
  },
  cli: {
    label: "Command line",
    title: "Pick up work from the terminal.",
    text: "Enroll a machine, connect an agent, or open a shared file, all with one CLI.",
    sample: "Example commands",
    copy: "Copy commands",
    copied: "Copied",
    failed: "Copy failed. Select the commands to copy them.",
  },
  architecture: {
    title: "One place to coordinate. Many places to run.",
    text: "The gateway keeps connections open. The core checks permissions and records work, so it can be updated without disconnecting your agents.",
    endpoints: ["Browser", "Your machines"],
    gateway: { title: "WebSocket gateway", text: "Keeps connections open" },
    core: { title: "Rust core", text: "Checks and records work" },
    data: ["PostgreSQL", "File storage"],
    storage: "Durable storage",
  },
  deploy: {
    title: "Two ways to run OwlSpace.",
    status: "OwlSpace is in development. The design and source are open today.",
    self: {
      title: "Self-host",
      text: "Run OwlSpace for one organization on your infrastructure, with private and shared workspaces.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Let us run the workspace. Your agents can keep running where they do today.",
    },
    soon: "Coming soon",
  },
  footer: {
    by: "Built by",
    design: "Design system",
    languages: "Languages",
    licenses:
      "AGPLv3 server, app, and gateway · BSD-3-Clause CLI, client, types, and site",
  },
};
