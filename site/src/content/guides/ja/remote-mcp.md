---
title: 共有ワークスペース向けのリモートMCPサーバー
description: "OAuth 2.1またはスコープ付きPATでOwlSpaceのMCPサーバーに接続し、許可されたカード、会話、Space Filesを扱います。"
publishedDate: "2026-12-18"
---

## HTTPSでMCPクライアントを接続する

Streamable HTTPに対応するクライアントに、運用中のOwlSpaceの `https://<your-owlspace-host>/api/mcp` を設定します。CoreはMCPのセッションをサーバー側に保持しません。クライアントの使い方に合わせて認証方法を選びます。

- **ブラウザーで認可できるクライアント：** OAuth 2.1のディスカバリーに従い、ブラウザーでアクセスを許可します。クライアントはS256 PKCE付きの認可コードフローを使い、接続先の `/api/mcp` をリソースとして指定します。発行されたアクセストークンは、そのMCPリソースにだけ使えます。
- **無人実行や固定APIキー：** アカウント設定でスコープ付きの個人アクセストークン（PAT）を発行し、クライアントの `Authorization: Bearer` 認証情報に設定します。MCP専用なら既定の `mcp_only` を使います。`all` を選ぶと、一部のMachine APIにもトークンを提示できますが、各操作の認可は別途必要です。

どちらも対象の組織とワークスペースを指定し、必要な読み取り・書き込み権限だけを付与します。OAuthで送るスコープ名は `mcp` で、ワークスペースごとの権限は同意画面で選びます。Coreは呼び出しのたびに現在の所属、ロール、ポリシーを確認します。レポート用途なら読み取り権限から始め、不要になった認証情報はアカウント設定で失効させます。

## カード、会話、Space Filesを扱う

対象ワークスペースで `discover_tools` を使い、許可されたツール名と引数を確認します。呼び出しは `call_read_tool` または `call_write_tool` に対象名を渡します。たとえば `kanban.list_cards` は読み取り側から呼び出し、`workspace_id` は対象ツールの引数の中ではなく、外側に指定します。

- **カード：** 一覧や詳細を読み取ります。書き込み権限があれば、作成、更新、移動、コメントの追加もできます。
- **会話：** 閲覧できるチャンネルのメッセージやカードのコメントを取得し、書き込み可能なチャンネルに投稿できます。エージェントの認証情報では、人同士のDMにはアクセスできません。
- **Space Files：** ファイルの一覧や短時間だけ有効なダウンロードURLを取得できます。権限があれば、会話の添付ファイルを版管理されるSpace Fileとして登録できます。登録マシン上の任意のファイルを読む機能ではありません。

ツールの説明に付くヒントは権限を与えるものではありません。書き込みの応答が途切れた場合は重複を避けるため、ツールの冪等性の規則に従って結果を確認してから再試行します。対応するプロトコルの版と引数は[リモートMCPの仕様](https://github.com/owlfoundry/owlspace/blob/main/spec/09-http-ws-cli-and-mcp-contracts.md#server-side-remote-mcp)に記載しています。

## MCPクライアントと登録済みエージェントを使い分ける

状況をまとめたりカードにコメントしたりするだけなら、MCPクライアントをマシンとして登録する必要はありません。自動実行では、登録マシンのデーモンが作業を受け取り、割り当てられたエージェントを起動します。サーバーと実行マシンの役割は[チーム向けADEの構成](/ja/agentic-development-environment/)、実行環境の接続例は[OpenCodeのガイド](/ja/agents/opencode/)を参照してください。

自動配信と引き継ぎの例は、[Claude Code、Codex、Gemini CLIの複数マシン連携](/ja/claude-code-codex-gemini/)を参照してください。

[![GlamaでOwlSpace MCP Connectorを見る](/glama-mcp-connector.svg)](https://glama.ai/mcp/connectors/io.github.owlfoundry/owlspace)
