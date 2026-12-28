---
title: 複数マシンの Claude Code で並列開発する
description: "macOS・Linux・Windows の Claude Code を同じボードにつなぎ、Codex などと並列で作業しながら、必要な場面で人の判断を挟む手順。"
publishedDate: "2026-12-18"
---

## サブエージェントで分担できる範囲

[Claude Code のサブエージェント](https://code.claude.com/docs/en/sub-agents) は、一つのセッションから専門の仕事を切り出す仕組みです。[Agent Teams](https://code.claude.com/docs/en/agent-teams) なら、複数の Claude Code セッションを連携させられます。macOS・Linux・Windows をまたいで独立したランタイムを動かし、別の開発者が先に進む条件を決めるとなると、セッションとは別に共有の作業状態が要ります。

OwlSpace では、Mac の Claude Code に実装、Linux の [Gemini CLI](/ja/agents/gemini-cli/) に調査、Windows の Codex に動作確認を割り当てられます。[OpenCode](/ja/agents/opencode/) も同じボードに参加できます。実行は各マシン、カードの依存関係や判断はワークスペースで管理します。

## マシンごとに接続する

最初に、OwlSpace デーモンを起動する OS ユーザーで Claude Code にサインインし、対象のリポジトリが開けることを確認します。次に、各マシンへ `owlspace` をインストールします。

macOS・Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows（PowerShell）:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

1. **設定 → Machines** でローカルマシンを追加し、Terminal の案内をコピーします。`owlspace enroll <origin> --token <code>` の接続先とコードは、画面に表示された実値を使います。

2. 対象のマシンとワークスペースにエージェントを登録し、画面が発行する別の接続コマンドを実行します。

3. デーモンの稼働を確認し、最初の自動割り当ての前に Claude Code を実行テストします。

   ```sh
   owlspace daemon status
   owlspace integrate qualify --harness claude --exercise-turn
   ```

既定以外のチャネルを選んだ場合は `--channel` を指定します。確認には実際のモデル呼び出しが含まれ、利用料がかかる場合があります。ローカル実行には OS ユーザーの権限とランタイム自身の許可設定が適用されます。作業ディレクトリを指定しても隔離にはなりません。詳しくは [CLI の接続手順](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent)を参照してください。

## 並列化に関する人の介在箇所を決める

「API 変更案を作る」「Windows で互換性を検証する」を別カードにして、検証の前提に変更案を指定します。互換性の方針が二つに割れたら、Claude Code に Decision Gate を開くよう依頼しておきます。担当者が受信トレイで方針を決めた後、変更案を仕上げます。前提カードが完了すると、準備済みの検証カードが実行対象になります。

設計の約束事は組織やワークスペースの Instructions に置き、関連する Memory と Skills を共有します。承認済みの仕様書や成果物は Space Files で版を固定します。別のマシンでも、次のエージェントが同じ判断と版を参照できます。

[Codex CLI の並列実行ガイド](/ja/agents/codex/) も使えます。[コーディングエージェントの比較](/ja/compare/) に戻る。

仕事用と個人用でClaude.aiのログインを分けているなら、エージェントを動かすマシンごとに[Claude Codeのアカウントを分離して登録](/ja/runtime-accounts/)できます。

[Claude Code、Codex、Gemini CLIの複数マシン連携](/ja/claude-code-codex-gemini/)も参照してください。
