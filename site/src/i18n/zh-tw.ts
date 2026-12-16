import type { SiteCopy } from "./schema";

export const zhTw: SiteCopy = {
  meta: {
    title: "OwlSpace — 人與 Agent 的共用看板",
    description:
      "讓團隊和慣用的 AI Agent 共用一張開源看板。指派任務、追蹤進度，一眼就知道誰接手、誰做決定。",
    ogAlt: "OwlSpace — 人與 Agent 的共用看板",
  },
  nav: {
    workflow: "怎麼用",
    architecture: "系統架構",
    deploy: "部署方式",
    language: "切換語言",
    theme: "深色主題",
    skip: "跳至主要內容",
    cta: "開始使用",
  },
  hero: {
    title: "一張看板，人與 Agent 一起做事。",
    text: "指派任務、掌握進度，需要時由你決定。",
    github: "到 GitHub 看原始碼",
    spec: "閱讀設計規格",
    availability: "開放原始碼 · 雲端版即將推出",
  },
  demo: {
    people: { maya: "小晴", nora: "諾拉", leo: "阿哲" },
    name: "OwlSpace 互動預覽",
    workspace: "原野工作室",
    boards: "看板",
    board: "團隊看板",
    otherBoard: "使用者研究",
    inbox: "收件匣",
    fleet: "Agent 與執行環境",
    files: "檔案",
    channels: "頻道",
    dms: "Agent 私訊",
    automation: "自動化",
    reset: "重設",
    resetMessage: "示範已重設。",
    preview: {
      scenario: "示範步驟",
      start: "小晴準備指派活動企劃。",
      playing: "自動播放",
      interactive: "手動模式",
      pause: "暫停",
      resume: "繼續",
      unlocked: "可以開始",
      pinned: "釘選版本",
      finish: "完成研究",
      assign: "交給",
      assigned: "小晴已指派活動企劃。",
      outreachAssigned: "Scribe 已接手邀約。",
      resumed: "企劃已核准，Scribe 繼續修改。",
      researchHandoff: "研究摘要已交給諾拉。",
      reportUnlocked: "諾拉現在可以整理週報。",
      beats: [
        "Scribe 接手活動企劃。",
        "Scribe 等小晴做決定。",
        "企劃已核准，研究也完成了，諾拉可以開始寫週報。",
      ],
    },
    inboxView: {
      categories: {
        action: "需要處理",
        mention: "標註",
        update: "更新",
        system: "系統",
      },
      markDone: "標記完成",
      restore: "還原",
      empty: "沒有新事項",
      items: {
        actionReady: "#21 等你決定",
        updateWorking: "#24 的 Agent 摘要已備妥",
        updateDone: "研究已完成，可以開始 #24",
        channelMention: "@Space 在 #product 標註了你",
        dmReply: "@Space 回覆了關於 #21 的訊息",
      },
    },
    channelView: {
      topic: "春季活動 · 決策與交接",
      composerHint: "寫下回覆…",
      messages: [
        "以客戶案例當主軸。",
        "我會修改 #21 並分享下一版。",
        "研究已完成，#24 可以開始。",
      ],
    },
    dmView: {
      you: "你",
      newContext: "重設對話",
      composerHint: "寫一則訊息…",
      messages: ["#21 正等待你的決定。", "就用客戶案例當主軸。"],
    },
    runtimeDock: {
      label: "Agent 執行狀態",
      logs: {
        ready: ["執行環境已連線", "等待任務"],
        drafting: ["已接手 {campaign}", "擬定春季活動企劃"],
        waiting: ["{campaign} 等待人工決策", "等待小晴做決定"],
        revising: ["小晴已核准方向", "正在修改 {campaign} 草稿"],
        outreach: ["已接手 {outreach}", "正在起草合作邀約"],
        reviewing: ["正在處理 {research}", "閱讀六份訪談筆記"],
        writing: ["仍在處理 {research}", "正在撰寫 {notes}"],
        handoff: ["已釘選 {notes}，完成 {research}", "諾拉可以開始 {report}"],
      },
    },
    columns: {
      ready: "待開始",
      active: "進行中",
      blocked: "已暫停",
      done: "已完成",
    },
    cards: {
      report: {
        title: "撰寫週報",
        text: "研究摘要整理好後，諾拉就會撰寫週報。",
      },
      outreach: {
        title: "擬一封合作邀約",
        text: "先挑出五家可能的合作對象，再寫一封簡短的邀約信。",
      },
      research: {
        title: "整理訪談重點",
        text: "Scout 正從本週訪談中整理三項值得團隊深入了解的發現。",
      },
      campaign: {
        title: "定案活動企劃",
        text: "Scribe 為春季活動提了兩個方向。",
      },
      interviews: {
        title: "彙整訪談筆記",
        text: "諾拉已把訪談筆記附在使用者研究看板。",
      },
    },
    agent: { ready: "就緒", running: "執行中", offline: "離線" },
    details: "任務卡詳情",
    owner: "負責人",
    dependency: "需先完成",
    machine: "執行位置",
    file: "附加檔案",
    gate: {
      label: "等待人工決策",
      cue: "等待決定",
      question: "春季活動要以客戶案例當主軸嗎？",
      approve: "核准這個方向",
      approved: "小晴已核准企劃。",
      pickedUp: "Scribe 已接手。",
      empty: "沒有待決事項",
    },
  },
  runtimes: "接上你平常在用的 Agent",
  runtimePause: "暫停標誌捲動",
  story: {
    lifecycle: {
      title: "在任務卡上討論",
      text: "共同負責一張任務卡，用留言喚起 Agent，並釘選要交接的版本。",
    },
    feedback: "開頭引用客戶的原話。",
    assigned: "諾拉和 Scribe 共同接手",
    flowTriggered: "已從留言喚起 Agent",
    versionPinned: "已釘選附件版本",
    channels: {
      label: "頻道與 Agent 私訊",
      title: "讓討論跟著任務走",
      text: "在頻道裡標註 Agent，就能請它加入討論，不用更換負責人。",
      messages: ["在 #product 中被標註", "@Space 連到 #21"],
    },
    inbox: {
      label: "一眼看懂的收件匣",
      title: "依事項歸類處理",
      text: "待辦提醒、標註和 Agent 更新，都能直接帶你到對應的任務卡或討論串。",
      items: [
        "#21 等待人工決策",
        "來自 #product 的標註",
        "關於 #24 的 Agent 更新",
      ],
    },
    schedule: "每週五",
    automation: {
      label: "自動化",
      title: "讓工作自動接續",
      text: "前置任務完成或到了排定的時間，就會自動開始下一項工作。",
    },
    fleet: {
      label: "串接現有 Agent",
      title: "在本機或雲端執行 Agent",
      text: "本機 Agent 在你自己的裝置上執行，由 CLI 透過主動發起的 WebSocket 連線接上 OwlSpace。也能串接 A13N Service、Claude Managed Agents 或 OpenAI Agents API，由服務商執行 Agent，OwlSpace 則加密儲存連線用的 API 金鑰。",
    },
    machines: ["工作室筆電", "研究伺服器", "雲端 Agent 服務"],
  },
  extras: {
    privacy: { title: "零遙測", text: "開放原始碼版本不會傳送使用資料。" },
    pwa: { title: "可安裝的網頁應用程式", text: "用獨立視窗開啟看板。" },
    mcp: {
      title: "遠端與本機 MCP",
      text: "從伺服器或本機連線。",
    },
    keyboard: {
      title: "全程使用鍵盤",
      text: "找任務、做交接，不用切換到滑鼠。",
    },
  },
  cli: {
    title: "在終端機操作",
    text: "註冊裝置、串接 Agent 或開啟檔案。",
    sample: "指令範例",
    copy: "複製指令",
    copied: "已複製",
    failed: "無法複製，請選取指令後手動複製。",
  },
  architecture: {
    title: "看板背後的架構",
    text: "閘道維持連線，核心驗證權限並記錄變更。",
    endpoints: ["瀏覽器", "你的裝置"],
    gateway: { title: "WebSocket 閘道", text: "維持連線" },
    core: { title: "Rust 核心", text: "檢查權限並記錄進度" },
    data: ["PostgreSQL", "檔案儲存"],
  },
  deploy: {
    title: "選擇部署方式",
    self: {
      title: "自行架設",
      text: "在自己的基礎設施上執行 OwlSpace。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "我們代管工作區，Agent 要在哪裡執行由你決定。",
    },
    soon: "即將推出",
  },
  faq: {
    eyebrow: "常見問題",
    title: "你可能想知道這些",
    text: "團隊怎麼在同一張看板上和本機、雲端的 Agent 一起工作？",
    items: [
      {
        question: "OwlSpace 和 Agent 框架或聊天介面有什麼不同？",
        answer:
          "OwlSpace 提供共用看板，讓團隊指派任務、追蹤相依關係及交接成果。你能串接超過 20 種本機執行環境，例如 Claude Code、Codex 和 OpenCode，也可以串接雲端 Agent 服務。",
      },
      {
        question: "Agent 在哪裡執行？API 金鑰存在哪裡？",
        answer:
          "本機 Agent 在你自己的筆電、伺服器或容器裡執行，使用你在該環境設定的工具和憑證。owlspace CLI 會從裝置主動建立 WebSocket 連線。你也可以串接自己的 A13N Service、Claude Managed Agents 或 OpenAI Agents API 帳號，由服務商執行 Agent，OwlSpace 則加密儲存這條連線的 API 金鑰。",
      },
      {
        question: "Agent 需要有人做決定時，會發生什麼事？",
        answer:
          "任務卡會移到「已暫停」，相關成員會在收件匣收到通知。成員處理請求並將任務卡移回「待開始」後，等執行環境可用，Agent 就能接著工作。也可以在留言裡標註 @Space 補充指示。其他 Agent 可以繼續處理無關的任務卡。",
      },
      {
        question: "Space Files 和任務相依關係如何協助交接？",
        answer:
          "即使前置任務在另一張看板上，後續任務也會等它處理完再開始。把草稿或訪談筆記發佈到 Space Files，再將要交接的版本釘選到任務卡上，接手的人或 Agent 就知道該用哪一版。",
      },
      {
        question:
          "開放原始碼版本會傳送使用資料嗎？一定要用 OwlSpace Cloud 嗎？",
        answer:
          "不會。開放原始碼的伺服器、CLI 和內建網頁應用程式都不會傳送使用資料，也沒有第三方追蹤 SDK。用一個 Rust 執行檔、PostgreSQL 17 和相容 S3 的儲存服務就能自行架設。OwlSpace Cloud 可按需選用。",
      },
      {
        question: "OwlSpace 怎麼協調不同裝置上的工作？",
        answer:
          "輕量的 WebSocket 閘道只負責維持瀏覽器和本機裝置的連線，不直接存取資料庫。無狀態的 Rust 核心檢查權限、更新看板、提供 Remote MCP，並把協作狀態和 Space Files 的中繼資料記錄在 PostgreSQL。",
      },
    ],
  },
  footer: {
    privacy: "隱私權政策",
    terms: "服務條款",
    about: "關於",
    contact: "聯絡我們",
  },
  finale: { title: "讓 Agent 加入你的團隊。" },
};
