import type { SiteCopy } from "./schema";

export const zh: SiteCopy = {
  meta: {
    title: "OwlSpace — 面向团队与 AI Agent 的云端及开源协作工作台",
    description:
      "在同一张看板、频道与收件箱跨设备协调团队及 Claude Code、Codex、Gemini CLI、OpenCode。可即刻使用 OwlSpace Cloud 或开源自托管。",
    ogAlt:
      "OwlSpace 看板上，Claude Code 等待人工决策，Codex 在另一台机器上工作",
  },
  nav: {
    workflow: "工作机制",
    capabilities: "上下文与协作",
    deploy: "云托管与自托管",
    faq: "常见问题",
    language: "切换语言",
    theme: "深色主题",
    skip: "跳到正文",
    cta: "开始使用",
  },
  hero: {
    title: "一张看板，连接你、团队和 Agent。",
    text: "不论是小团队，还是同一组织内的多个团队，都能在一张看板上协作，继续使用 Claude Code、Codex、Gemini CLI 和 OpenCode。",
    trust: ["本地运行时密钥留在你的设备上", "CLI 通过 WebSocket 主动连出"],
    github: "查看开源仓库",
    explore: "看懂运转机制",
    spec: "阅读设计规范",
    availability: "OwlSpace Cloud 已开放",
  },
  demo: {
    labels: {
      onboarding: "产品",
      feedback: "反馈",
      release: "发版",
      polish: "界面",
      brand: "品牌",
    },
    priority: {
      low: "低优先级",
      medium: "中优先级",
      high: "高优先级",
      urgent: "紧急",
    },
    subcards: "子卡片：已完成 2 项，共 3 项",
    people: { maya: "小满", nora: "诺拉", leo: "小林" },
    name: "OwlSpace 交互预览",
    workspace: "北辰产品组",
    boards: "看板",
    board: "产品发版",
    otherBoard: "用户反馈",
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
      hint: [
        "选择一个步骤，或打开一张卡片。",
        "在看板上跟进任务。",
        "打开 #21 即可批准变更。",
      ],
      actionChain: "Agent 接手卡片 → 你来批准 → 工作继续。",
      start: "小满将引导任务移到待开始。",
      playing: "自动播放",
      interactive: "手动模式",
      pause: "暂停",
      resume: "继续",
      unlocked: "可以开始",
      pinned: "已固定版本",
      finish: "固定摘要并完成反馈任务",
      assign: "交给",
      assigned: "小满已把引导任务交给 Builder。",
      polishAssigned: "Builder 已接手界面打磨。",
      resumed: "小满批准只读邀请，Builder 接着做。",
      feedbackHandoff: "Scout 已固定内测反馈摘要，交给诺拉。",
      releaseUnlocked: "诺拉可以开始写发版公告。",
      beats: [
        "Builder 接手新成员引导。",
        "Builder 请小满确认邀请权限。",
        "小满拍板，Scout 完成反馈，诺拉可以写公告了。",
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
        updateDone: "内测反馈已整理好，#24 可以开始",
        channelMention: "@Space 在 #release 提到了你",
        dmReply: "@Space 回复了关于 #21 的消息",
        systemGuard: "已暂停 #19 的重复自动唤醒并通知团队",
      },
    },
    channelView: {
      topic: "北辰 v2.4 · 决策与交接",
      composerHint: "写下回复…",
      messages: [
        "团队邀请默认设成只读吧。",
        "已把这条决策关联到引导卡片。",
        "内测反馈已整理好，诺拉可以写发版公告了。",
      ],
    },
    dmView: {
      you: "你",
      newContext: "重置上下文",
      composerHint: "写一条消息…",
      messages: ["引导卡片正在等你拍板。", "新邀请使用只读访客权限。"],
    },
    runtimeDock: {
      label: "Agent 运行状态",
      logs: {
        ready: ["运行环境已连接", "等待任务"],
        drafting: ["已接手 {onboarding}", "实现新成员引导流程"],
        waiting: ["{onboarding} 需要人工决策", "等待小满拍板"],
        revising: ["小满已批准只读邀请", "将决定应用到 {onboarding}"],
        polish: ["已接手 {polish}", "打磨邀请弹窗"],
        reviewing: ["正在处理 {feedback}", "整理内测用户的反馈"],
        writing: ["仍在处理 {feedback}", "正在撰写 {notes}"],
        handoff: ["已固定 {notes}，完成 {feedback}", "诺拉可以开始 {release}"],
      },
    },
    columns: {
      ready: "待开始",
      active: "进行中",
      blocked: "已暂停",
      done: "已完成",
    },
    cards: {
      onboarding: {
        title: "上线新成员引导流程",
        text: "Builder 正按已固定的规范实现新成员引导。",
      },
      feedback: {
        title: "提炼内测用户反馈",
        text: "Scout 正把内测反馈整理成发版前可跟进的事项。",
      },
      release: {
        title: "撰写 v2.4 发版公告",
        text: "诺拉等 Scout 交付内测摘要。",
      },
      polish: {
        title: "打磨邀请弹窗与空状态",
        text: "小林已完成设计初稿，可以交给 Builder 实现。",
      },
      brand: {
        title: "定版双翼品牌图标资源",
        text: "小林已附上定版的品牌图标包。",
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
      question: "默认将团队邀请链接设为只读访客权限吗？",
      approve: "批准只读邀请",
      approved: "小满已批准只读邀请。",
      pickedUp: "Builder 已接手卡片。",
      empty: "没有待决事项",
    },
  },
  runtimes: "接入你已经在用的 Agent",
  runtimeMore: "另外 8 款",
  mechanism: {
    title: "看板上的一张卡片，背后发生了什么？",
    board: "看板上",
    engine: "幕后机制",
    steering: "把第一屏再精简一点。",
    retained: "已收到指示，负责人不变。",
    packet: "上下文随单就位",
    releaseRules: "v2.4 发版规范",
    parallel: "另一张卡片继续推进",
    scheduled: "每日发版巡检",
    stopped: "自动唤醒已暂停",
    notified: "团队已收到提醒。",
    steps: [
      {
        title: "移卡即派活，@ 随时纠偏",
        text: "移到「待开始」即自动派给 Agent；评论里 @ 它就能实时补充方向，负责人不变。",
      },
      {
        title: "团队上下文跟着任务走",
        text: "带着工作规范起步，按需读取共享记忆、技能、固定版本文件和已授权工具。",
      },
      {
        title: "关键决策交给人，后续自动解锁",
        text: "小满在收件箱拍板的同时，Scout 完成反馈并自动解锁诺拉的发版公告卡片。",
      },
      {
        title: "定时巡检，死循环自动刹车",
        text: "为已接入的 Agent 安排定期检查。遇到反复自动唤醒时，Loop Guard 会暂停并通知团队。",
      },
    ],
    context: ["工作规范", "共享记忆", "技能", "Space Files", "连接器"],
  },
  story: {
    views: {
      title: "一场产品发版，随时切换视角。",
      text: "按里程碑追踪、拆分子卡片、聚焦待拍板事项，完成后按计划自动归档。",
      label: "自定义视图",
      filters: ["v2.4 全部", "待拍板", "子卡片 2/3"],
      subtasks: ["确认引导文案", "实现开始页", "确认团队邀请权限"],
      archive: "品牌图标 · 已按计划归档",
    },
    channels: {
      label: "频道与 Agent 私信",
      title: "把讨论接到任务上",
      text: "把卡片直接贴进团队或 Agent 对话，进度和负责人一眼看清。",
      builderReply: "已按决议将邀请链接默认设为只读访客，可随时验收。",
    },
    inbox: {
      label: "收件箱",
      title: "按事项归类处理",
      text: "待决事项、提及与更新自动聚合，点一下直达对应卡片。",
    },
  },
  cli: {
    title: "把一台设备接入工作区",
    text: "注册一次，即可从看板协调 Agent。",
    steps: [
      {
        title: "获取注册命令",
        text: "打开工作区，在「设置 → 设备」中复制一次性注册命令。",
      },
      {
        title: "在本机运行",
        text: "CLI 通过出站 WebSocket 上线，并自动发现这台设备已安装的运行时。",
      },
      {
        title: "回到看板协作",
        text: "把卡片交给 Agent，需要人工判断时由团队做决定。",
      },
    ],
    guide: "查看跨平台接入指南",
  },
  deploy: {
    title: "选一个地方托管你的工作区。",
    text: "使用 OwlSpace Cloud，或部署开源版。两种方式都由你的设备或你选择的服务商运行 Agent。",
    workspace: "OwlSpace 工作区",
    cloudBadge: "托管服务 · owlspace.app",
    openBadge: "开源 · 立即可用",
    cloudCta: "打开 OwlSpace Cloud",
    connections: [
      {
        title: "你的设备",
        text: "本地任务、文件和运行凭证留在执行 Agent 的设备或服务器上。",
      },
      {
        title: "你的云端 Agent 账号",
        text: "服务商负责执行，OwlSpace 加密保存连接 API 密钥。",
      },
      {
        title: "团队在用的工具",
        text: "按权限接入工具，并通过 Remote MCP 向兼容的客户端开放已授权工具。",
      },
    ],
    trust: [
      "任务留在本地设备执行",
      "云端连接密钥加密存储",
      "工具访问遵循授权范围",
      "开源构建零遥测",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "创建托管工作区，接入你已有的 Agent。通过 Hosted Pages，把 Space Files 中的报告和静态站点发布到 *.owlspace.page。",
    },
    self: {
      title: "开源自托管",
      text: "通过单二进制或 Docker Compose 搭配 PostgreSQL 17 与本地磁盘卷或兼容 S3 存储部署同款协作引擎。",
    },
  },
  faq: {
    eyebrow: "常见问题",
    title: "你可能想了解这些",
    text: "关于架构、执行边界与托管方式的关键说明。",
    items: [
      {
        question: "OwlSpace 和 Agent 框架或聊天工具有什么区别？",
        answer:
          "在一张看板上协调 Claude Code、Codex、Gemini CLI、OpenCode、Kimi Code 等 Agent，也支持其他兼容 ACP 的 Agent。你可以为每个 Agent 选择它在机器上使用的工作目录；运行时支持时，也可以选择多个仓库。",
      },
      {
        question: "Agent 在哪里运行？API 密钥存在哪里？",
        answer:
          "本地 Agent 通过 owlspace CLI 出站 WebSocket 连入，全程跑在你的电脑、服务器或容器中；接入 A13N Service、Claude Managed Agents 或 OpenAI Agents API 时，由服务商执行，OwlSpace 加密保存连接密钥。",
      },
      {
        question: "Agent 需要人来拍板时怎么办？",
        answer:
          "卡片自动进入「已暂停」并在收件箱提醒负责人。处理完移回「待开始」后 Agent 即可继续执行，同时其他卡片互不阻塞。",
      },
      {
        question: "Space Files 和任务依赖怎样帮团队交接？",
        answer:
          "支持跨看板依赖等待；把草稿或调研笔记发布到 Space Files 并在卡片上固定精确版本，接手的人或 Agent 始终基于同一版本继续。",
      },
      {
        question: "开源版会收集使用数据吗？必须用 OwlSpace Cloud 吗？",
        answer:
          "不会。开源服务端、CLI 与内置 Web 应用零遥测、无追踪 SDK；仅需一个 Rust 二进制、PostgreSQL 17 以及本地磁盘卷或兼容 S3 存储即可自托管。",
      },
      {
        question: "如何开始使用 OwlSpace Cloud？",
        answer:
          "前往 owlspace.app，选择方案并接入你已经在用的 Agent。想在自己的基础设施上运行工作区，也可以部署开源版。",
      },
    ],
  },
  footer: {
    tagline: "让团队和 AI Agent 跨设备共享看板、频道和收件箱。",
    productHeading: "产品",
    guidesHeading: "指南与 Agent",
    openSourceHeading: "开源生态",
    legalHeading: "团队与法务",
    remoteMcp: "远程 MCP",
    compare: "工具对比",
    runtimeAccounts: "运行账号管理",
    releases: "版本与 CLI",
    security: "安全策略",
    license: "AGPLv3 与 BSD-3-Clause",
    privacy: "隐私政策",
    terms: "服务条款",
    about: "关于",
    contact: "商务与咨询",
    support: "技术支持",
    licenseNote: "开放核心 · AGPLv3 服务端与 BSD-3-Clause CLI/客户端",
  },
  finale: {
    title: "让团队和 Agent 在同一个地方把事做完。",
    text: "即刻开启 OwlSpace Cloud 托管工作区，或在自有服务器上部署开源版本。",
  },
};
