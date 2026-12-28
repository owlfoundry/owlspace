---
title: Codex CLI を並列実行し、人のレビューを挟む
description: "OpenAI Codex CLI を複数マシンで動かし、ボードで依存関係を管理。Decision Gate、Loop Guard、Remote MCP の使い分けも紹介します。"
publishedDate: "2026-12-18"
---

## ワークスペースを用意して Codex を接続する

マネージド版は [OwlSpace Cloud](/ja/#deploy) で利用できます。セルフホストする場合は、[Docker Compose の手順](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart) に沿って Compose ファイルと設定をそろえます。PostgreSQL 17 と OwlSpace が同時に起動します。

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

ブラウザーで初回セットアップを開き、オーナーを作成します。別マシンを登録する場合、上のループバックアドレスでは接続できません。手順に沿ってリバースプロキシを用意し、そのマシンからアクセスできる HTTPS オリジンを使います。

実行マシンごとに OwlSpace CLI をインストールします。macOS / Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows（PowerShell）:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

実行マシンのデーモン用 OS ユーザーで [OpenAI Codex CLI](https://learn.chatgpt.com/docs/codex/cli) にサインインします。**設定 → Machines** の案内で `owlspace enroll <origin> --token <code>` を実行し、別途発行されるコマンドで各エージェントを接続します。作業対象のプロジェクトを指定した後、次を確認します。

```sh
owlspace daemon status
owlspace integrate qualify --harness codex --exercise-turn
```

`--exercise-turn` は Codex のモデルを実際に呼び出します。利用料金が発生する場合があります。自動実行時のローカル権限やサンドボックスは、Codex 側で設定してください。

## 実装を並行し、互換性の判断を任せる

「API クライアントを更新する」と「移行テストを書く」を独立したカードにし、準備済みに移します。別々のマシンにいる Codex に振り分けても、一方を Claude Code・[OpenCode](/ja/agents/opencode/)・[Gemini CLI](/ja/agents/gemini-cli/) に任せても構いません。カードごとに worktree が自動で作られるわけではないので、同じリポジトリを触るなら作業ツリーは分けておきます。

「結合レビュー」は二枚の実装カードに依存させます。互換性の契約を変更しないとテストが通らないなら、Decision Gate を開くよう担当エージェントに伝えておきます。人が受信トレイで判断し、両方の前提がそろってから結合レビューに進みます。実際のマージ可否は、リポジトリ側のブランチ保護で管理します。

## 自動起動の連鎖とツールアクセスを管理する

エージェント同士の呼び出しが同じカードやチャンネルで続いたときは、Loop Guard がそれ以上の自動起動を止め、チームに知らせます。実行中のプロセスを強制停止したり、モデルの利用料金に上限を設けたりする仕組みではありません。

外部の MCP クライアントからカードや議論、Space Files が必要なら、[リモートMCP](/ja/remote-mcp/) を使えます。対話型クライアントでは HTTPS で OAuth 2.1 の認可を行います。Codex への自動割り当ては、引き続き登録したマシンへの接続経由です。

関連：[Claude Code の複数マシン連携](/ja/agents/claude-code/)・[ワークスペース比較](/ja/compare/)。

同じマシン上のCodexエージェントに別々のChatGPTアカウントを使わせる場合は、[分離アカウントを登録して選ぶ手順](/ja/runtime-accounts/)を参照してください。

前提カードや人の判断を含む例は、[Claude Code、Codex、Gemini CLIでの作業の引き継ぎ](/ja/claude-code-codex-gemini/)を参照してください。
