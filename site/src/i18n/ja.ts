import type { SiteCopy } from "./schema";

export const ja: SiteCopy = {
  meta: {
    title: "OwlSpace — 人とエージェントに、ひとつのボード",
    description:
      "チームと普段使っているAIエージェントで共有できる、オープンソースのボード。担当者や進捗、判断待ちの仕事がひと目で分かります。",
    ogAlt: "OwlSpace — 人とエージェントに、ひとつのボード",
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
    text: "仕事を割り振り、進み具合を確認。判断が必要なときは、自分で決められます。",
    github: "GitHubで見る",
    spec: "仕様を読む",
    availability: "オープンソース · クラウド版は提供予定",
  },
  demo: {
    people: { maya: "真矢", nora: "ノラ", leo: "レオ" },
    name: "OwlSpaceの操作デモ",
    workspace: "Fieldwork Studio",
    boards: "ボード",
    board: "チームボード",
    otherBoard: "ユーザー調査",
    inbox: "受信箱",
    fleet: "エージェントと実行環境",
    files: "ファイル",
    channels: "チャンネル",
    dms: "エージェントとのDM",
    automation: "自動化",
    reset: "リセット",
    resetMessage: "デモをリセットしました。",
    preview: {
      scenario: "デモのステップ",
      start: "真矢が企画案を割り当てる準備をします。",
      playing: "自動再生",
      interactive: "手動操作",
      pause: "一時停止",
      resume: "再開",
      unlocked: "着手可能",
      pinned: "固定済みのバージョン",
      finish: "調査を完了",
      assign: "引き継ぎ先",
      assigned: "真矢が企画案を割り当てました。",
      outreachAssigned: "Scribeが協業の打診を担当します。",
      resumed: "方針が承認され、Scribeが作業を再開します。",
      researchHandoff: "調査の要点をノラに共有しました。",
      reportUnlocked: "ノラが週報に着手できます。",
      beats: [
        "Scribeが企画案を引き継ぎます。",
        "Scribeが真矢の判断を待ちます。",
        "企画案が承認されます。調査も完了し、週報に着手できます。",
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
        actionReady: "#21 は判断待ち",
        updateWorking: "#24 の要約ができました",
        updateDone: "調査が完了し、#24 に着手できます",
        channelMention: "#product の @Space からメンション",
        dmReply: "@Space から #21 について返信がありました",
      },
    },
    channelView: {
      topic: "春のキャンペーン：判断と引き継ぎ",
      composerHint: "返信を書く…",
      messages: [
        "お客様の事例を軸に進めます。",
        "#21 を修正して次の案を共有します。",
        "調査が終わったので、#24 に着手できます。",
      ],
    },
    dmView: {
      you: "あなた",
      newContext: "コンテキストをリセット",
      composerHint: "メッセージを書く…",
      messages: ["#21 は判断待ちです。", "お客様の事例を軸に進めましょう。"],
    },
    runtimeDock: {
      label: "エージェントの稼働状況",
      logs: {
        ready: ["実行環境に接続済み", "割り当て待ち"],
        drafting: ["{campaign}を引き受けました", "春のキャンペーン案を作成中"],
        waiting: ["{campaign}は判断待ち", "真矢の判断を待っています"],
        revising: ["真矢が方針を承認", "{campaign}の下書きを修正中"],
        outreach: ["{outreach}を引き受けました", "協業の打診文を作成中"],
        reviewing: ["{research}を進めています", "6件の聞き取りメモを確認中"],
        writing: ["引き続き{research}に対応中", "{notes}を作成中"],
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
    machine: "実行先",
    file: "添付ファイル",
    gate: {
      label: "判断待ち",
      cue: "判断が必要",
      question: "春のキャンペーンはお客様の事例を軸に進めますか？",
      approve: "この方針を承認",
      approved: "真矢が方針を承認しました。",
      pickedUp: "Scribeが作業を引き継ぎました。",
      empty: "判断待ちのカードはありません",
    },
  },
  runtimes: "使い慣れたエージェントをつなぐ",
  runtimePause: "ロゴのスクロールを一時停止",
  story: {
    lifecycle: {
      title: "やり取りはカードの中で",
      text: "カードを一緒に担当し、コメントからエージェントに作業を頼めます。引き継ぐ資料はバージョンを指定して固定できます。",
    },
    feedback: "冒頭にお客様の声を入れてください。",
    assigned: "ノラとScribeが共同で担当",
    flowTriggered: "コメントからエージェントに依頼",
    versionPinned: "バージョンをカードに固定",
    channels: {
      label: "チャンネルとエージェントとのDM",
      title: "仕事と会話をひとつの場所に",
      text: "チャンネルでエージェントにメンションすれば、タスクの担当を変えずに会話に呼び込めます。",
      messages: [
        "#product でメンション",
        "@Space が #21 を会話に関連付けました",
      ],
    },
    inbox: {
      label: "ひと目で確認できる受信箱",
      title: "案件ごとに整理",
      text: "要対応の通知、メンション、エージェントからの報告を開くと、該当するカードやスレッドに移動できます。",
      items: [
        "#21 の判断待ち",
        "#product からのメンション",
        "エージェントから #24 の進捗報告",
      ],
    },
    schedule: "毎週金曜",
    automation: {
      label: "自動化",
      title: "次の仕事が自動で始まる",
      text: "先行タスクが完了したときや、設定した時刻に次のタスクを開始できます。",
    },
    fleet: {
      label: "使い慣れたエージェントを接続",
      title: "手元でも、クラウドでも",
      text: "手元の端末で動くエージェントは、CLIで端末からWebSocket接続を開始してつなぎます。A13N Service、Claude Managed Agents、OpenAI Agents APIにも接続できます。クラウドではサービス提供元がエージェントを実行し、OwlSpaceは接続用のAPIキーを暗号化して保存します。",
    },
    machines: [
      "スタジオのノートPC",
      "調査用サーバー",
      "クラウドのエージェントサービス",
    ],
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
      text: "サーバー経由でも、手元の端末からでも接続できます。",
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
    core: { title: "Rustコア", text: "権限を確認し、作業を記録" },
    data: ["PostgreSQL", "ファイルストレージ"],
  },
  deploy: {
    title: "選べる運用方法",
    self: {
      title: "セルフホスト",
      text: "自分のインフラでOwlSpaceを運用できます。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "ワークスペースの運用はお任せください。エージェントの実行先は選べます。",
    },
    soon: "提供予定",
  },
  faq: {
    eyebrow: "FAQ",
    title: "よくある質問",
    text: "手元やクラウドのエージェントと、チームで仕事を進める仕組みです。",
    items: [
      {
        question:
          "OwlSpaceは、エージェントのフレームワークやチャットアプリとどう違いますか？",
        answer:
          "OwlSpaceは、タスクの割り当てや依存関係の確認、成果物の引き継ぎができる共有ボードです。Claude Code、Codex、OpenCodeなど20種類を超えるローカル実行環境に加え、クラウドのエージェントサービスも接続できます。",
      },
      {
        question: "エージェントはどこで動き、APIキーはどこに保存されますか？",
        answer:
          "ローカルのエージェントは、ご自身のPC、サーバー、コンテナで動き、そこで設定したツールや認証情報を使います。owlspace CLIは端末側からWebSocket接続を開始します。A13N Service、Claude Managed Agents、OpenAI Agents APIのアカウントにも接続できます。その場合、サービス提供元がエージェントを実行し、OwlSpaceは接続用のAPIキーを暗号化して保存します。",
      },
      {
        question: "エージェントが人の判断を必要とするときはどうなりますか？",
        answer:
          "カードが「保留中」になり、関係するメンバーの受信箱に通知が届きます。メンバーが対応してカードを「着手待ち」に戻すと、実行環境の準備ができ次第、エージェントは作業を再開できます。コメントで @Space にメンションして指示を補足することもできます。他のエージェントは別のカードの作業を続けられます。",
      },
      {
        question:
          "Space Filesとタスクの依存関係は、引き継ぎにどう役立ちますか？",
        answer:
          "先行タスクが別のボードにあっても、対応が完了するまで後続のタスクは待機します。下書きや調査メモをSpace Filesに登録し、使ってほしいバージョンをカードに固定すれば、引き継いだ人やエージェントが迷わず作業できます。",
      },
      {
        question:
          "オープンソース版は利用データを送信しますか？ OwlSpace Cloudは必須ですか？",
        answer:
          "いいえ。オープンソース版のサーバー、CLI、内蔵Webアプリは利用データを送信せず、外部の追跡用SDKも含みません。Rustの実行ファイル、PostgreSQL 17、S3互換ストレージでセルフホストできます。OwlSpace Cloudの利用は任意です。",
      },
      {
        question:
          "複数の端末から作業するとき、OwlSpaceはどのように連携しますか？",
        answer:
          "軽量なWebSocketゲートウェイが、ブラウザーやローカル端末との接続を維持します。状態を持たないRustコアが権限の確認、ボードの更新、Remote MCPの提供を担い、作業の進捗やSpace FilesのメタデータをPostgreSQLに記録します。",
      },
    ],
  },
  footer: {
    privacy: "プライバシーポリシー",
    terms: "利用規約",
    about: "OwlSpaceについて",
    contact: "お問い合わせ",
  },
  finale: { title: "エージェントを、チームに迎えよう。" },
};
