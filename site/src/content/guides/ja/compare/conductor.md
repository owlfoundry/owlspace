---
title: OwlSpace・Conductor・Paradev の比較
description: "Conductor のクラウドサンドボックス、旧 Superset の Paradev、Rust と PostgreSQL でセルフホストできる OwlSpace の違いを解説します。"
tableLabel: "Conductor、Paradev、OwlSpace の導入方式の比較"
publishedDate: "2026-12-18"
---

## 並列セッションをどこで動かすか

[Conductor](https://www.conductor.build/) は、チームのコーディングエージェントをクラウドのサンドボックスで動かすサービスを前面に出しています。自分のサブスクリプションや API キーを登録し、デスクトップやモバイル、API から使えます。[Meta への参加を伝えた告知](https://www.conductor.build/announcement) のとおり、Meta 傘下で開発が続いています。ローカルで動かすワークスペースもありますが、[チーム向けクラウド製品](https://www.conductor.build/terms) は自前でホストする OSS ではありません。

[Paradev](https://paradev.com/) は旧 Superset（`superset.sh`）です。MIT ライセンスのもとで公開されており、デスクトップ、Web、モバイルから並列セッションを扱えます。実行先はローカルまたはクラウド。ブランチを分けて作業し、差分や PR チェックをアプリ内で確認できます。

## 運用するもの、委ねるもの

| 観点           | Conductor                              | Paradev                                    | OwlSpace                                                        |
| -------------- | -------------------------------------- | ------------------------------------------ | --------------------------------------------------------------- |
| 作業の起点     | チーム向けクラウドサンドボックス       | 並列ブランチとレビュー                     | 人とエージェントの共有ボード                                    |
| 実行環境       | サブスクリプションまたはキーを持ち込む | 既存エージェントをローカルやクラウドで実行 | 自前の登録済みマシン、または対応クラウドプロバイダー            |
| 提供形態       | ホスト型のチームサービスとクライアント | MIT、セルフホストまたはクラウド            | Rust と PostgreSQL 17 でセルフホスト。OwlSpace Cloud は提供予定 |
| 作業のつなぎ方 | 変更を並行して確認                     | 分離したブランチ、差分、PR チェック        | カードの前提条件、人による Decision Gate、Remote MCP            |

OwlSpace では、AGPLv3 のサーバーがボードと権限、作業の状態を管理します。CLI とクライアントは BSD 3-Clause。BYOA で既存のランタイムを持ち込む場合、実行はそのマシンの OS ユーザーとして行い、認証とツールの許可は各ランタイムの設定に従います。Decision Gate が扱うのはチームの作業方針です。カード、議論、ファイルにアクセスするツールには、必要に応じて Remote MCP を使えます。

## Conductor や Paradev を選ぶ場合

環境構築の時間を減らしてすぐクラウドで実装を始めたいなら **Conductor**。複数ブランチを行き来する負担を減らし、端末を切り替えて差分確認を続けたいなら **Paradev** が候補です。

## OwlSpace を選ぶ場合

承認を担当者に回し、検証を別マシンに引き継ぎ、作業順も制御したいなら OwlSpace が向きます。[Codex CLI の導入ガイド](/ja/agents/codex/) で具体的な進め方を確認するか、[比較一覧](/ja/compare/) に戻れます。
