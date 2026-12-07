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
    fleet: "端末",
    files: "Space Files",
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
  story: {
    lifecycle: {
      title: "やり取りはカードの中で",
      text: "カードを共同で担当し、コメントからフローを起動して、引き継ぐ版を固定。",
    },
    feedback: "冒頭にお客様の声を入れてください。",
    assigned: "ノラとScribeが共同で担当",
    flowTriggered: "コメントからフローを起動",
    versionPinned: "版をカードに固定",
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
  finale: { title: "エージェントを、チームに迎えよう。" },
  footer: {
    by: "開発:",
    design: "デザインシステム",
    languages: "言語",
    licenses:
      "サーバー・アプリ・ゲートウェイはAGPLv3、CLI・クライアント・型定義・公式サイトはBSD-3-Clause。",
  },
};
