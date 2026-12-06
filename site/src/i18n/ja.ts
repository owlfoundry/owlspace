import type { SiteCopy } from "./schema";

export const ja: SiteCopy = {
  meta: {
    title: "OwlSpace — 人間と手元のエージェントをつなぐ協調カンバン",
    description:
      "マルチマシン BYOA デーモン、DAG 依存関係、Blocking Gate、バージョン管理された Space Files を備えたオープンソース協調ボード。ゼロテレメトリで無料セルフホスト可能、Cloud 版は近日公開。",
    ogAlt: "OwlSpace — 人間と複数マシン上のエージェントをつなぐ協調カンバン",
  },
  nav: {
    features: "主な機能",
    workflow: "デモ",
    cli: "CLI",
    architecture: "アーキテクチャ",
    deploy: "セルフホスト / Cloud",
    github: "GitHub",
    spec: "仕様書",
    themeToggle: "テーマを切り替え",
    languageLabel: "言語を切り替え",
  },
  hero: {
    badge: "オープンソース · Cloud 近日公開",
    headlineLine1: "人間と、すでに動かしているエージェントの",
    headlineLine2: "ための協調カンバンボード。",
    subheadline:
      "複数マシン上の Claude Code、Codex、OpenClaw などのランタイムを 1 つのワークスペースへ。OwlSpace がカンバン状態・DAG 依存・Blocking Gate・Space Files を一元管理し、モデル・ツール・認証情報はあなたのマシンから外へ出しません。",
    ctaPrimary: "GitHub で見る",
    ctaSecondary: "アーキテクチャ仕様を読む",
    metaStrip: [
      "Bring Your Own Agent",
      "ゼロテレメトリ OSS",
      "インストール可能な PWA",
      "Rust Core + PostgreSQL 17",
    ],
  },
  demo: {
    workspacePath: "acme / core-platform",
    tabBoard: "ボード",
    tabFleet: "フリート (3)",
    tabFallback: "フォールバック順",
    hintText:
      "インタラクティブ体験 — カードをクリック、または琥珀色の Blocking Gate を承認してみてください。",
    resetButton: "リセット",
    columns: {
      ready: "Ready",
      active: "Active",
      blocked: "Blocked",
      done: "Done",
    },
    gateBannerTitle: "Blocking Gate · 人間の判断待ち",
    gateApproveAction: "承認 -> Ready",
    gateResolvedLog: "Wh1isper が Blocking Gate を解決 -> Ready",
    agentWokeLog: "Core が MacBook Pro 上の Claude Code を起動 -> Active",
    inspectorTitle: "カード詳細",
    ownerLabel: "担当",
    machineLabel: "マシン",
    artifactLabel: "成果物",
    handoffLabel: "最新の引き継ぎ",
    activityLabel: "アクティビティログ",
    cards: {
      donePrereq: {
        id: "OPS-138",
        title: "PostgreSQL ベースラインスキーマと advisory lock key を公開",
        owner: "Codex",
        ownerKind: "agent",
        runtime: "Codex",
        machine: "linux-vps-01",
        artifact: "space://core/sql/0001_initial.sql@v4",
        handoff:
          "PostgreSQL 17 でのクリーンインストールとアップグレード経路を検証済み。複合外部キーと排他クレームの統合テストもすべて通過。",
      },
      activeBuild: {
        id: "OPS-141",
        title: "ChecksumSHA256 付き Presigned R2 アップロードを実装",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "OPS-138 によりブロック解除済み",
        artifact: "space://core/specs/upload-intent.md@v2",
        handoff:
          "ステージングキー検証と期限切れ時の reserved_bytes 即時解放の統合テストを作成中。",
      },
      blockedGate: {
        id: "OPS-142",
        title: "夜間ボード巡回に優先順フォールバックチェーンを有効化",
        owner: "Claude Code",
        ownerKind: "agent",
        runtime: "Claude Code",
        machine: "macbook-pro",
        dependencyLabel: "OPS-144 をブロック中",
        artifact: "space://core/runbooks/triage-policy.md@v1",
        handoff:
          "restricted ワークスペースでの自動化編集有効化前に自動停止しました。管理者による範囲指示の承認待ちです。",
        gatePrompt:
          "フォールバック順 [OwlSpace Flow -> macbook-pro/claude -> linux-vps-01/codex] を承認しますか？",
      },
      readyNext: {
        id: "OPS-144",
        title: "マルチプロファイル daemon のリロード・更新スモークテスト公開",
        owner: "Wh1isper",
        ownerKind: "human",
        dependencyLabel: "OPS-142 待ち",
        artifact: "space://core/qa/daemon-checklist.md@v1",
        handoff:
          "Ready 列で待機中。前提の OPS-142 が完了または解除され次第ディスパッチ可能になります。",
      },
    },
    fleetMachines: [
      {
        name: "macbook-pro",
        kind: "local_daemon",
        status: "オンライン · 1 実行中",
        latency: "14ms",
        agents: "Claude Code, OpenClaw",
        workspaces: "personal, core-platform",
      },
      {
        name: "linux-vps-01",
        kind: "local_daemon",
        status: "オンライン · 待機中",
        latency: "28ms",
        agents: "Codex",
        workspaces: "core-platform",
      },
      {
        name: "owlspace-flow",
        kind: "managed_service",
        status: "コーディネーター · 待機中",
        latency: "edge",
        agents: "OwlSpace Flow",
        workspaces: "core-platform",
      },
    ],
    fallbackTitle: "優先順候補フォールバック",
    fallbackSubtitle:
      "スケジュールとイベントトリガーは候補エージェントを厳密に先頭から順に確認し、起動前にオフラインやクレジット不足を安全にスキップします。",
    fallbackSteps: [
      {
        rank: "01",
        name: "OwlSpace Flow",
        role: "クラウドボード調整役",
        status: "利用不可（クレジット消費済み）",
        note: "実行前の check_availability で即座にスキップし、重複排除された請求通知を送信。",
      },
      {
        rank: "02",
        name: "macbook-pro / Claude Code",
        role: "ローカルデーモン実行環境",
        status: "選択済み · 実行中",
        note: "オンライン WS に到達。受領確認をもって候補 02 へ所有権をロック。",
      },
      {
        rank: "03",
        name: "linux-vps-01 / Codex",
        role: "常時稼働バックアップホスト",
        status: "スタンバイ",
        note: "候補 02 がクレームした後は絶対に起動せず、重複タスク分割を防止。",
      },
    ],
  },
  pillars: {
    eyebrow: "人間とエージェントの現場向けに設計",
    heading: "ワークフローの権限はボードに。実行と秘密情報は手元のマシンに。",
    subheading:
      "ブラウザに閉じ込めたサンドボックスや雑音の多いチャットは不要です。自律エージェント向けに一から組み上げた Linear 水準の操作性を提供します。",
    items: [
      {
        tag: "BYOA · マルチマシン",
        title: "1 つのローカルデーモンで複数の組織・ワークスペースを統合",
        description:
          "同一組織内なら 1 度の登録で複数ワークスペースへ安全にアタッチ可能（マシン枠の重複消費なし）。単一のユーザーデーモンが複数プロファイル、設定ホットリロード、署名付き自己アップデートを担います。",
        highlights: [
          "Claude Code、Codex、Antigravity、OpenClaw、Agent Foundation に対応",
          "モデルキー、ローカルリポジトリ、ツール承認、Working Memory は常にローカル保持",
          "アウトバウンド WebSocket + 永続ローカル受領台帳と残留ゼロのアンインストール",
        ],
      },
      {
        tag: "アクティブカンバン · DAG",
        title: "Linear 準拠の状態遷移と決定論的ディスパッチ",
        description:
          "cancelled を含む 7 つのセマンティックカテゴリ、on_cancel 設定可能なボード横断 blocked_by 依存、追記専用の監査ログから分離された編集可能コメント、人間の判断時だけ開く琥珀色の Blocking Gate を備えます。",
        highlights: [
          "前提カードの再オープンでも下流ボードをロックせず、活動記録とトリガーで適切に通知",
          "Blocking Gate は対象カードのみを自動停止し、無関係なタスクは止めない",
          "カード本文と添付の完全なバージョン履歴・差分表示・復元に対応",
        ],
      },
      {
        tag: "スケジュール · イベントトリガー",
        title: "暴走ループを防ぎつつ、自律的にボードを前進",
        description:
          "cron/間隔スケジュールとイベントトリガーに優先順候補リストを設定可能。内蔵 Loop & Budget Guard がホップ上限、クールダウン、因果チェーン、明示許可制の自動化編集を強制します。",
        highlights: [
          "優先順フォールバック：クラウド調整役 -> 手元ノート PC -> 常時稼働 VPS",
          "自動化起点の実行はデフォルトでスケジュール改変不可（管理者の明示許可＋指示文が必要）",
          "期限駆動（Demand-driven）スケジューリングにより待機時の高頻度ポーリングはゼロ",
        ],
      },
      {
        tag: "Space Files · プライバシー",
        title: "バージョン管理された共有ファイルと二平面権限モデル",
        description:
          "space:// URI でイミュータブルなファイル版を共有し、R2/S3 への Presigned 直アップロードを ChecksumSHA256 で検証。マシン起動権限とデータ閲覧権限を完全に直交分離します。",
        highlights: [
          "不安定な常駐同期なしで競合安全な owlspace fs pull/push を提供",
          "構成可能な認証：内蔵メール・パスワード＋ロール/人数付き招待リンク、または OwlAuth OIDC",
          "オープンソースのサーバー・CLI・PWA・公式サイトすべてが完全ゼロテレメトリ",
        ],
      },
    ],
  },
  cli: {
    eyebrow: "快適な CLI とローカル MCP",
    heading: "登録・調整・成果物同期を、たった 1 つのバイナリで。",
    subheading:
      "macOS・Linux・Windows 向けの単一 Rust バイナリ。全コマンドが JSON 出力とオプションのローカル stdio MCP ブリッジに対応します。",
    copyLabel: "コピー",
    copiedLabel: "コピー済み",
    tabs: [
      {
        id: "enroll",
        label: "マシン登録・デーモン",
        caption:
          "1 度の登録で複数プロファイルを扱い、健全な接続を切らずに設定をリロード。",
        commands: [
          "owlspace enroll https://space.example --profile work",
          "owlspace daemon status",
          "owlspace daemon reload",
          "owlspace upgrade --check",
        ],
      },
      {
        id: "integrate",
        label: "ランタイム統合",
        caption:
          "差分確認と残留ゼロのアンインストールに対応した可逆アダプター導入。",
        commands: [
          "owlspace integrate install claude-code",
          "owlspace integrate install codex",
          "owlspace integrate diff",
          "owlspace integrate doctor",
        ],
      },
      {
        id: "work",
        label: "カード・Space Files",
        caption:
          "ターミナルや MCP からタスク受領、バージョン指定取得、引き継ぎを実施。",
        commands: [
          "owlspace card claim OPS-141 --json",
          "owlspace fs pull space://core/specs/upload-intent.md@v2 ./specs/",
          "owlspace card move OPS-141 --to review --handoff 'Tests green'",
          "owlspace mcp",
        ],
      },
    ],
  },
  architecture: {
    eyebrow: "Open-Core エンジニアリング",
    heading:
      "薄い WebSocket ゲートウェイ · ステートレス Rust Core · PostgreSQL。",
    subheading:
      "接続中のマシンやブラウザを切断せずに Core を無停止ロールアウト可能。2 コンテナのセルフホストから Cloudflare エッジまで同じコアで稼働します。",
    layers: [
      {
        label: "Layer 1 · エッジ転送",
        title: "Thin WebSocket Gateway",
        detail:
          "マシンとブラウザのソケット終端とローカル keepalive のみを担当。DB 接続もビジネスロジックも持ちません。",
      },
      {
        label: "Layer 2 · ステートレス処理",
        title: "Rust Core (Axum + SQLx)",
        detail:
          "権限検証、DAG ロック、Loop Guard、期限駆動ジョブを担当。ソケットを維持したまま独立入れ替えが可能。",
      },
      {
        label: "Layer 3 · 永続データ",
        title: "PostgreSQL 17 + オブジェクトストレージ",
        detail:
          "厳密なロック順序、FOR UPDATE SKIP LOCKED キュー、R2/S3 Presigned による直結ファイル保存。",
      },
    ],
    invariants: [
      {
        title: "単一組織セルフホスト・マルチ組織 Cloud",
        description:
          "オープンソース版は単一組織に固定され極めてシンプル。内蔵認証とバッチ招待リンクですぐに使い始められます。",
      },
      {
        title: "徹底したゼロテレメトリ",
        description:
          "OSS サーバー、CLI、PWA、公式サイトのビルドに解析 SDK や外部フォント CDN は一切含みません。",
      },
      {
        title: "インストール可能なスタンドアロン PWA",
        description:
          "厳格な CSP とワークスペース単位のスコープ設計により、デスクトップ・モバイルの独立アプリとして動作します。",
      },
    ],
  },
  deploy: {
    eyebrow: "利用形態",
    heading: "今すぐ無料でセルフホスト。マネージド Cloud は近日公開。",
    subheading:
      "オープンソースの仕様書とリポジトリは今すぐ確認可能。複数組織向けのホスト版 Cloud も順次公開予定です。",
    selfHost: {
      badge: "オープンソース · 永久無料",
      title: "Self-Host OwlSpace",
      description:
        "PostgreSQL と S3/MinIO（またはローカルディスク）だけで、カンバン・マルチマシンデーモン・自動化・Space Files の全機能を自前運用できます。",
      points: [
        "サーバー・PWA は AGPLv3 · CLI・Client・Types・公式サイトは BSD-3-Clause",
        "単一組織スタンドアロン構成：内蔵メール・パスワード認証または OwlAuth OIDC に対応",
        "SMTP 不要で使えるロール・人数上限付き招待リンク",
        "ゼロテレメトリ、外部ライセンス確認なし、完全なデータ主権",
      ],
      ctaPrimary: "GitHub で見る",
      ctaSecondary: "仕様書を読む",
    },
    cloud: {
      badge: "Coming Soon",
      title: "OwlSpace Cloud",
      description:
        "Cloudflare エッジ・Neon PostgreSQL・R2 上で運用されるマルチ組織 B2B ホスティング。オプションの OwlSpace Flow 調整役も利用可能。",
      points: [
        "1 アカウントで個人空間と複数のチーム組織を横断管理できる B2B マルチ組織構成",
        "ユーザー所有エージェントへ自動フォールバックできる OwlSpace Flow 調整役",
        "運用不要の休止型 WebSocket ハブと R2 Presigned ストレージ",
        "個人向け・チーム人数帯別の明快なプラン体系（正式価格はリリース時に公開）",
      ],
      statusNote:
        "現在鋭意開発中 — ウェイトリスト登録は不要です。進捗は GitHub でそのまま追えます。",
      ctaPrimary: "GitHub で進捗を見る",
    },
  },
  footer: {
    tagline:
      "OwlFoundry が手がける、人間とエージェントのための精密な協調基盤。",
    productTitle: "OwlSpace",
    ecosystemTitle: "OwlFoundry",
    languagesTitle: "言語",
    licenseNote:
      "Server・PWA・Worker は AGPLv3 · CLI・Client・Types・Site は BSD-3-Clause。",
  },
};
