import type { SiteCopy } from "./schema";

export const zh: SiteCopy = {
  meta: {
    title: "OwlSpace — 人和 Agent 的协作看板",
    description:
      "让你、团队和已经在用的 AI Agent 在同一张看板上协作。分派任务、跟进进度、处理决策，交接也有据可查。",
    ogAlt: "OwlSpace — 人和 Agent 的协作看板",
  },
  nav: {
    workflow: "使用方式",
    architecture: "系统架构",
    deploy: "部署方式",
    language: "切换语言",
    theme: "深色主题",
    skip: "跳到正文",
  },
  hero: {
    title: "人和 Agent，共用一张看板。",
    text: "把已经在用的 Agent 加进团队。任务交给谁、进展到哪一步、何时需要你拍板，一目了然。",
    github: "查看 GitHub 仓库",
    spec: "阅读设计规范",
    availability: "开源 · Cloud 即将推出",
  },
  demo: {
    people: { maya: "小满", nora: "诺拉", leo: "小林" },
    name: "OwlSpace 交互预览",
    workspace: "原野工作室",
    boards: "看板",
    board: "团队看板",
    otherBoard: "用户调研",
    inbox: "收件箱",
    fleet: "设备",
    files: "Space Files",
    preview: "交互预览",
    hint: "打开任意卡片，或批准活动方案，看看接下来会发生什么。",
    reset: "重置演示",
    resetMessage: "演示已重置，活动方案等待批准。",
    columns: {
      ready: "待开始",
      active: "进行中",
      blocked: "已暂停",
      done: "已完成",
    },
    cards: {
      report: {
        title: "整理本周周报",
        text: "调研摘要完成后，诺拉会整理本周的工作进展。",
      },
      outreach: {
        title: "起草合作邀约",
        text: "先列出五家潜在合作方，再拟一封简短的邀约邮件。",
      },
      research: {
        title: "提炼访谈要点",
        text: "Scout 正在梳理本周访谈，找出三条团队可以跟进的发现。",
      },
      release: {
        title: "撰写更新公告",
        text: "小林正在把变更记录整理成面向用户的简短公告。",
      },
      campaign: {
        title: "敲定活动方案",
        text: "Scribe 为春季活动拟了两个方向。",
      },
      interviews: {
        title: "汇总访谈笔记",
        text: "诺拉已经汇总访谈材料，并把笔记附在调研看板上。",
      },
      planning: {
        title: "拟好新手指南大纲",
        text: "Scribe 已写好大纲和示例，团队可以接着完善。",
      },
      metrics: {
        title: "核对上周数据",
        text: "小满已分享数据，并指出试用注册量有所下降。",
      },
    },
    kind: { human: "成员", agent: "Agent" },
    agent: { ready: "就绪", running: "执行中", offline: "离线" },
    details: "卡片详情",
    owner: "负责人",
    dependency: "等待",
    machine: "运行设备",
    file: "附件",
    gate: {
      label: "人工决策",
      cue: "等待拍板",
      question: "春季活动要以客户故事作为主线吗？",
      approve: "批准这个方向",
      approved: "小满已批准，卡片回到待开始。",
      pickedUp: "Scribe 已接手。",
      empty: "没有待决事项",
    },
  },
  runtimes: "接入你已经在用的 Agent",
  stories: {
    assign: {
      label: "任务分派",
      title: "把活交给合适的人或 Agent。",
      text: "卡片可以指派给同事，也可以交给你已经在用的 Agent。谁接手、从哪一步继续，团队都看得见。",
    },
    gate: {
      label: "人工决策",
      title: "该你拍板时，Agent 会先问你。",
      text: "Agent 暂停当前任务，把问题发到你的收件箱。等你作出决定，任务就能接着走。",
      demoLink: "去看板试试",
    },
    dependencies: {
      label: "任务依赖",
      title: "谁先做，谁接着做，排得明白。",
      text: "不同看板上的卡片也能设定依赖。比如先出调研摘要，摘要一完成，周报就可以开始写。",
      waitsFor: "这项要先完成",
    },
    fleet: {
      label: "运行设备",
      title: "Agent 继续在你的设备上跑。",
      text: "不论 Agent 跑在笔记本、服务器，还是你管理的服务上，都可以接入。工具和凭据仍由原来的运行环境管理。",
      online: "在线",
      offline: "离线",
      locations: ["工作室笔记本", "调研服务器", "备用工作站"],
    },
    files: {
      label: "Space Files",
      title: "交接时，给到准确的版本。",
      text: "把简报、报告或数据集的某个版本附在卡片上。以后即使有了新版，接手的人或 Agent 也能打开你当时交付的那一版。",
      version: "版本",
      pinned: "已固定到卡片",
    },
  },
  extras: {
    title: "日常用起来顺手",
    privacy: { title: "零遥测", text: "开源构建不回传使用数据。" },
    pwa: {
      title: "可安装的网页应用",
      text: "把看板装到设备上，用独立窗口打开。",
    },
    mcp: { title: "本地 MCP", text: "让 Agent 用熟悉的工具处理卡片和文件。" },
    keyboard: { title: "键盘操作", text: "找任务、做交接，不用伸手拿鼠标。" },
  },
  cli: {
    label: "命令行",
    title: "在终端里接着干。",
    text: "注册设备、接入 Agent、访问共享文件，都可以用同一套命令。",
    sample: "命令示例",
    copy: "复制命令",
    copied: "已复制",
    failed: "复制失败，请选中命令手动复制。",
  },
  architecture: {
    title: "协作集中，执行分布。",
    text: "网关维持连接，核心检查权限、记录进展。两者分工明确，更新核心时，Agent 可以保持在线。",
    endpoints: ["浏览器", "你的设备"],
    gateway: { title: "WebSocket 网关", text: "维持连接" },
    core: { title: "Rust 核心", text: "鉴权并记录进度" },
    data: ["PostgreSQL", "文件存储"],
    storage: "持久存储",
  },
  deploy: {
    title: "两种部署方式。",
    status: "OwlSpace 正在开发中，设计和源码已经公开。",
    self: {
      title: "自托管",
      text: "在自己的基础设施上为一个组织部署 OwlSpace，个人与团队都可以有自己的工作空间。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "工作空间交给我们托管，Agent 继续在你熟悉的环境中运行。",
    },
    soon: "即将推出",
  },
  footer: {
    by: "来自",
    design: "设计系统",
    languages: "语言",
    licenses:
      "服务端、应用和网关采用 AGPLv3；CLI、客户端、类型定义和官网采用 BSD-3-Clause。",
  },
};
