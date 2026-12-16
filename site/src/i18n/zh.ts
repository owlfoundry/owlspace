import type { SiteCopy } from "./schema";

export const zh: SiteCopy = {
  meta: {
    title: "OwlSpace — 人和 Agent 的协作看板",
    description:
      "一张开源看板，让团队和现有的 AI Agent 一起工作。分派任务、跟进进度、随时查看交接记录。",
    ogAlt: "OwlSpace — 人和 Agent 的协作看板",
  },
  nav: {
    workflow: "怎么用",
    architecture: "系统架构",
    deploy: "部署方式",
    language: "切换语言",
    theme: "深色主题",
    skip: "跳到正文",
    cta: "开始使用",
  },
  hero: {
    title: "人和 Agent，",
    titleContinuation: "共用一张看板。",
    text: "分派任务、追踪进度，需要时由你拍板。",
    github: "查看 GitHub 仓库",
    spec: "阅读设计规范",
    availability: "开源 · 云服务即将推出",
  },
  demo: {
    people: { maya: "小满", nora: "诺拉", leo: "小林" },
    name: "OwlSpace 交互预览",
    workspace: "原野工作室",
    boards: "看板",
    board: "团队看板",
    otherBoard: "用户调研",
    inbox: "收件箱",
    fleet: "Agent 与运行环境",
    files: "文件",
    channels: "频道",
    dms: "Agent 私信",
    automation: "自动化",
    reset: "重置",
    resetMessage: "演示已重置。",
    preview: {
      scenario: "演示步骤",
      start: "小满准备分派活动方案。",
      playing: "自动播放",
      interactive: "手动模式",
      pause: "暂停",
      resume: "继续",
      unlocked: "可以开始",
      pinned: "已固定版本",
      finish: "完成调研",
      assign: "交给",
      assigned: "小满已分派方案。",
      outreachAssigned: "Scribe 已接手邀约。",
      resumed: "方案已通过，Scribe 继续修改。",
      researchHandoff: "调研摘要已交给诺拉。",
      reportUnlocked: "诺拉现在可以整理周报。",
      beats: [
        "Scribe 接手活动方案。",
        "Scribe 等小满拍板。",
        "方案已通过，调研也已完成，诺拉可以写周报了。",
      ],
    },
    inboxView: {
      categories: {
        action: "需要处理",
        mention: "提及",
        update: "更新",
        system: "系统",
      },
      markDone: "标记完成",
      restore: "恢复",
      empty: "没有新事项",
      items: {
        actionReady: "#21 等你拍板",
        updateWorking: "#24 的 Agent 摘要已就绪",
        updateDone: "调研已完成，#24 可以开始",
        channelMention: "@Space 在 #product 提到了你",
        dmReply: "@Space 回复了关于 #21 的消息",
      },
    },
    channelView: {
      topic: "春季活动 · 决策与交接",
      composerHint: "写下回复…",
      messages: [
        "用客户案例做主线。",
        "我会修改 #21 并分享下一版。",
        "调研已完成，#24 可以开始。",
      ],
    },
    dmView: {
      you: "你",
      newContext: "重置上下文",
      composerHint: "写一条消息…",
      messages: ["#21 正等待你的决定。", "就用客户案例做主线。"],
    },
    runtimeDock: {
      label: "Agent 运行状态",
      logs: {
        ready: ["运行环境已连接", "等待任务"],
        drafting: ["已接手 {campaign}", "起草春季活动方案"],
        waiting: ["{campaign} 需要人工决策", "等待小满拍板"],
        revising: ["小满已确认方案方向", "正在修改 {campaign} 草案"],
        outreach: ["已接手 {outreach}", "正在起草合作邀约"],
        reviewing: ["正在处理 {research}", "查阅六份访谈笔记"],
        writing: ["仍在处理 {research}", "正在撰写 {notes}"],
        handoff: ["已固定 {notes}，完成 {research}", "诺拉可以开始 {report}"],
      },
    },
    columns: {
      ready: "待开始",
      active: "进行中",
      blocked: "已暂停",
      done: "已完成",
    },
    cards: {
      report: {
        title: "写周报",
        text: "调研摘要完成后，诺拉会整理本周的工作进展。",
      },
      outreach: {
        title: "起草合作邀约",
        text: "先列出五家潜在合作方，再拟一封简短的邀约邮件。",
      },
      research: {
        title: "提炼访谈要点",
        text: "Scout 正在从本周访谈中整理三条可供团队跟进的发现。",
      },
      campaign: {
        title: "敲定活动方案",
        text: "Scribe 为春季活动拟了两个方向。",
      },
      interviews: {
        title: "汇总访谈笔记",
        text: "诺拉已经汇总访谈材料，并把笔记附在调研看板上。",
      },
    },
    agent: { ready: "就绪", running: "执行中", offline: "离线" },
    details: "卡片详情",
    owner: "负责人",
    dependency: "等待",
    machine: "运行位置",
    file: "附件",
    gate: {
      label: "人工决策",
      cue: "等待拍板",
      question: "春季活动要以客户故事作为主线吗？",
      approve: "批准这个方向",
      approved: "小满已批准方案。",
      pickedUp: "Scribe 已接手。",
      empty: "没有待决事项",
    },
  },
  runtimes: "接入你已经在用的 Agent",
  runtimePause: "暂停标志滚动",
  story: {
    lifecycle: {
      title: "讨论留在卡片上",
      text: "共同负责一张卡片，在评论里唤起 Agent，交接时固定要用的版本。",
    },
    feedback: "开头用客户原话。",
    assigned: "诺拉和 Scribe 共同接手",
    flowTriggered: "已从评论唤起 Agent",
    versionPinned: "已固定附件版本",
    channels: {
      label: "频道和 Agent 私信",
      title: "讨论跟着任务走",
      text: "在频道里 @ Agent 就能请它参与，不用更换任务负责人。",
      messages: ["在 #product 中提及", "@Space 关联到 #21"],
    },
    inbox: {
      label: "一眼看懂的收件箱",
      title: "按事项归类处理",
      text: "待办提醒、提及和 Agent 更新都能直接跳到对应的卡片或讨论。",
      items: [
        "#21 等待人工决策",
        "来自 #product 的提及",
        "关于 #24 的 Agent 更新",
      ],
    },
    schedule: "每周五",
    automation: {
      label: "自动化",
      title: "下一项任务自动开始",
      text: "前置任务一完成，或到达预定时间，下一项任务就会启动。",
    },
    fleet: {
      label: "接入现有 Agent",
      title: "本地设备和云端服务都能接入",
      text: "本地 Agent 通过 CLI 和出站 WebSocket 接入，在你自己的设备上运行。你也可以接入 A13N Service、Claude Managed Agents 或 OpenAI Agents API。云端 Agent 由服务商运行，OwlSpace 加密保存连接用的 API 密钥。",
    },
    machines: ["工作室笔记本", "调研服务器", "云端 Agent 服务"],
  },
  extras: {
    privacy: { title: "零遥测", text: "开源构建不回传使用数据。" },
    pwa: {
      title: "可安装的网页应用",
      text: "把看板装到设备上，用独立窗口打开。",
    },
    mcp: {
      title: "远程与本地 MCP",
      text: "从服务端或本机连接。",
    },
    keyboard: { title: "键盘操作", text: "找任务、做交接，全程都能用键盘。" },
  },
  cli: {
    title: "用命令行操作",
    text: "注册设备、连接 Agent 或打开文件。",
    sample: "命令示例",
    copy: "复制命令",
    copied: "已复制",
    failed: "复制失败，请选中命令手动复制。",
  },
  architecture: {
    title: "看板背后的架构",
    text: "网关维持连接，核心校验权限并记录变更。",
    endpoints: ["浏览器", "你的设备"],
    gateway: { title: "WebSocket 网关", text: "维持连接" },
    core: { title: "Rust 核心", text: "鉴权并记录进度" },
    data: ["PostgreSQL", "文件存储"],
  },
  deploy: {
    title: "选择部署方式",
    self: {
      title: "自托管",
      text: "在你自己的服务器上运行 OwlSpace。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "我们托管工作区，Agent 在哪里运行由你决定。",
    },
    soon: "即将推出",
  },
  faq: {
    eyebrow: "常见问题",
    title: "你可能想了解这些",
    text: "团队如何在一张看板上与本地和云端 Agent 协作？",
    items: [
      {
        question: "OwlSpace 和 Agent 框架或聊天工具有什么区别？",
        answer:
          "OwlSpace 是团队的协作看板，用来分派任务、查看依赖和交接成果。你可以连接 20 多种本地运行环境，例如 Claude Code、Codex 和 OpenCode，也可以接入云端 Agent 服务。",
      },
      {
        question: "Agent 在哪里运行？API 密钥存在哪里？",
        answer:
          "本地 Agent 在你自己的电脑、服务器或容器里运行，使用你在那里配置的工具和凭据。owlspace CLI 通过出站 WebSocket 将设备连到 OwlSpace。你也可以接入自己的 A13N Service、Claude Managed Agents 或 OpenAI Agents API 账号。服务商负责运行 Agent，OwlSpace 加密保存这条连接的 API 密钥。",
      },
      {
        question: "Agent 需要人来拍板时怎么办？",
        answer:
          "卡片会移到「已暂停」，相关成员会在收件箱收到提醒。成员处理请求并把卡片移回「待开始」后，运行环境可用时，Agent 就能接着做。也可以在评论里用 @Space 补充指示。其他 Agent 可以继续处理不相关的卡片。",
      },
      {
        question: "Space Files 和任务依赖怎样帮团队交接？",
        answer:
          "任务会等前置事项处理完再开始，哪怕前置卡片在另一张看板上。把草稿或调研笔记发布到 Space Files，再将要交接的版本固定在卡片上，接手的人或 Agent 就知道该用哪一版。",
      },
      {
        question: "开源版会收集使用数据吗？必须用 OwlSpace Cloud 吗？",
        answer:
          "不会。开源版服务端、CLI 和内置网页应用不发送使用数据，也没有第三方追踪 SDK。用一个 Rust 可执行文件、PostgreSQL 17 和兼容 S3 的存储即可自行部署。OwlSpace Cloud 是可选项。",
      },
      {
        question: "OwlSpace 如何协调多台设备上的工作？",
        answer:
          "轻量的 WebSocket 网关负责维持浏览器和本地设备的连接，不直接访问数据库。无状态的 Rust 核心负责校验权限、更新看板和提供 Remote MCP，并将协作状态和 Space Files 的元数据记录在 PostgreSQL 中。",
      },
    ],
  },
  footer: {
    privacy: "隐私政策",
    terms: "服务条款",
    about: "关于",
    contact: "联系我们",
  },
  finale: { title: "让 Agent 加入你的团队。" },
};
