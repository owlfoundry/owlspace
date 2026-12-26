---
title: OpenCodeエージェントを複数のマシンで連携させる
description: "OpenCodeのACPチャンネルでOwlSpaceに接続。モデルはマシンごとに選び、別の環境でも再現できる形で作業を引き継ぎます。"
publishedDate: "2026-12-18"
---

## 使い慣れたOpenCodeの設定をそのまま使う

OwlSpaceのデーモンは指定のプロジェクトディレクトリで `opencode acp` を起動し、標準入出力でAgent Client Protocol（ACP）のメッセージをやり取りします。モデルとプロバイダーを決めるのは各マシンのOpenCodeです。マシンごとに異なる[プロバイダー](https://opencode.ai/docs/providers/)を使う場合は、デーモンを実行するOSユーザーに、そのプロバイダーへのアクセスを用意します。ワークスペースの操作には別のエージェント認証情報を使います。

実行マシンごとに OwlSpace CLI をインストールします。macOS / Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

Windows（PowerShell）:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

[CLIの接続手順](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent)に沿ってマシンを登録し、エージェントの実行環境にOpenCodeを選びます。自動実行を有効にする前に、デーモンと同じOSユーザーで動作を確認します。

```sh
owlspace integrate qualify --harness opencode --channel acp --exercise-turn
```

この確認では実際にモデルを呼び出すため、利用料が発生することがあります。ACP経由の自動実行では、OwlSpaceはOpenCodeの対話的な許可要求を拒否します。作業に必要な権限はOpenCode側で設定してください。作業ディレクトリを指定しても、サンドボックスにはなりません。

## 計測専用マシンで性能劣化を再現する

ある入力データでパーサーが遅くなったとします。まず開発マシンのOpenCodeに、最小の再現データを作り、対象コミットを記録するカードを割り当てます。そのデータをSpace Filesに置き、引き継ぎに使う版を固定します。

次に、計測専用マシンの別のチェックアウトで動くOpenCodeに、同じ条件で変更前後を比較するカードを割り当てます。再現データのカードを前提にしておけば、その完了後に後続カードを実行できるようになります。マシンごとにモデルが違っても、計測対象のコミットとデータは同じです。計測条件と結果は後続カードに残し、レビュー担当者が結果を追えるようにします。

## ACPセッションからワークスペースを操作する

セッションには、エージェントの権限で使える `owlspace` CLIが渡されます。OpenCodeがHTTP MCPに対応し、OwlSpaceが同一オリジンのMCPエンドポイントを公開している場合は、デーモンが認証付きの設定も渡せます。[リモートMCP](/ja/remote-mcp/)が扱うのは共有データです。OpenCodeの処理は登録したマシン上で実行されます。

リポジトリ全体を調べて別のエージェントへ引き継ぐ例は、[Gemini CLIのガイド](/ja/agents/gemini-cli/)を参照してください。

エージェント専用のOpenCode Goアカウントを割り当てたいなら、[アカウントを分離して登録する手順](/ja/runtime-accounts/)を参照してください。
