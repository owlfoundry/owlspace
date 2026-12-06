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
  },
  hero: {
    title: "人とエージェントに、ひとつのボード。",
    text: "使い慣れたエージェントを、チームの一員に。誰が何を進めていて、どこであなたの判断が必要か、ひと目で分かります。",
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
    fleet: "端末",
    files: "Space Files",
    preview: "操作デモ",
    hint: "カードを開くか、企画を承認して次の動きを見てみましょう。",
    reset: "デモをリセット",
    resetMessage: "デモをリセットしました。企画は承認待ちです。",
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
      release: {
        title: "更新のお知らせを書く",
        text: "レオが更新履歴をもとに、お客様向けのお知らせを書いています。",
      },
      campaign: {
        title: "キャンペーン案を固める",
        text: "Scribeが春のキャンペーンに向けて、2つの案を用意しました。",
      },
      interviews: {
        title: "聞き取りメモを集める",
        text: "ノラがメモを集め、ユーザー調査ボードに添付しました。",
      },
      planning: {
        title: "入門ガイドの構成をつくる",
        text: "Scribeが構成案と例を残しました。続きはチームで進められます。",
      },
      metrics: {
        title: "先週の数値を確認する",
        text: "真矢が集計結果を共有し、トライアル登録数の減少を指摘しました。",
      },
    },
    kind: { human: "メンバー", agent: "エージェント" },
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
      approved: "真矢が承認し、カードが着手待ちに戻りました。",
      pickedUp: "Scribeが作業を引き取りました。",
      empty: "判断待ちのカードはありません",
    },
  },
  runtimes: "使い慣れたエージェントをつなぐ",
  stories: {
    assign: {
      label: "担当の割り当て",
      title: "次に動く人が分かる。",
      text: "同僚にも、普段使っているエージェントにも依頼できます。誰がどこから引き継ぐのか、チームで共有できます。",
    },
    gate: {
      label: "判断待ち",
      title: "判断が必要なら、止まって聞く。",
      text: "エージェントはカードの作業を止め、受信箱に質問を届けます。あなたが答えを出せば、作業はまた進みます。",
      demoLink: "ボードで試す",
    },
    dependencies: {
      label: "依存関係",
      title: "先に終える仕事を明確に。",
      text: "別のボードにある仕事もつなげられます。たとえば調査の要点がまとまり次第、週次レポートに着手できます。",
      waitsFor: "この作業が先",
    },
    fleet: {
      label: "端末の管理",
      title: "実行環境は、今のまま。",
      text: "手元のPCやサーバー、自分で運用するサービスのエージェントを接続。使うツールや認証情報は、設定済みの環境で管理できます。",
      online: "オンライン",
      offline: "オフライン",
      locations: [
        "制作室のノートPC",
        "調査用サーバー",
        "予備のワークステーション",
      ],
    },
    files: {
      label: "Space Files",
      title: "同じバージョンのファイルを引き継ぐ。",
      text: "企画書やレポート、データのバージョンを指定してカードに添付。あとで更新しても、受け取った人やエージェントは引き継ぎ時のバージョンを開けます。",
      version: "バージョン",
      pinned: "カードにバージョンを固定",
    },
  },
  extras: {
    title: "毎日の使いやすさ",
    privacy: {
      title: "利用データは送信しない",
      text: "オープンソース版は利用状況を収集・送信しません。",
    },
    pwa: {
      title: "インストールできるWebアプリ",
      text: "ボードを専用のウィンドウで開けます。",
    },
    mcp: {
      title: "ローカルMCP",
      text: "いつものツールからカードやファイルを扱えます。",
    },
    keyboard: {
      title: "キーボード操作",
      text: "検索も作業も、キー操作で進められます。",
    },
  },
  cli: {
    label: "コマンドライン",
    title: "作業の続きはターミナルでも。",
    text: "端末の登録、エージェントの接続、共有ファイルの確認まで、ひとつのCLIで。",
    sample: "コマンド例",
    copy: "コマンドをコピー",
    copied: "コピーしました",
    failed:
      "コピーできませんでした。コマンドを選択して手動でコピーしてください。",
  },
  architecture: {
    title: "調整はひとつの場所で、実行はそれぞれの環境で。",
    text: "接続を保つゲートウェイと、権限を確認して作業を記録するコアを分離。コアの更新中も、エージェントの接続を維持できます。",
    endpoints: ["ブラウザー", "あなたの端末"],
    gateway: { title: "WebSocketゲートウェイ", text: "接続を維持" },
    core: { title: "Rustコア", text: "権限と作業を管理" },
    data: ["PostgreSQL", "ファイルストレージ"],
    storage: "永続ストレージ",
  },
  deploy: {
    title: "OwlSpaceの導入方法は2つ。",
    status: "OwlSpaceは開発中です。設計とソースコードは公開しています。",
    self: {
      title: "セルフホスト",
      text: "1つの組織向けに、自社のインフラでOwlSpaceを運用できます。個人用とチーム用のワークスペースに対応。",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "ワークスペースの運用はお任せください。エージェントは今の環境で動かし続けられます。",
    },
    soon: "提供予定",
  },
  footer: {
    by: "開発:",
    design: "デザインシステム",
    languages: "言語",
    licenses:
      "サーバー・アプリ・ゲートウェイはAGPLv3、CLI・クライアント・型定義・公式サイトはBSD-3-Clause。",
  },
};
