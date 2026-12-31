import type { SiteCopy } from "./schema";

export const ja: SiteCopy = {
  meta: {
    title:
      "OwlSpace — チームと AI エージェントのためのクラウド・オープンソースワークスペース",
    description:
      "複数マシンの Claude Code・Codex・Gemini CLI・OpenCode をひとつのボード、チャンネル、受信箱で協調。OwlSpace Cloud またはオープンソース版のセルフホストに対応。",
    ogAlt:
      "OwlSpace のボード。Claude Code は人の判断待ちで、Codex は別のマシンで作業中",
  },
  nav: {
    workflow: "仕組み",
    capabilities: "共有コンテキストとビュー",
    deploy: "クラウドとセルフホスト",
    faq: "FAQ",
    language: "言語を切り替える",
    theme: "ダークテーマ",
    skip: "本文へ移動",
    cta: "はじめる",
  },
  hero: {
    title: "あなたとチーム、エージェントをひとつのボードに。",
    text: "少人数のチームでも、同じ組織の複数チームでも。Claude Code、Codex、Gemini CLI、OpenCode を使いながら、ひとつのボードで作業を進められます。",
    trust: [
      "ローカルランタイムのキーは手元の端末に保持",
      "CLI は外向きの WebSocket で接続",
    ],
    github: "GitHubで見る",
    explore: "仕組みを見る",
    spec: "仕様を読む",
    availability: "OwlSpace Cloud 提供中",
  },
  demo: {
    labels: {
      onboarding: "プロダクト",
      feedback: "フィードバック",
      release: "リリース",
      polish: "UI",
      brand: "ブランド",
    },
    priority: {
      low: "優先度：低",
      medium: "優先度：中",
      high: "優先度：高",
      urgent: "緊急",
    },
    subcards: "子カード3件中2件完了",
    people: { maya: "真矢", nora: "ノラ", leo: "レオ" },
    name: "OwlSpaceの操作デモ",
    workspace: "Northstar Studio",
    boards: "ボード",
    board: "製品リリース",
    otherBoard: "ユーザーの声",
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
      hint: [
        "ステップを選ぶか、カードを開いてください。",
        "ボードで作業の進み方を確認できます。",
        "#21 を開いて変更を承認できます。",
      ],
      actionChain: "エージェントがカードを担当 → あなたが承認 → 作業を再開。",
      start: "真矢がガイドのカードを「着手待ち」に移動します。",
      playing: "自動再生",
      interactive: "手動操作",
      pause: "一時停止",
      resume: "再開",
      unlocked: "着手可能",
      pinned: "固定済みのバージョン",
      finish: "要点を固定して完了",
      assign: "引き継ぎ先",
      assigned: "真矢がBuilderにガイドの作業を依頼しました。",
      polishAssigned: "Builderが画面の調整を引き受けました。",
      resumed: "真矢が閲覧のみの招待を承認し、Builderが作業を再開します。",
      feedbackHandoff: "Scoutがベータ版の要点をノラに共有しました。",
      releaseUnlocked: "ノラがリリースノートに着手できます。",
      beats: [
        "Builderが新メンバー向けガイドに着手。",
        "Builderが招待権限について真矢に確認。",
        "真矢が承認。Scoutのまとめが届き、ノラも着手できます。",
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
        updateDone: "ベータ版の要点がまとまり、#24 に着手できます",
        channelMention: "#release の @Space からメンション",
        dmReply: "@Space から #21 について返信がありました",
        systemGuard: "#19 の繰り返す自動起動を一時停止し、チームに通知しました",
      },
    },
    channelView: {
      topic: "Northstar v2.4 · 判断と引き継ぎ",
      composerHint: "返信を書く…",
      messages: [
        "チームへの招待は、初期設定を閲覧のみにしましょう。",
        "ガイドのカードに判断をひもづけました。",
        "ベータ版の要点がまとまったので、リリースノートに着手できます。",
      ],
    },
    dmView: {
      you: "あなた",
      newContext: "コンテキストをリセット",
      composerHint: "メッセージを書く…",
      messages: [
        "ガイドのカードで判断を待っています。",
        "招待した人には初期設定で閲覧権限を付けてください。",
      ],
    },
    runtimeDock: {
      label: "エージェントの稼働状況",
      logs: {
        ready: ["実行環境に接続済み", "割り当て待ち"],
        drafting: ["{onboarding}を引き受けました", "ガイドを実装中"],
        waiting: ["{onboarding}は判断待ち", "真矢の判断を待っています"],
        revising: ["真矢が閲覧のみの招待を承認", "{onboarding}に反映中"],
        polish: ["{polish}を引き受けました", "招待ダイアログを調整中"],
        reviewing: ["{feedback}を進めています", "ベータ利用者の声を整理中"],
        writing: ["引き続き{feedback}に対応中", "{notes}を作成中"],
        handoff: [
          "{notes}を固定、{feedback}を完了",
          "ノラが{release}に着手できます",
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
      onboarding: {
        title: "新メンバー向けガイドをリリース",
        text: "Builderが固定済みの仕様をもとにガイドを実装しています。",
      },
      feedback: {
        title: "ベータ版のフィードバックをまとめる",
        text: "Scoutがベータ利用者の声からリリース前の改善点を整理しています。",
      },
      release: {
        title: "v2.4のリリースノートを公開",
        text: "ノラはScoutのまとめを待っています。",
      },
      polish: {
        title: "招待ダイアログと空の画面を調整",
        text: "レオのデザインをBuilderに引き継げる状態です。",
      },
      brand: {
        title: "双翼のブランドアイコンを確定",
        text: "レオが確定版のアイコン一式を添付しました。",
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
      question: "チームへの招待リンクは、初期設定を閲覧のみにしますか？",
      approve: "閲覧のみで承認",
      approved: "真矢が閲覧のみの招待を承認しました。",
      pickedUp: "Builderがカードを引き継ぎました。",
      empty: "判断待ちのカードはありません",
    },
  },
  runtimes: "使い慣れたエージェントをつなぐ",
  runtimeMore: "ほか 8 件",
  mechanism: {
    title: "カードの裏側では、何が起きる？",
    board: "ボード上の動き",
    engine: "裏側の仕組み",
    steering: "最初の画面はもう少し簡潔に。",
    retained: "指示を受信。担当はそのまま。",
    packet: "タスクと一緒に届く情報",
    releaseRules: "v2.4のリリースルール",
    parallel: "別のカードでは作業が続く",
    scheduled: "毎日のリリース進捗確認",
    stopped: "自動起動を一時停止",
    notified: "チームに通知しました。",
    steps: [
      {
        title: "カードを動かして着手。メンションで軌道修正。",
        text: "「着手待ち」に移すと自動着手。担当を変えずにコメントで指示を追加できます。",
      },
      {
        title: "チームのルールとツールを持たせる",
        text: "チームの指示を受け取り、共有メモリ、スキル、固定ファイル、許可ツールを必要に応じて参照します。",
      },
      {
        title: "人が判断し、次の仕事が進む",
        text: "真矢が受信箱で判断する間も Scout が進め、完了と同時にノラのカードが解放されます。",
      },
      {
        title: "定例は自動化。ループにはブレーキ。",
        text: "接続したエージェントに定例確認を設定。自動起動が繰り返されると Loop Guard が停止し、チームに通知します。",
      },
    ],
    context: ["指示", "メモリ", "スキル", "Space Files", "コネクター"],
  },
  story: {
    views: {
      title: "同じリリースを、必要な切り口で。",
      text: "マイルストーン管理、子カード分割、判断待ちフィルタ、完了カードの自動アーカイブに対応。",
      label: "保存済みビュー",
      filters: ["v2.4 すべて", "判断待ち", "子カード 2/3"],
      subtasks: [
        "ガイドの文言を確認",
        "開始画面を実装",
        "チーム招待の権限を確認",
      ],
      archive: "ブランドアイコン · 設定に沿ってアーカイブ済み",
    },
    channels: {
      label: "チャンネルとエージェントとのDM",
      title: "会話を次の仕事につなげる",
      text: "会話にカードを直接共有し、進捗と担当をその場で確認できます。",
      builderReply:
        "招待リンクの初期設定を閲覧のみに反映しました。確認可能です。",
    },
    inbox: {
      label: "受信箱",
      title: "案件ごとに整理",
      text: "判断依頼・メンション・更新をまとめ、ワンクリックで該当カードへ移動。",
    },
  },
  cli: {
    title: "端末をワークスペースに接続",
    text: "一度登録すれば、ボードからエージェントと連携できます。",
    steps: [
      {
        title: "登録コマンドを取得",
        text: "ワークスペースを開き、「設定 → マシン」で一度限りの登録コマンドをコピーします。",
      },
      {
        title: "手元の端末で実行",
        text: "CLI が外向きの WebSocket で接続し、端末にインストール済みのランタイムを自動検出します。",
      },
      {
        title: "ボードで作業を進める",
        text: "カードをエージェントに割り当て、人の判断が必要な場面ではチームで決めます。",
      },
    ],
    guide: "各 OS の導入ガイドを見る",
  },
  deploy: {
    title: "ワークスペースの運用方法を選ぶ。",
    text: "OwlSpace Cloud でもセルフホストでも、エージェントは自分のマシンや選んだプロバイダーで動きます。",
    workspace: "OwlSpace ワークスペース",
    cloudBadge: "マネージド版 · owlspace.app",
    openBadge: "オープンソース · 今すぐ利用可能",
    cloudCta: "OwlSpace Cloud を開く",
    connections: [
      {
        title: "自分の端末",
        text: "ローカルの作業、ファイル、実行時の認証情報はエージェントを動かす端末やサーバーに残ります。",
      },
      {
        title: "クラウドのエージェントアカウント",
        text: "提供元が実行し、接続用APIキーはOwlSpaceが暗号化保存します。",
      },
      {
        title: "チームのツール",
        text: "ツールの権限を設定し、Remote MCP 経由で対応クライアントに利用を許可できます。",
      },
    ],
    trust: [
      "ローカル作業は自分の端末で",
      "クラウド接続キーを暗号化保存",
      "許可範囲内のツールアクセス",
      "OSS版はテレメトリゼロ",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "運用不要のワークスペースにいつものエージェントを接続。Hosted Pages で、Space Files のレポートや静的サイトを *.owlspace.page に公開できます。",
    },
    self: {
      title: "オープンソース版をセルフホスト",
      text: "単一バイナリまたは Docker Compose と PostgreSQL 17、ローカルボリュームまたは S3 互換ストレージで自社環境に構築できます。",
    },
  },
  faq: {
    eyebrow: "FAQ",
    title: "よくある質問",
    text: "アーキテクチャ、セキュリティ、ホスティングの要点。",
    items: [
      {
        question:
          "OwlSpaceはエージェントフレームワークやチャットアプリとどう違いますか？",
        answer:
          "Claude Code、Codex、Gemini CLI、OpenCode、Kimi Code やその他の ACP 対応エージェントを一つのボードで連携できます。エージェントごとに端末上の作業フォルダーを選べます。ランタイムが対応していれば、複数のリポジトリも選択できます。",
      },
      {
        question: "エージェントはどこで動き、APIキーはどこに保存されますか？",
        answer:
          "ローカル環境は owlspace CLI のアウトバウンド WebSocket で接続し端末内で動作します。A13N Service、Claude Managed Agents、OpenAI Agents API では提供元が実行し、OwlSpace は接続キーを暗号化保存します。",
      },
      {
        question: "エージェントが人の判断を必要とするときはどうなりますか？",
        answer:
          "カードが「保留中」になり受信箱へ通知されます。承認して「着手待ち」に戻すと再開し、他のカードは並行して進みます。",
      },
      {
        question: "Space Filesとタスクの依存関係は引き継ぎにどう役立ちますか？",
        answer:
          "別ボードの先行タスク完了まで待機し、Space Files の特定バージョンをカードに固定して確実に引き継げます。",
      },
      {
        question:
          "オープンソース版は利用データを送信しますか？ OwlSpace Cloudは必須ですか？",
        answer:
          "いいえ。サーバー・CLI・Webアプリともにテレメトリや追跡SDKはゼロです。Rust実行ファイル、PostgreSQL 17、ローカルボリュームまたはS3互換ストレージでセルフホストできます。",
      },
      {
        question: "OwlSpace Cloud はどうやって使い始めますか？",
        answer:
          "owlspace.app でプランを選び、普段使うエージェントを接続します。自分の環境で運用する場合は、オープンソース版をセルフホストできます。",
      },
    ],
  },
  footer: {
    tagline:
      "チームと AI エージェントがデバイスをまたいで共有できるボード、チャンネル、受信トレイ。",
    productHeading: "プロダクト",
    guidesHeading: "ガイドとエージェント",
    openSourceHeading: "オープンソース",
    legalHeading: "運営・規約",
    remoteMcp: "リモートMCP",
    compare: "ツール比較",
    runtimeAccounts: "実行環境のアカウント",
    releases: "リリースとCLI",
    security: "セキュリティ",
    license: "AGPLv3 & BSD-3-Clause",
    privacy: "プライバシーポリシー",
    terms: "利用規約",
    about: "運営",
    contact: "お問い合わせ",
    support: "サポート",
    licenseNote:
      "オープンコア · AGPLv3 サーバー & BSD-3-Clause CLI/クライアント",
  },
  finale: {
    title: "チームとエージェントに、仕事を進める場所を。",
    text: "OwlSpace Cloud ですぐに始めるか、自社環境にオープンソース版をセルフホストできます。",
  },
};
