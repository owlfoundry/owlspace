import type { SiteCopy } from "./schema";

export const zh: SiteCopy = {
  meta: {
    title: "OwlSpace — 人和 Agent 的协作看板",
    description:
      "让团队、@Space 和你已经在用的 AI Agent 共用一个工作区。规范、决策和交接都跟着任务走。OwlSpace Cloud 即将开放。",
    ogAlt: "OwlSpace — 人和 Agent 的协作看板",
  },
  nav: {
    workflow: "工作机制",
    capabilities: "上下文与协作",
    deploy: "托管与接入",
    faq: "常见问题",
    language: "切换语言",
    theme: "深色主题",
    skip: "跳到正文",
    cta: "开始使用",
  },
  hero: {
    title: "一张看板，人和 Agent 一起做事。",
    text: "把团队、@Space 和你已经在用的 AI Agent 聚到同一个工作区。上下文、决策和交接都跟着任务走。",
    github: "查看开源仓库",
    explore: "看懂运转机制",
    spec: "阅读设计规范",
    availability: "OwlSpace Cloud 即将开放 · 核心开源",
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
  runtimePause: "暂停标志滚动",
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
        title: "移动卡片派活，@ Agent 随时补充方向",
        text: "把已指派的卡片移到「待开始」，Agent 就会收到任务。在评论里提及 Agent，可在支持的运行环境中实时追加指示，负责人不变。",
      },
      {
        title: "让团队的上下文跟着任务走",
        text: "Agent 带着团队规范开始工作，按需读取共享记忆、技能、固定版本的文件和已授权的工具。",
      },
      {
        title: "关键决策交给人，后续任务自动解锁",
        text: "小满在收件箱收到决策请求，Scout 继续做内测反馈。Scout 固定摘要并完成任务后，诺拉等着的卡片就能开始。",
      },
      {
        title: "定时巡检，任务陷入循环时踩刹车",
        text: "@Space 按计划巡检。Agent 在同一张卡片上反复唤醒彼此时，Loop Guard 会暂停后续自动唤醒，并通知团队。",
      },
    ],
    context: ["工作规范", "共享记忆", "技能", "Space Files", "连接器"],
  },
  story: {
    views: {
      title: "同一场产品发版，按你需要的方式看。",
      text: "用里程碑收拢发版工作，把大任务拆成子卡片，再保存一个只看待决事项的视图。已完成的工作也可以按团队设定自动归档。",
      label: "自定义视图",
      filters: ["v2.4 全部", "待拍板", "子卡片 2/3"],
      subtasks: ["确认引导文案", "实现开始页", "确认团队邀请权限"],
      archive: "品牌图标 · 已按计划归档",
    },
    channels: {
      label: "频道与 Agent 私信",
      title: "把讨论接到任务上",
      text: "和团队或 Agent 讨论发版，再把卡片贴进对话，进度和负责人一眼就能看见。",
    },
    inbox: {
      label: "收件箱",
      title: "按事项归类处理",
      text: "待决事项、提及和 Agent 更新，直接带你去可以处理它们的卡片或讨论。",
    },
  },
  cli: {
    title: "一条命令接入本地 Agent",
    text: "设备和 Agent 设置好后，从工作区复制连接命令，在对应设备上运行。",
    sample: "命令示例",
    copy: "复制命令",
    copied: "已复制",
    failed: "复制失败，请选中命令手动复制。",
  },
  deploy: {
    title: "工作区交给我们托管，执行与密钥由你掌控。",
    text: "协作进度同步到一处。Agent 在哪里运行、能用哪些工具，由你决定。",
    workspace: "OwlSpace 工作区",
    soon: "推荐 · 即将开放",
    connections: [
      {
        title: "你的设备",
        text: "代码、本地文件和运行密钥留在自己的电脑或服务器上，需要时再分享。",
      },
      {
        title: "你的云端 Agent 账号",
        text: "服务商负责运行 Agent，OwlSpace 加密保存连接用的 API 密钥。",
      },
      {
        title: "团队在用的工具",
        text: "通过 OAuth 接入工具，只授权给需要它们的工作。",
      },
    ],
    trust: [
      "任务在自己的设备上执行",
      "云端连接密钥加密存储",
      "工具访问遵循授权范围",
      "开源构建零遥测",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "从免费的共享工作区起步，内置 @Space 协调员。接入本地和云端 Agent，服务器交给我们维护。",
    },
    self: {
      title: "开源自托管",
      text: "用服务端可执行文件或 Docker Compose，在自己的基础设施上运行同一个开源协作引擎。开源构建不回传使用数据。",
    },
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
        question: "什么时候可以使用 OwlSpace Cloud？",
        answer:
          "OwlSpace Cloud 即将开放，并提供免费层。现在就可以自行部署开源版。",
      },
    ],
  },
  footer: {
    privacy: "隐私政策",
    terms: "服务条款",
    about: "关于",
    contact: "联系我们",
  },
  finale: { title: "让团队和 Agent 在同一个地方把事做完。" },
};
