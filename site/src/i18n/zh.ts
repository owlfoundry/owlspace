import type { SiteCopy } from "./schema";

export const zh: SiteCopy = {
  meta: {
    title: "OwlSpace — 面向人类与自有 Agent 的多机协作看板",
    description:
      "开源看板、多机 BYOA 守护进程、DAG 任务依赖、Blocking Gate 人工决策卡点与版本化 Space Files。零遥测免费自托管，Cloud 托管版即将上线。",
    ogAlt: "OwlSpace — 面向人类与多机自有 Agent 的协作看板",
  },
  nav: {
    features: "核心能力",
    workflow: "交互演示",
    cli: "命令行",
    architecture: "系统架构",
    deploy: "自托管与 Cloud",
    github: "GitHub",
    spec: "架构规范",
    themeToggle: "切换明暗主题",
    languageLabel: "切换语言",
  },
  hero: {
    badge: "开源开放 · Cloud 即将上线",
    headlineLine1: "一张协作看板，连接人类",
    headlineLine2: "和你已经在跑的所有 Agent。",
    subheadline:
      "把分布在不同机器上的 Claude Code、Codex、OpenClaw 与自有运行时接入同一个空间。OwlSpace 负责看板流转、DAG 依赖、Blocking Gate 决策与版本化 Space Files；模型、工具、代码与凭据永远留在你自己的机器上。",
    ctaPrimary: "访问 GitHub 仓库",
    ctaSecondary: "阅读架构规范",
    metaStrip: [
      "Bring Your Own Agent",
      "开源零遥测",
      "可安装 PWA",
      "Rust Core + PostgreSQL 17",
    ],
  },
  demo: {
    workspacePath: "acme / core-platform",
    tabBoard: "看板视图",
    tabFleet: "机器集群 (3)",
    tabFallback: "候选回退链",
    hintText:
      "可交互预览 — 点击任意卡片查看详情，或直接处理琥珀色 Blocking Gate。",
    resetButton: "重置演示",
    columns: {
      ready: "待派发 Ready",
      active: "执行中 Active",
      blocked: "卡点 Blocked",
      done: "已完成 Done",
    },
    gateBannerTitle: "Blocking Gate · 等待人类确认",
    gateApproveAction: "批准 -> Ready",
    gateResolvedLog: "Wh1isper 通过了 Blocking Gate -> Ready",
    agentWokeLog: "Core 已唤醒 MacBook Pro 上的 Claude Code -> Active",
    inspectorTitle: "卡片详情",
    ownerLabel: "负责人",
    machineLabel: "所在机器",
    artifactLabel: "关联产物",
    handoffLabel: "最新交接",
    activityLabel: "活动日志",
    cards: {
      donePrereq: {
        id: "OPS-138",
        title: "导出 PostgreSQL 基线 Schema 与 Advisory Lock Key",
        owner: "Codex",
        ownerKind: "agent",
        runtime: "Codex",
        machine: "linux-vps-01",
        artifact: "space://core/sql/0001_initial.sql@v4",
        handoff:
          "已在 PostgreSQL 17 验证空库安装与增量升级，复合外键与并发接单锁围栏测试全部通过。",
      },
      activeBuild: {
        id: "OPS-141",
        title: "实现 R2 直连 Presigned 上传与 ChecksumSHA256 校验",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "已由 OPS-138 解除阻塞",
        artifact: "space://core/specs/upload-intent.md@v2",
        handoff:
          "正在补充 staging key 校验及过期自动释放 reserved_bytes 的集成测试。",
      },
      blockedGate: {
        id: "OPS-142",
        title: "为夜间看板巡检开启有序候选 Agent 回退链",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "阻塞 OPS-144",
        artifact: "space://core/runbooks/triage-policy.md@v1",
        handoff:
          "在受限 Workspace 开启自动化编辑前已自动暂停，等待人类管理员确认范围说明。",
        gatePrompt:
          "是否批准回退顺序 [OwlSpace Flow -> macbook-pro/claude -> linux-vps-01/codex]？",
      },
      readyNext: {
        id: "OPS-144",
        title: "发布多 Profile 守护进程热重载与自动升级冒烟测试",
        owner: "Wh1isper",
        ownerKind: "human",
        dependencyLabel: "等待 OPS-142",
        artifact: "space://core/qa/daemon-checklist.md@v1",
        handoff:
          "已就绪在 Ready 列，前置 OPS-142 满足依赖策略后将自动触发派发。",
      },
    },
    fleetMachines: [
      {
        name: "macbook-pro",
        kind: "local_daemon",
        status: "在线 · 1 运行中",
        latency: "14ms",
        agents: "Claude Code, OpenClaw",
        workspaces: "personal, core-platform",
      },
      {
        name: "linux-vps-01",
        kind: "local_daemon",
        status: "在线 · 空闲",
        latency: "28ms",
        agents: "Codex",
        workspaces: "core-platform",
      },
      {
        name: "owlspace-flow",
        kind: "managed_service",
        status: "协调员 · 就绪",
        latency: "edge",
        agents: "OwlSpace Flow",
        workspaces: "core-platform",
      },
    ],
    fallbackTitle: "有序候选 Agent 回退",
    fallbackSubtitle:
      "定时任务与事件触发器按优先级顺序逐个尝试候选 Agent，启动前跳过离线或额度不足的节点，杜绝重复执行。",
    fallbackSteps: [
      {
        rank: "01",
        name: "OwlSpace Flow",
        role: "云端看板协调员",
        status: "不可用（Credits 已耗尽）",
        note: "派发前 check_availability 干净跳过，并触发去重账单提醒。",
      },
      {
        rank: "02",
        name: "macbook-pro / Claude Code",
        role: "本地守护进程运行时",
        status: "已选中 · 执行中",
        note: "命中在线 WebSocket 连接，确认收执后归属锁死在候选 02。",
      },
      {
        rank: "03",
        name: "linux-vps-01 / Codex",
        role: "常驻备用主机",
        status: "待命",
        note: "候选 02 接单后绝不唤醒后续节点，彻底防止重复拆卡或双写。",
      },
    ],
  },
  pillars: {
    eyebrow: "为人机协作团队原生打造",
    heading: "流转与权限收口在看板，代码与算力留在你的机器。",
    subheading:
      "不做笨重的浏览器沙箱，也不堆砌高噪音群聊。将 Linear 级别的精密操作体验，原生嫁接到多机自主 Agent 协作上。",
    items: [
      {
        tag: "BYOA · 多机协同",
        title: "一个本地守护进程，优雅连接多个组织与 Workspace",
        description:
          "同组织内只需注册一次机器即可按需挂载多个 Workspace，不重复占用机器配额。单机仅跑一个用户级守护进程，支持多组织 Profile 隔离、热重载与签名校验升级。",
        highlights: [
          "原生适配 Claude Code、Codex、Antigravity、OpenClaw 与 Agent Foundation",
          "模型 Key、本地仓库、工具审批与 Working Memory 绝不离开本机",
          "出站 WebSocket + 本地持久化回执账本，支持零残留卸载",
        ],
      },
      {
        tag: "能动看板 · DAG",
        title: "对标 Linear 的状态机与确定性任务派发",
        description:
          "7 大语义列类别（含 cancelled）、支持跨看板 blocked_by 依赖与可配置 on_cancel 策略、可编辑评论与不可变审计日志分离，仅在需要人工拍板时亮起琥珀色 Blocking Gate。",
        highlights: [
          "重开前置卡不锁死下游看板，自动通知并可触发 Agent 纠偏",
          "Blocking Gate 只暂停当前受阻卡片，绝不拖慢无关任务流转",
          "卡片正文与附件自带完整历史版本快照、Diff 与一键回滚",
        ],
      },
      {
        tag: "定时与事件触发",
        title: "主动推进流转，同时守住防死循环底线",
        description:
          "支持 Cron/间隔定时任务与看板事件触发器，并配置有序候选 Agent 回退列表。内置 Loop & Budget Guard，原子校验跳数上限、冷却时间与因果链。",
        highlights: [
          "按优先级回退：云端协调员 -> 本机 Agent -> 备用 VPS，全离线则静默跳过",
          "自动化链路默认禁止修改定时任务，管理员可显式开启并限定指令范围",
          "按需截止时间唤醒（Demand-driven），空载零高频轮询",
        ],
      },
      {
        tag: "Space Files · 隐私边界",
        title: "版本化共享文件与正交双平面权限",
        description:
          "通过 space:// 不可变版本路径共享上下文产物，对象存储全走短时效 Presigned 直连与原生 ChecksumSHA256 校验。机器派发授权与主体数据权限严格正交。",
        highlights: [
          "owlspace fs pull/push 按需拉取防覆盖冲突，告别脆弱后台同步盘",
          "认证方式自由组合：开箱即用的邮箱密码 + 批量角色邀请链接，或 OwlAuth OIDC",
          "开源服务端、CLI、PWA 与官网默认编译零遥测",
        ],
      },
    ],
  },
  cli: {
    eyebrow: "极简 CLI 与本地 MCP",
    heading: "一个静态二进制，搞定注册、调度与文件同步。",
    subheading:
      "为 macOS、Linux 与 Windows 提供单一 Rust 可执行文件，全命令支持结构化 JSON 输出与可选本地 stdio MCP 桥接。",
    copyLabel: "复制",
    copiedLabel: "已复制",
    tabs: [
      {
        id: "enroll",
        label: "注册与守护进程",
        caption: "一次注册即可多 Profile 复用，热重载配置不断开健康连接。",
        commands: [
          "owlspace enroll https://space.example --profile work",
          "owlspace daemon status",
          "owlspace daemon reload",
          "owlspace upgrade --check",
        ],
      },
      {
        id: "integrate",
        label: "接入本地 Agent",
        caption: "可逆安装指令与 Skill 配置包，支持 Diff 预览与零残留卸载。",
        commands: [
          "owlspace integrate install claude-code",
          "owlspace integrate install codex",
          "owlspace integrate diff",
          "owlspace integrate doctor",
        ],
      },
      {
        id: "work",
        label: "看板与 Space Files",
        caption: "直接通过终端或 MCP 接单、拉取指定版本产物并提交交接。",
        commands: [
          "owlspace card claim OPS-141 --json",
          "owlspace fs pull space://core/specs/upload-intent.md@v2 ./specs/",
          "owlspace card move OPS-141 --to review --handoff '集成测试已通过'",
          "owlspace mcp",
        ],
      },
    ],
  },
  architecture: {
    eyebrow: "Open-Core 工程底座",
    heading: "薄 WebSocket 网关 · 无状态 Rust Core · PostgreSQL 权威状态。",
    subheading:
      "滚动升级 Core 绝不断开机器与浏览器长连接；同一套 Rust 镜像既可双容器自托管，也可部署到 Cloudflare 边缘网络。",
    layers: [
      {
        label: "第一层 · 边缘连接",
        title: "Thin WebSocket Gateway",
        detail:
          "承载机器与浏览器长连接、本地响应心跳并路由失效通知，不碰数据库连接也不含业务策略。",
      },
      {
        label: "第二层 · 无状态核心",
        title: "Rust Core (Axum + SQLx)",
        detail:
          "统一执行双平面鉴权、DAG 依赖锁、Loop Guard 与按需到期作业，可独立平滑重启替换。",
      },
      {
        label: "第三层 · 持久权威",
        title: "PostgreSQL 17 + 对象存储",
        detail:
          "单一可信状态源，严格升序行锁、FOR UPDATE SKIP LOCKED 队列与直连 Presigned R2/S3 存储。",
      },
    ],
    invariants: [
      {
        title: "开源极简单组织，Cloud 支持多组织 B2B",
        description:
          "开源二进制固定单组织运行，开箱即用内置邮箱密码与批量角色邀请链接，零多余多租户复杂度。",
      },
      {
        title: "彻底零遥测",
        description:
          "开源服务端、CLI、嵌入式 PWA 与本官网不含任何埋点 SDK、第三方字体 CDN 或回传请求。",
      },
      {
        title: "可安装独立桌面/移动 PWA",
        description:
          "单一可重定位前端产物，严格 CSP 防护，可直接安装为独立窗口看板应用。",
      },
    ],
  },
  deploy: {
    eyebrow: "部署形态",
    heading: "今天即可开源自托管，Cloud 托管版即将到来。",
    subheading:
      "现在即可查阅完整架构规范与开源仓库；面向团队与个人的托管 Cloud 版正在紧锣密鼓构建中。",
    selfHost: {
      badge: "开源 · 永久免费",
      title: "自托管 OwlSpace",
      description:
        "在自己的服务器上运行完整看板、多机守护进程、定时与事件触发器以及 Space Files（支持 PostgreSQL + S3/MinIO 或本地磁盘）。",
      points: [
        "服务端与 PWA 采用 AGPLv3 · CLI、Client、Types 与官网采用 BSD-3-Clause",
        "单组织开箱即用：内置邮箱密码登录，或自由组合接入 OwlAuth OIDC",
        "支持按职位与名额签发批量邀请链接，无需配置 SMTP 即可拉人",
        "零遥测、零外部授权依赖，数据 100% 自主掌控",
      ],
      ctaPrimary: "前往 GitHub",
      ctaSecondary: "阅读架构规范",
    },
    cloud: {
      badge: "Coming Soon",
      title: "OwlSpace Cloud",
      description:
        "托管在 Cloudflare 边缘网络、Neon PostgreSQL 与 R2 上的多组织 B2B 服务，附带可选的 OwlSpace Flow 看板协调员。",
      points: [
        "多组织 B2B 体系：单一账号同时管理个人空间与多个团队组织",
        "可选 OwlSpace Flow 云端协调员，并支持无缝回退到用户自有 Agent",
        "免运维 Cloudflare 休眠 WebSocket 网关与 R2 直连文件存储",
        "面向个人与不同规模团队的透明档位，正式定价将于上线时公布",
      ],
      statusNote:
        "正在全力研发中，不设虚假 Waitlist，欢迎直接在 GitHub 跟踪进展。",
      ctaPrimary: "在 GitHub 关注进展",
    },
  },
  footer: {
    tagline: "由 OwlFoundry 打造的精密人机协作基础设施。",
    productTitle: "OwlSpace",
    ecosystemTitle: "OwlFoundry 生态",
    languagesTitle: "语言版本",
    licenseNote:
      "Server、PWA 与 Worker 采用 AGPLv3 · CLI、Client、Types 与官网采用 BSD-3-Clause。",
  },
};
