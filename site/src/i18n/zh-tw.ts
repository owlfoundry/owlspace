import type { SiteCopy } from "./schema";

export const zhTw: SiteCopy = {
  meta: {
    title: "OwlSpace — 人與 Agent 的共用看板",
    description:
      "讓團隊、@Space 和慣用的 AI Agent 共用一個工作區。規範、決策與交接跟著任務卡走。OwlSpace Cloud 即將開放。",
    ogAlt: "OwlSpace — 人與 Agent 的共用看板",
  },
  nav: {
    workflow: "運作方式",
    capabilities: "脈絡與協作",
    deploy: "雲端代管與自架",
    faq: "常見問題",
    language: "切換語言",
    theme: "深色主題",
    skip: "跳至主要內容",
    cta: "開始使用",
  },
  hero: {
    title: "一張看板，人與 Agent 一起做事。",
    text: "讓團隊、@Space 和你慣用的 AI Agent 共用一個工作區。工作脈絡、決策與交接都留在任務卡上。",
    github: "查看開源程式碼",
    explore: "看看如何運作",
    spec: "閱讀設計規格",
    availability: "OwlSpace Cloud 即將開放 · 核心開源",
  },
  demo: {
    labels: {
      onboarding: "產品",
      feedback: "回饋",
      release: "發版",
      polish: "介面",
      brand: "品牌",
    },
    priority: {
      low: "低優先",
      medium: "中優先",
      high: "高優先",
      urgent: "緊急",
    },
    subcards: "子任務卡：已完成 2 張，共 3 張",
    people: { maya: "小滿", nora: "諾拉", leo: "小林" },
    name: "OwlSpace 互動預覽",
    workspace: "北辰產品組",
    boards: "看板",
    board: "產品發版",
    otherBoard: "使用者回饋",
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
      start: "小滿把引導任務卡移到「待開始」。",
      playing: "自動播放",
      interactive: "手動模式",
      pause: "暫停",
      resume: "繼續",
      unlocked: "可以開始",
      pinned: "釘選版本",
      finish: "釘選摘要並完成任務",
      assign: "交給",
      assigned: "小滿已把引導任務交給 Builder。",
      polishAssigned: "Builder 已接手介面調整。",
      resumed: "小滿核准了唯讀邀請，Builder 繼續處理。",
      feedbackHandoff: "Scout 已釘選測試回饋摘要，交給諾拉。",
      releaseUnlocked: "諾拉可以開始寫版本公告了。",
      beats: [
        "Builder 接手新成員引導。",
        "Builder 請小滿確認邀請權限。",
        "小滿核准，Scout 完成回饋摘要，諾拉可以寫公告了。",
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
        updateDone: "測試回饋已整理，可以開始 #24",
        channelMention: "@Space 在 #release 標註了你",
        dmReply: "@Space 回覆了關於 #21 的訊息",
      },
    },
    channelView: {
      topic: "北辰 v2.4 · 決策與交接",
      composerHint: "寫下回覆…",
      messages: [
        "團隊邀請預設設成唯讀吧。",
        "我已把這項決策連到引導任務卡。",
        "測試回饋整理好了，諾拉可以開始寫版本公告。",
      ],
    },
    dmView: {
      you: "你",
      newContext: "重設對話",
      composerHint: "寫一則訊息…",
      messages: ["引導任務卡正等你決定。", "新邀請使用唯讀檢視權限。"],
    },
    runtimeDock: {
      label: "Agent 執行狀態",
      logs: {
        ready: ["執行環境已連線", "等待任務"],
        drafting: ["已接手 {onboarding}", "實作新成員引導"],
        waiting: ["{onboarding} 等待人工決策", "等小滿做決定"],
        revising: ["小滿已核准唯讀邀請", "將這項決策套用到 {onboarding}"],
        polish: ["已接手 {polish}", "調整邀請視窗"],
        reviewing: ["正在處理 {feedback}", "整理測試使用者的回饋"],
        writing: ["仍在處理 {feedback}", "正在撰寫 {notes}"],
        handoff: ["已釘選 {notes}，完成 {feedback}", "諾拉可以開始 {release}"],
      },
    },
    columns: {
      ready: "待開始",
      active: "進行中",
      blocked: "已暫停",
      done: "已完成",
    },
    cards: {
      onboarding: {
        title: "推出新成員引導流程",
        text: "Builder 正依照釘選的規格實作新成員引導。",
      },
      feedback: {
        title: "整理測試使用者的回饋",
        text: "Scout 正把測試回饋整理成發版前可以跟進的事項。",
      },
      release: {
        title: "發布 v2.4 版本公告",
        text: "諾拉在等 Scout 整理好測試回饋。",
      },
      polish: {
        title: "調整邀請視窗與空白狀態",
        text: "小林已完成設計初稿，可以交給 Builder 實作。",
      },
      brand: {
        title: "定稿雙翼品牌圖示",
        text: "小林已附上定稿的品牌圖示檔。",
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
      question: "團隊邀請連結要預設為唯讀檢視權限嗎？",
      approve: "核准唯讀邀請",
      approved: "小滿已核准唯讀邀請。",
      pickedUp: "Builder 已接手任務卡。",
      empty: "沒有待決事項",
    },
  },
  runtimes: "接上你平常在用的 Agent",
  runtimePause: "暫停標誌捲動",
  mechanism: {
    title: "一張任務卡背後，發生了什麼？",
    board: "看板上",
    engine: "幕後運作",
    steering: "第一個畫面再簡潔一點。",
    retained: "已收到指示，負責人不變。",
    packet: "任務所需脈絡",
    releaseRules: "v2.4 發版規範",
    parallel: "另一張任務卡繼續進行",
    scheduled: "每日發版檢查",
    stopped: "已暫停自動喚起",
    notified: "已通知團隊。",
    steps: [
      {
        title: "移動任務卡開始工作，用標註調整方向",
        text: "把已指派的任務卡移到「待開始」，Agent 就會收到任務。支援即時調整的執行環境可以直接接收留言，負責人不變。",
      },
      {
        title: "讓團隊的工作脈絡跟著任務走",
        text: "Agent 依照團隊規範開始工作，能按需讀取共用記憶、技能、釘選檔案與已授權的工具。",
      },
      {
        title: "關鍵決策交給人，後續任務接著做",
        text: "小滿在收件匣收到決策請求，Scout 繼續整理測試回饋。Scout 釘選摘要並完成任務後，諾拉就可以開始寫公告。",
      },
      {
        title: "排程例行檢查，遇到循環就暫停",
        text: "@Space 按排程檢查進度。Agent 在同一張任務卡上反覆喚起彼此時，Loop Guard 會暫停後續自動喚起，並通知團隊。",
      },
    ],
    context: ["工作規範", "共用記憶", "技能", "Space Files", "連接器"],
  },
  story: {
    views: {
      title: "同一個產品版本，切換你需要的檢視。",
      text: "用里程碑整理版本、把大任務拆成子任務卡，並儲存只顯示待決事項的檢視。已完成的卡片也能依團隊設定自動封存。",
      label: "已儲存的檢視",
      filters: ["v2.4 全部", "等待決定", "子任務卡 2/3"],
      subtasks: ["確認引導文案", "製作開始畫面", "確認團隊邀請權限"],
      archive: "品牌圖示 · 已依排程封存",
    },
    channels: {
      label: "頻道與 Agent 私訊",
      title: "把討論接到任務上",
      text: "和團隊或 Agent 討論發版，再把任務卡貼進對話，大家都能看到進度與負責人。",
    },
    inbox: {
      label: "收件匣",
      title: "依事項歸類處理",
      text: "待決事項、標註和 Agent 更新，帶你到能處理它們的任務卡或討論串。",
    },
  },
  cli: {
    title: "用一行指令串接本機 Agent",
    text: "設定好裝置和 Agent 後，從工作區複製連接指令，在該裝置上執行。",
    sample: "指令範例",
    copy: "複製指令",
    copied: "已複製",
    failed: "無法複製，請選取指令後手動複製。",
  },
  deploy: {
    title: "工作區由雲端代管，執行與金鑰由你掌握。",
    text: "團隊在同一處同步進度。Agent 要在哪裡執行、能用哪些工具，都由你決定。",
    workspace: "OwlSpace 工作區",
    soon: "推薦 · 即將開放",
    connections: [
      {
        title: "你的裝置",
        text: "程式碼、本機檔案與執行金鑰留在你的筆電或伺服器上，需要時再分享。",
      },
      {
        title: "你的雲端 Agent 帳號",
        text: "由服務供應商執行 Agent，OwlSpace 以加密方式儲存連線用的 API 金鑰。",
      },
      {
        title: "團隊慣用的工具",
        text: "透過 OAuth 串接工具，只將存取權授予需要的工作。",
      },
    ],
    trust: [
      "工作在自己的裝置上執行",
      "加密儲存雲端連線金鑰",
      "工具存取依授權範圍",
      "開放原始碼版本零遙測",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "從免費的共用工作區開始，內建 @Space 協調員。串接本機和雲端 Agent，伺服器由我們維護。",
    },
    self: {
      title: "自行架設開源版",
      text: "用伺服器執行檔或 Docker Compose，在自己的基礎設施上執行同一個開源協作引擎。開源版本不會傳送使用資料。",
    },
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
        question: "何時可以使用 OwlSpace Cloud？",
        answer:
          "OwlSpace Cloud 即將開放，屆時會提供免費方案。現在就可以自行架設開源版。",
      },
    ],
  },
  footer: {
    privacy: "隱私權政策",
    terms: "服務條款",
    about: "關於",
    contact: "聯絡我們",
  },
  finale: { title: "讓團隊和 Agent 在同一個地方把工作做好。" },
};
