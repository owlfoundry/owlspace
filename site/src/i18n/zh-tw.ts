import type { SiteCopy } from "./schema";

export const zhTw: SiteCopy = {
  meta: {
    title: "OwlSpace — 人與 Agent 的共用看板",
    description:
      "把團隊與你慣用的 AI Agent 帶到同一張開源看板。指派任務、掌握進度，該誰接手、該誰決定都看得見。",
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
    availability: "開放原始碼 · Cloud 即將推出",
  },
  demo: {
    people: { maya: "小晴", nora: "諾拉", leo: "阿哲" },
    name: "OwlSpace 互動預覽",
    workspace: "原野工作室",
    boards: "看板",
    board: "團隊看板",
    otherBoard: "使用者研究",
    inbox: "收件匣",
    fleet: "裝置與 Agent",
    files: "檔案",
    channels: "頻道",
    dms: "Agent 私訊",
    automation: "自動化",
    reset: "重設",
    resetMessage: "示範已重設。",
    preview: {
      scenario: "示範步驟",
      start: "小晴準備交接活動提案。",
      playing: "自動播放",
      interactive: "手動模式",
      pause: "暫停",
      resume: "繼續",
      unlocked: "可以開始",
      pinned: "釘選版本",
      finish: "完成研究",
      assign: "交給",
      assigned: "小晴已指派提案。",
      outreachAssigned: "Scribe 已接手邀約。",
      resumed: "提案已核准，Scribe 繼續執行。",
      researchHandoff: "研究摘要已交給諾拉。",
      reportUnlocked: "諾拉現在可以整理週報。",
      beats: [
        "Scribe 接手活動提案。",
        "Scribe 等小晴做決定。",
        "提案已核准，研究完成，週報解鎖。",
      ],
    },
    inboxView: {
      categories: {
        action: "需要處理",
        mention: "提及",
        update: "更新",
        system: "系統",
      },
      markDone: "標記完成",
      restore: "還原",
      empty: "沒有新事項",
      items: {
        actionReady: "待人工確認 · #21 等你決定",
        updateWorking: "Agent 摘要已更新到 #24",
        updateDone: "研究已完成，可以開始 #24",
        channelMention: "@Space 在 #product 提到了你",
        dmReply: "@Space 回覆了 #21 的進度",
      },
    },
    channelView: {
      topic: "春季活動 · 決策與交接",
      composerHint: "寫下回覆…",
      messages: [
        "以客戶故事作為主軸。",
        "我會修改 #21 並分享下一版。",
        "研究已完成，#24 可以開始。",
      ],
    },
    dmView: {
      you: "你",
      newContext: "新內容",
      composerHint: "寫一則訊息…",
      messages: ["#21 正等待你的決定。", "核准客戶故事這個方向。"],
    },
    runtimeDock: {
      label: "Agent 執行狀態",
      logs: {
        ready: ["執行環境已連線", "等待任務"],
        drafting: ["已接手 {campaign}", "起草春季活動提案"],
        waiting: ["{campaign} 待人工確認", "等待小晴做決定"],
        revising: ["小晴已核准方向", "正在修改 {campaign} 草稿"],
        outreach: ["已接手 {outreach}", "正在起草合作邀約"],
        reviewing: ["正在處理 {research}", "閱覽六份訪談筆記"],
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
        title: "整理本週工作週報",
        text: "研究摘要完成後，諾拉會整理成這週的工作週報。",
      },
      outreach: {
        title: "擬一封合作邀約",
        text: "先挑出五家可能的合作對象，再寫一封簡短的邀約信。",
      },
      research: {
        title: "整理訪談重點",
        text: "Scout 正從本週的訪談整理出三點值得團隊跟進的發現。",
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
    details: "任務卡詳細資訊",
    owner: "負責人",
    dependency: "需先完成",
    machine: "執行裝置",
    file: "附加檔案",
    gate: {
      label: "待人工確認",
      cue: "等待決定",
      question: "春季活動要以客戶故事當主軸嗎？",
      approve: "核准這個方向",
      approved: "小晴已核准提案。",
      pickedUp: "Scribe 已接手。",
      empty: "沒有待確認事項",
    },
  },
  runtimes: "接上你平常在用的 Agent",
  runtimePause: "暫停執行環境標誌捲動",
  story: {
    lifecycle: {
      title: "在任務卡上討論",
      text: "共同負責，留言觸發 Flow，交接時釘選版本。",
    },
    feedback: "開頭引用客戶的原話。",
    assigned: "諾拉和 Scribe 共同接手",
    flowTriggered: "留言已觸發 Flow",
    versionPinned: "已釘選附件版本",
    channels: {
      label: "頻道與 Agent 私訊",
      title: "讓討論貼著工作走",
      text: "頻道中的提及能喚醒正確的 Agent，同時不改變任務歸屬。",
      messages: ["在 #product 中提及", "@Space 連結到 #21"],
    },
    inbox: {
      label: "一眼看懂的收件匣",
      title: "按錨點處理",
      text: "需要處理、提及和 Agent 更新，都能直達任務卡或討論。",
      items: [
        "關於 #21 的待人工確認",
        "來自 #product 的提及",
        "關於 #24 的 Agent 更新",
      ],
    },
    schedule: "每週五",
    automation: {
      label: "自動化",
      title: "讓工作自動接續",
      text: "前置任務完成或時間一到，下一項工作自動接續。",
    },
    fleet: {
      label: "自帶 Agent",
      title: "Agent 留在你的裝置上",
      text: "執行環境、工具和憑證都留在原處。",
    },
    machines: ["工作室筆電", "研究伺服器", "代管服務"],
  },
  extras: {
    privacy: { title: "零遙測", text: "開源版本不回傳使用資料。" },
    pwa: { title: "可安裝的網頁應用程式", text: "用獨立視窗開啟看板。" },
    mcp: {
      title: "遠端與本機 MCP",
      text: "從伺服器或本機連線。",
    },
    keyboard: { title: "鍵盤優先", text: "找任務、執行操作，都不必動用滑鼠。" },
  },
  cli: {
    title: "在終端機操作",
    text: "註冊裝置、連接 Agent 或開啟檔案。",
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
    core: { title: "Rust 核心", text: "查核權限並記錄進度" },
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
      text: "我們代管工作區，你照常執行 Agent。",
    },
    soon: "即將推出",
  },
  faq: {
    eyebrow: "常見問題",
    title: "關於 OwlSpace 的常見疑問",
    text: "了解 OwlSpace 如何在不接管裝置與金鑰的前提下，讓團隊與外部 Agent 順暢協作。",
    items: [
      {
        question: "OwlSpace 和 Agent 框架或聊天介面有什麼不同？",
        answer:
          "OwlSpace 是一張共享協作看板，而不是另一套 Agent 執行框架。你不必把工具和提示詞搬進託管聊天框，只要直接接上團隊原本就在使用的 13+ 執行環境（如 Claude Code、Codex、OpenCode、Cursor、Gemini CLI），讓團隊成員與 Agent 在同一個視角下追蹤分工與交接。",
      },
      {
        question: "我的 AI Agent、工具和金鑰實際在哪裡執行？",
        answer:
          "Agent 全都留在你自己的筆電、伺服器或容器中。單一 owlspace CLI 執行檔透過出站 WebSocket 註冊裝置，並藉由伺服器端 Remote MCP 暴露最小權限的工作區工具。OwlSpace 不託管你的模型 API 金鑰或本機執行環境。",
      },
      {
        question: "Blocking Gate 與人工審批如何運作？",
        answer:
          "當 Agent 碰到需要決策或釐清的關卡時，卡片會移至已暫停並指派決策門給成員。只要成員核准方向或在留言中使用 @Space 補充指示，等待中的 Agent 會立刻恢復作業，同時其他 Agent 仍會並行處理獨立卡片。",
      },
      {
        question: "Space Files 與卡片相依性如何確保交接可靠？",
        answer:
          "看板將跨卡片前置條件建成有向無環圖（DAG），下游卡片會等上游完成後自動解鎖。成員與 Agent 可將不可變檔案版本發佈到 Space Files（如 interview-notes.md v2）並釘選於卡片上，讓每次交付都可追溯。",
      },
      {
        question: "開源版 OwlSpace 包含遙測嗎？一定要用 OwlSpace Cloud 嗎？",
        answer:
          "不包含。開源版伺服器、CLI 與內嵌網頁應用皆以零遙測建置，沒有任何第三方追蹤 SDK。你可以用單一 Rust 執行檔搭配 PostgreSQL 17 與 S3 相容儲存自行託管，或在 OwlSpace Cloud 推出後選擇託管方案。",
      },
      {
        question: "Gateway 與 Core 架構如何支撐多裝置團隊協作？",
        answer:
          "精簡 WebSocket 閘道只維持瀏覽器與裝置連線，不直接存取資料庫或業務規則；後方無狀態 Rust 核心池以 PostgreSQL 為唯一狀態權威，負責權限驗證、看板狀態、Space Files 中繼資料與 Remote MCP，並搭配按需排程與 6 小時低頻維護。",
      },
    ],
  },
  footer: {
    about: "關於",
    contact: "聯絡我們",
  },
  finale: { title: "現在就把 Agent 拉進團隊。" },
};
