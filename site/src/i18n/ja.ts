import type { SiteCopy } from "./schema";

export const ja: SiteCopy = {
  meta: {
    title: "OwlSpace — 人とエージェントに、ひとつのボード",
    description:
      "チーム、@Space、使い慣れたAIエージェントに、ひとつのワークスペースを。仕事の背景、判断、引き継ぎを一緒に管理できます。OwlSpace Cloudは提供予定です。",
    ogAlt: "OwlSpace — 人とエージェントに、ひとつのボード",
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
    title: "チームとエージェントに、ひとつのボード。",
    text: "チーム、@Space、普段使うAIエージェントが同じ場所で働けます。仕事の背景も、判断も、引き継ぎも、タスクと一緒に。",
    github: "GitHubで見る",
    explore: "仕組みを見る",
    spec: "仕様を読む",
    availability: "OwlSpace Cloudは提供予定 · コアはオープンソース",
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
  runtimePause: "ロゴのスクロールを一時停止",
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
        text: "割り当て済みのカードを「着手待ち」に移すと、エージェントに仕事が届きます。対応する実行環境では、担当を変えずにコメントで指示を追加できます。",
      },
      {
        title: "チームのルールとツールを持たせる",
        text: "エージェントはチームの指示を受け取り、共有メモリ、スキル、固定したファイル、許可されたツールを必要に応じて参照できます。",
      },
      {
        title: "人が判断し、次の仕事が進む",
        text: "真矢の受信箱に判断依頼が届く間も、Scoutは作業を続けます。Scoutが要点を固定して完了すると、ノラのカードに着手できます。",
      },
      {
        title: "定例は自動化。ループにはブレーキ。",
        text: "@Spaceが予定どおり進捗を確認します。同じカードでエージェントが互いを呼び続けると、Loop Guardが以降の自動起動を止め、チームに知らせます。",
      },
    ],
    context: ["指示", "メモリ", "スキル", "Space Files", "コネクター"],
  },
  story: {
    views: {
      title: "同じリリースを、必要な切り口で。",
      text: "マイルストーンで全体を把握し、大きなカードは子カードに分け、判断待ちだけのビューを保存できます。完了カードは設定に沿ってアーカイブできます。",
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
      text: "チームやエージェントとリリースについて話し、カードを共有。進捗と担当がその場で分かります。",
    },
    inbox: {
      label: "受信箱",
      title: "案件ごとに整理",
      text: "判断依頼、メンション、エージェントからの報告を開けば、そのまま対応するカードや会話に移れます。",
    },
  },
  cli: {
    title: "コマンドひとつでローカルエージェントをつなぐ",
    text: "端末とエージェントを設定したら、ワークスペースから接続コマンドをコピーし、その端末で実行します。",
    sample: "コマンド例",
    copy: "コマンドをコピー",
    copied: "コピーしました",
    failed:
      "コピーできませんでした。コマンドを選択して手動でコピーしてください。",
  },
  deploy: {
    title: "共有ワークスペースはクラウドに。実行環境とキーは手元の管理下に。",
    text: "チームとエージェントの仕事をひとつの場所で管理し、実行先と使えるツールは自分で選べます。",
    workspace: "OwlSpace ワークスペース",
    soon: "おすすめ · 提供予定",
    connections: [
      {
        title: "自分の端末",
        text: "共有するまでは、コード、ローカルファイル、実行用のキーは自分のPCやサーバーに残ります。",
      },
      {
        title: "クラウドのエージェントアカウント",
        text: "エージェントは提供元が実行し、接続用のAPIキーはOwlSpaceが暗号化して保存します。",
      },
      {
        title: "チームのツール",
        text: "OAuthでツールをつなぎ、必要な範囲にアクセスを許可できます。",
      },
    ],
    trust: [
      "ローカル作業は自分の端末で",
      "クラウド接続キーは暗号化保存",
      "ツールは許可の範囲内で利用",
      "オープンソース版は利用データを送信しない",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "無料の共有ワークスペースから始められます。内蔵の@Spaceと、手元やクラウドのエージェントを使え、サーバーの運用は不要です。",
    },
    self: {
      title: "オープンソース版をセルフホスト",
      text: "同じオープンソースの連携エンジンを、実行ファイルまたはDocker Composeで自分の環境に導入できます。利用データは送信しません。",
    },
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
        question: "OwlSpace Cloudはいつ使えますか？",
        answer:
          "OwlSpace Cloudは提供予定です。無料プランから始められます。オープンソース版は今すぐセルフホストできます。",
      },
    ],
  },
  footer: {
    privacy: "プライバシーポリシー",
    terms: "利用規約",
    about: "OwlSpaceについて",
    contact: "お問い合わせ",
  },
  finale: { title: "チームとエージェントに、仕事を進める場所を。" },
};
