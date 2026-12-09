import type { SiteCopy } from "./schema";

export const ja: SiteCopy = {
  meta: {
    title: "OwlSpace — 人とエージェントが使う、ひとつのボード",
    description:
      "チームと使い慣れたAIエージェントで共有するオープンソースのボード。担当、進捗、判断待ちがひと目で分かります。",
    ogAlt: "OwlSpace — 人とエージェントが使う、ひとつのボード",
  },
  nav: {
    workflow: "使い方",
    architecture: "仕組み",
    deploy: "導入方法",
    language: "言語を切り替える",
    theme: "ダークテーマ",
    skip: "本文へ移動",
    cta: "はじめる",
  },
  hero: {
    title: "人とエージェントに、ひとつのボード。",
    text: "仕事を任せ、進捗を追い、必要なときに判断できます。",
    github: "GitHubで見る",
    spec: "仕様を読む",
    availability: "オープンソース · Cloud版は提供予定",
  },
  demo: {
    people: { maya: "真矢", nora: "ノラ", leo: "レオ" },
    name: "OwlSpaceの操作デモ",
    workspace: "Fieldwork Studio",
    boards: "ボード",
    board: "チームボード",
    otherBoard: "ユーザー調査",
    inbox: "受信箱",
    fleet: "端末とエージェント",
    files: "ファイル",
    channels: "チャンネル",
    dms: "Agent DM",
    automation: "自動化",
    reset: "リセット",
    resetMessage: "デモをリセットしました。",
    preview: {
      scenario: "デモのステップ",
      start: "真矢が企画案を着手待ちに。",
      playing: "自動再生",
      interactive: "手動操作",
      pause: "一時停止",
      resume: "再開",
      unlocked: "着手可能",
      pinned: "固定した版",
      finish: "調査を完了",
      assign: "引き継ぎ先：",
      assigned: "真矢が企画案を割り当てました。",
      outreachAssigned: "Scribeが打診を引き取りました。",
      resumed: "承認。Scribeが作業を再開。",
      researchHandoff: "調査の要点をノラに共有しました。",
      reportUnlocked: "ノラが週報に着手できます。",
      beats: [
        "Scribeが企画案を引き取る。",
        "Scribeが真矢の判断を待つ。",
        "承認。調査が終わり、週報に着手可能。",
      ],
    },
    inboxView: {
      categories: {
        action: "要対応",
        mention: "メンション",
        update: "更新",
        system: "システム",
      },
      markDone: "完了にする",
      restore: "戻す",
      empty: "新しい項目はありません",
      items: {
        actionReady: "判断待ち · #21 の決定が必要",
        updateWorking: "Agentの要約を #24 に更新",
        updateDone: "調査が完了し、#24 に着手できます",
        channelMention: "#product の @Space からメンション",
        dmReply: "@Space から #21 について返信がありました",
      },
    },
    channelView: {
      topic: "春のキャンペーン · 判断と引き継ぎ",
      composerHint: "返信を書く…",
      messages: [
        "お客様の事例を軸に進めます。",
        "#21 を修正して次の案を共有します。",
        "調査が完了、#24 を開始できます。",
      ],
    },
    dmView: {
      you: "あなた",
      newContext: "新しいコンテキスト",
      composerHint: "メッセージを書く…",
      messages: ["#21 は判断待ちです。", "お客様の事例案を承認します。"],
    },
    runtimeDock: {
      label: "エージェントの稼働状況",
      logs: {
        ready: ["実行環境に接続済み", "割り当て待ち"],
        drafting: ["{campaign}を引き受け", "春のキャンペーン案を作成中"],
        waiting: ["{campaign}は判断待ち", "真矢の判断を待機中"],
        revising: ["真矢が方針を承認", "{campaign}の下書きを修正中"],
        outreach: ["{outreach}を引き受け", "協業の打診文を作成中"],
        reviewing: ["{research}を進行中", "6件の聞き取りメモを確認中"],
        writing: ["{research}は引き続き進行中", "{notes}を作成中"],
        handoff: [
          "{notes}を固定、{research}を完了",
          "ノラが{report}に着手できます",
        ],
      },
    },
    columns: {
      ready: "着手待ち",
      active: "進行中",
      blocked: "保留中",
      done: "完了",
    },
    cards: {
      report: {
        title: "週次レポートをまとめる",
        text: "調査の要点がまとまったら、ノラが週次レポートを書きます。",
      },
      outreach: {
        title: "協業の打診文をつくる",
        text: "候補を5社挙げて、短い打診メールを用意します。",
      },
      research: {
        title: "ヒアリング結果をまとめる",
        text: "Scoutが今週のヒアリングから、次の施策に生かせる発見を3つに絞っています。",
      },
      campaign: {
        title: "キャンペーン案を固める",
        text: "Scribeが春のキャンペーンに向けて、2つの案を用意しました。",
      },
      interviews: {
        title: "聞き取りメモを集める",
        text: "ノラがメモを集め、ユーザー調査ボードに添付しました。",
      },
    },
    agent: { ready: "待機中", running: "実行中", offline: "オフライン" },
    details: "カードの詳細",
    owner: "担当",
    dependency: "先行タスク",
    machine: "実行端末",
    file: "添付ファイル",
    gate: {
      label: "判断待ち",
      cue: "判断が必要",
      question: "春のキャンペーンはお客様の事例を軸に進めますか？",
      approve: "この方針を承認",
      approved: "真矢が方針を承認しました。",
      pickedUp: "Scribeが作業を引き取りました。",
      empty: "判断待ちのカードはありません",
    },
  },
  runtimes: "使い慣れたエージェントをつなぐ",
  runtimePause: "ランタイムロゴのスクロールを停止",
  story: {
    lifecycle: {
      title: "やり取りはカードの中で",
      text: "カードを共同で担当し、コメントからフローを起動して、引き継ぐ版を固定。",
    },
    feedback: "冒頭にお客様の声を入れてください。",
    assigned: "ノラとScribeが共同で担当",
    flowTriggered: "コメントからフローを起動",
    versionPinned: "版をカードに固定",
    channels: {
      label: "チャンネルと Agent DM",
      title: "仕事の隣に会話を置く",
      text: "チャンネルのメンションで担当を変えずに正しい Agent を起こせます。",
      messages: ["#product でメンション", "@Space が #21 にリンク"],
    },
    inbox: {
      label: "見通しのよい受信箱",
      title: "アンカーで整理",
      text: "要対応、メンション、Agent の更新からカードやスレッドへ直接移動できます。",
      items: [
        "#21 の判断待ち",
        "#product からのメンション",
        "#24 の Agent 更新",
      ],
    },
    schedule: "毎週金曜",
    automation: {
      label: "自動化",
      title: "次の仕事が自動で始まる",
      text: "前の仕事が終わるか予定時刻になると、次の仕事が始まります。",
    },
    fleet: {
      label: "使い慣れたエージェント",
      title: "エージェントは手元の環境で",
      text: "実行環境もツールも認証情報も、今ある場所に。",
    },
    machines: ["スタジオのノートPC", "調査用サーバー", "マネージドサービス"],
  },
  extras: {
    privacy: {
      title: "利用データは送信しない",
      text: "オープンソース版は利用状況を収集・送信しません。",
    },
    pwa: {
      title: "インストールできるWebアプリ",
      text: "ボードを専用のウィンドウで開けます。",
    },
    mcp: {
      title: "リモート・ローカルMCP",
      text: "サーバー経由でも手元からでも接続。",
    },
    keyboard: {
      title: "キーボード操作",
      text: "検索も作業も、キー操作で進められます。",
    },
  },
  cli: {
    title: "ターミナルから操作",
    text: "マシンの登録、接続、ファイル操作をひとつのCLIで。",
    sample: "コマンド例",
    copy: "コマンドをコピー",
    copied: "コピーしました",
    failed:
      "コピーできませんでした。コマンドを選択して手動でコピーしてください。",
  },
  architecture: {
    title: "ボードを支える仕組み",
    text: "ゲートウェイが接続を維持し、コアが権限を確認して変更を記録します。",
    endpoints: ["ブラウザー", "あなたの端末"],
    gateway: { title: "WebSocketゲートウェイ", text: "接続を維持" },
    core: { title: "Rustコア", text: "権限と作業を管理" },
    data: ["PostgreSQL", "ファイルストレージ"],
  },
  deploy: {
    title: "選べる運用方法",
    self: {
      title: "セルフホスト",
      text: "自分のインフラでOwlSpaceを運用。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "ワークスペースはお任せ、エージェントはそのまま。",
    },
    soon: "提供予定",
  },
  faq: {
    eyebrow: "FAQ",
    title: "よくある質問",
    text: "自分の端末や認証情報を手放さずに、人と外部エージェントを一つのボードで連携させる仕組みです。",
    items: [
      {
        question:
          "OwlSpace はエージェントフレームワークやチャットUIとどう違いますか？",
        answer:
          "OwlSpace は新しい実行フレームワークではなく、チーム向けの調整ボードです。Claude Code、Codex、OpenCode、Cursor、Gemini CLI など 13 以上の既存ランタイムをそのまま接続し、割り当て・依存関係・引き継ぎを一つの画面で共有できます。",
      },
      {
        question: "AI エージェント、ツール、認証情報はどこで動作しますか？",
        answer:
          "エージェントはすべて手元の PC、サーバー、またはコンテナ上で動作します。単一の owlspace CLI バイナリがアウトバウンド WebSocket で端末を登録し、サーバー側 Remote MCP を通じて権限付きツールを提供します。OwlSpace が API キーを預かることはありません。",
      },
      {
        question: "Blocking Gate と人の承認はどのように機能しますか？",
        answer:
          "判断や確認が必要な場面でエージェントはカードを停止中へ移し、担当メンバー宛ての Blocking Gate を開きます。承認または @Space での指示が入ると即座に作業を再開し、その間も他のエージェントは独立したカードを並行処理します。",
      },
      {
        question: "Space Files と依存関係はどう引き継ぎを支えますか？",
        answer:
          "ボードはカード間の前提条件を有向非巡回グラフ（DAG）として管理し、上流タスクの完了で下流タスクを自動解放します。成果物は Space Files に不変バージョン（例：interview-notes.md v2）として固定でき、引き継ぎ履歴が明確に残ります。",
      },
      {
        question:
          "オープンソース版にテレメトリは含まれますか？Cloud は必須ですか？",
        answer:
          "いいえ。オープンソース版のサーバー、CLI、埋め込み PWA はテレメトリゼロでビルドされます。単一の Rust バイナリ、PostgreSQL 17、S3 互換ストレージで完全セルフホストでき、OwlSpace Cloud の利用は任意です。",
      },
      {
        question: "Gateway と Core のアーキテクチャはどのような構成ですか？",
        answer:
          "軽量な WebSocket ゲートウェイがブラウザと端末の接続を維持し、データベース接続や業務ロジックを持ちません。背後のステートレスな Rust コアが PostgreSQL を唯一の権威ストアとして認可、カンバン状態、Space Files、Remote MCP を担います。",
      },
    ],
  },
  footer: {
    about: "運営",
    contact: "お問い合わせ",
  },
  finale: { title: "エージェントを、チームに迎えよう。" },
};
