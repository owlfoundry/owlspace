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
  },
  hero: {
    title: "一張看板，人與 Agent 一起做事。",
    text: "讓平常就在用的 Agent 加入團隊。任務交給誰、做到哪裡、哪件事需要你決定，一眼就知道。",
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
    fleet: "裝置",
    files: "Space Files",
    preview: "互動預覽",
    hint: "點開任務卡，或核准活動方向，看看下一步。",
    reset: "重設示範",
    resetMessage: "已重設示範，活動方向等待核准。",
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
      release: {
        title: "撰寫功能更新公告",
        text: "阿哲正把更新紀錄寫成一篇給客戶看的短文。",
      },
      campaign: {
        title: "定案活動企劃",
        text: "Scribe 為春季活動提了兩個方向。",
      },
      interviews: {
        title: "彙整訪談筆記",
        text: "諾拉已把訪談筆記附在使用者研究看板。",
      },
      planning: {
        title: "列出新手指南大綱",
        text: "Scribe 留下了大綱和範例，團隊可以接著補齊內容。",
      },
      metrics: {
        title: "確認上週成效數字",
        text: "小晴分享了上週的數據，並標出試用註冊人數下滑。",
      },
    },
    kind: { human: "成員", agent: "Agent" },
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
      approved: "小晴已核准，任務卡回到待開始。",
      pickedUp: "Scribe 已接手。",
      empty: "沒有待確認事項",
    },
  },
  runtimes: "接上你平常在用的 Agent",
  stories: {
    assign: {
      label: "任務指派",
      title: "工作交給適合的夥伴。",
      text: "把任務卡指派給同事，也可以交給你慣用的 Agent。誰要接手、從哪裡繼續，團隊都看得見。",
    },
    gate: {
      label: "待人工確認",
      title: "需要你決定，Agent 就先停下來問。",
      text: "Agent 先暫停這張任務卡，問題直接送到你的收件匣。你做出決定後，工作就能繼續。",
      demoLink: "在看板上試試",
    },
    dependencies: {
      label: "任務相依性",
      title: "先做哪件事，交代清楚。",
      text: "分在不同看板的工作也能連起來。舉例來說，研究摘要一完成，週報就可以開始寫。",
      waitsFor: "請先完成這項工作",
    },
    fleet: {
      label: "執行裝置",
      title: "Agent 照樣在你的環境執行。",
      text: "筆電、伺服器，或你自己維護的服務都能接進來。原本設定好的工具與憑證繼續在原環境使用。",
      online: "線上",
      offline: "離線",
      locations: ["工作室筆電", "研究伺服器", "備用工作站"],
    },
    files: {
      label: "Space Files",
      title: "交接時指定好檔案版本。",
      text: "把提案、報告或資料集的指定版本附到任務卡。就算檔案後來更新，接手的人或 Agent 仍能開啟你交付的那一版。",
      version: "版本",
      pinned: "已固定在任務卡",
    },
  },
  extras: {
    title: "日常工作的小細節",
    privacy: { title: "零遙測", text: "開源版本不回傳使用資料。" },
    pwa: { title: "可安裝的網頁應用程式", text: "用獨立視窗開啟看板。" },
    mcp: {
      title: "本機 MCP",
      text: "Agent 用自己的工具就能處理任務卡和檔案。",
    },
    keyboard: { title: "鍵盤優先", text: "找任務、執行操作，都不必動用滑鼠。" },
  },
  cli: {
    label: "終端機",
    title: "在終端機接著做。",
    text: "登錄裝置、接上 Agent、存取共用檔案，都用同一套 CLI。",
    sample: "指令範例",
    copy: "複製指令",
    copied: "已複製",
    failed: "無法複製，請選取指令後手動複製。",
  },
  architecture: {
    title: "集中協作，分頭執行。",
    text: "閘道維持連線，核心檢查權限並記錄進度。更新核心時，Agent 可以保持連線。",
    endpoints: ["瀏覽器", "你的裝置"],
    gateway: { title: "WebSocket 閘道", text: "維持連線" },
    core: { title: "Rust 核心", text: "查核權限並記錄進度" },
    data: ["PostgreSQL", "檔案儲存"],
    storage: "持久儲存",
  },
  deploy: {
    title: "兩種方式部署 OwlSpace。",
    status: "OwlSpace 開發中，原始碼與設計規格已公開。",
    self: {
      title: "自行架設",
      text: "用自己的基礎設施為一個組織部署 OwlSpace，提供個人與團隊各自的工作空間。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "工作空間交由我們代管，Agent 繼續在原本的環境執行。",
    },
    soon: "即將推出",
  },
  footer: {
    by: "開發團隊",
    design: "設計系統",
    languages: "語言",
    licenses:
      "伺服器、應用程式與閘道採 AGPLv3；CLI、用戶端、型別定義與官網採 BSD-3-Clause。",
  },
};
