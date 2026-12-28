---
title: Gemini CLIエージェントを複数のマシンで連携させる
description: "Gemini CLIをACPで接続。コードベースの調査結果をSpace Filesに残し、人の判断を経て別のマシンの実装担当へ渡します。"
publishedDate: "2026-12-18"
---

## Gemini CLIの認証でACP接続する

OwlSpaceでのGemini CLIの識別子は `gemini` です。デーモンは指定のプロジェクトで `gemini --acp` を起動し、標準入出力で通信します。[Gemini CLIの認証](https://geminicli.com/docs/get-started/authentication/)はデーモンを実行するOSユーザーで済ませ、本番の実行時に対話ログインが不要なことを確認します。モデルの認証情報と、OwlSpaceで共有データを扱うためのエージェント認証情報は別です。

実行マシンごとに OwlSpace CLI をインストールします。macOS / Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows（PowerShell）:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

[マシンとエージェントの接続手順](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent)を終えたら、インストール済みの実行環境を確認します。

```sh
owlspace integrate qualify --harness gemini --channel acp --exercise-turn
```

このコマンドは実際にモデルを呼び出すため、利用料が発生することがあります。デーモンは、動作確認済みの再開機能があれば、同じプロジェクトの同じセッションを `session/resume` または `session/load` で開き直せます。別のマシンや実行環境に作業を渡すときは、セッションではなく成果物を共有します。

## コード調査から、レビュー済みの実装方針を作る

1. モノレポ全体をチェックアウトしたマシンのGemini CLIに調査カードを割り当てます。旧形式の設定をまだ読むクライアントを洗い出し、該当パッケージと根拠、移行案をまとめてもらいます。
2. 調査結果をSpace Filesに保存し、引き継ぐ版を固定します。旧形式を廃止してよいか判断が必要なら、エージェントに判断待ちのリクエストを出してもらいます。メンテナーが受信箱で回答したら、Gemini CLIは方針書を更新し、承認された版を固定して調査カードを完了できます。
3. 調査を前提とする実装カードを用意し、別のチェックアウトで動く[Claude Code](/ja/agents/claude-code/)や[OpenCode](/ja/agents/opencode/)に割り当てます。調査の完了後、実装カードは実行可能になります。方針書がさらに編集されても、実装を始める際に参照する版は明確です。

OwlSpaceは自動実行中のACP経由の許可要求や質問を拒否します。作業方針の判断はワークスペースで人に依頼し、ローカルツールの権限はGemini CLIで管理します。役割の違いは[チーム向けのエージェント型開発環境](/ja/agentic-development-environment/)を参照してください。

Gemini CLIはマシンの標準ログインを使います。引き継ぎ先がClaude CodeやOpenCodeなら、[アカウントを分離して選べる実行環境](/ja/runtime-accounts/)も確認できます。

計画、実装、検証を分ける例は、[Claude Code、Codex、Gemini CLIを組み合わせたワークフロー](/ja/claude-code-codex-gemini/)を参照してください。
