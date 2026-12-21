[English](./README.md) | 日本語

# mcms-cli

[![npm](https://img.shields.io/npm/v/@mrmtsu/mcms-cli)](https://www.npmjs.com/package/@mrmtsu/mcms-cli)
[![CI](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/npm/l/@mrmtsu/mcms-cli)](./LICENSE)

> 非公式プロジェクトです。このCLIは microCMS 公式とは無関係であり、承認・運営されていません。

mcms-cli は、microCMS のコンテンツ運用の状態を JSON で返す CLI です。画面は利用者や AI が自由に作れます。いわば「コンテンツ運用のヘッドレス化」のための土台です。

- **公式 MCP にない分析**: 参照関係の逆引き・グラフ、統合の試算、スナップショットの比較、未参照メディアの検出
- **JSON で返す**: `--json` の安定した出力と終了コードで、AI や CI が機械的に判定できます
- **読み取り専用から試せる**: 最初の一歩は書き込みなしのチェック2件です
- **安全な書き込み**: payload 検証と `--dry-run` を挟む手順を前提にしています

## まず試す（読み取り専用）

前提は Node.js 22.24.0 以降の 22.x、24.24.0 以降の 24.x、または 26.15.1 以降の 26.x と、bash や zsh などのシェルです。

Node.js 本体の脆弱性修正を適用するには、CLI とは別に Node.js を更新してください。

1. インストールする（どちらか一方）

```bash
npm i -g @mrmtsu/mcms-cli
# mise を使う場合はこちら: mise use -g npm:@mrmtsu/mcms-cli
microcms --version   # 例: 0.12.0 のように表示されれば成功です
```

2. プロファイルを設定する

`<service-domain>` はサービス URL `https://<service-domain>.microcms.io` の `<service-domain>` 部分、`my-service` は任意のプロファイル名です。API キーは microCMS の管理画面で発行し、書き込み権限のないものを推奨します。以下の2件には、コンテンツの取得（GET）と、マネジメント API の API 一覧・スキーマ取得・メディア一覧の権限が必要です。

```bash
microcms auth profile add my-service --service-domain <service-domain> --set-default --json
# profile add は service domain のみ保存します。API キーは login で保存します（入力は表示されません）。
microcms auth login --profile my-service --prompt --json
microcms auth status --json
```

`auth status` の出力で `"apiKeyAvailable": true` を確認してください。`false` の場合（keychain のない環境では login がキーを保存できません）は、環境変数でキーを渡します。次のコマンドはキーを表示せずに読み取るため、シェル履歴にも残りません。

```bash
read -s MICROCMS_API_KEY && export MICROCMS_API_KEY
microcms auth status --json   # apiKeyAvailable: true を再確認
```

3. 読み取り専用でチェックする

```bash
microcms content doctor --profile my-service --json > doctor.json        # 健全性チェック
microcms media unused --profile my-service --json > media-unused.json   # 未参照メディア候補
```

どちらもサービスへ書き込みません。実行後は、2つのファイルが空でなく、先頭付近に `"ok": true` があることを確認してください（失敗時はエラーが stderr に出て、ファイルは空のまま残ります。空のファイルを AI に渡さないでください）。結果の読み方はコマンドごとに違います。`content doctor` は `summary`（errors / warnings / infos）とエンドポイントごとの `checked` / `totalCount`、`media unused` は `scope`（走査範囲と `complete`）、`warnings`、`summary.unknown`（確認できなかった件数）を見ます。確認できなかったものは 0 件ではなく未確認として報告されます。`media unused` は公開中コンテンツだけを走査するため、下書きや microCMS 外からのみ参照されているメディアも候補に残ります。その旨の警告は常に出ますが、想定内のものです。

4. 結果の JSON を AI に渡して運用画面を作らせる

JSON にはコンテンツやメディアの情報が含まれます。AI やチームに渡す前に、共有してよい範囲か確認してください。そのうえで、2つのファイルがあるディレクトリで AI を起動し、例えば次のように頼みます。

```text
カレントディレクトリの doctor.json と media-unused.json を読んで、指摘と
未参照メディア候補を確認できる画面を、単一の HTML ファイルとして作ってください。
- どちらかが空、または ok が false の場合は、画面を作らずその旨を報告してください
- warnings は内容を読んで表示してください。unknown は確認できなかったものとして、0 件と分けて表示してください
- 画面での選択は確認用です。削除や変更は実行しないでください
```

## できること

- **健全性チェック**: 必須フィールドの空、参照切れ、未参照コンテンツなどを読み取り専用で検出（`content doctor`）→ [コンテンツを安全に操作する](https://microcms-blume-lab.vercel.app/content-operations)
- **参照関係を調べる**: 削除前に影響範囲を逆引きし、サービス全体の参照グラフも出せます（`content references` / `content graph` / `schema diagram`）→ [コマンドリファレンス](https://microcms-blume-lab.vercel.app/command-reference)
- **変更前に試算する**: タグ統合の影響件数を書き込まずに確認（`content merge-plan`）。書き込みは検証と `--dry-run` から → [コンテンツを安全に操作する](https://microcms-blume-lab.vercel.app/content-operations)
- **時間の変化を比べる**: ある時点の状態を保存し、後日との差分を報告（`content snapshot` / `content snapshot diff`）→ [コマンドリファレンス](https://microcms-blume-lab.vercel.app/command-reference)
- **未参照メディアを探す**: 公開中コンテンツから参照されていないメディアの候補を一覧（`media unused`。候補の確認用で、削除判断にそのまま使わないでください）→ [コマンドリファレンス](https://microcms-blume-lab.vercel.app/command-reference)
- **スキーマと型を管理する**: スキーマの保存・差分・参照図、TypeScript 型と JSON Schema の生成（`schema` / `types`）→ [スキーマと型を管理する](https://microcms-blume-lab.vercel.app/schema-and-types)
- **公式ドキュメントと仕様を引く**: API キーなしで検索できます（`docs` / `search` / `spec` / `task`）→ [AI・CIから利用する](https://microcms-blume-lab.vercel.app/ai-and-ci)

## コマンド一覧

| グループ | 内容 |
|---|---|
| `content` | 取得・作成・更新・削除、export/import、bulk、managed-json（pull/verify/push）、doctor、references、merge-plan、graph、snapshot |
| `media` | 一覧、アップロード、削除、未参照候補（unused） |
| `api` / `member` | API の一覧・詳細・作成、メンバー取得（マネジメント API） |
| `schema` / `types` | スキーマの保存・差分・参照関係・図、TypeScript 型生成 |
| `validate` | payload の事前検証 |
| `auth` / `config` / `completion` | 認証プロファイル、設定診断、シェル補完 |
| `docs` / `search` / `spec` / `task` | 公式ドキュメントと CLI 仕様の参照、タスク手順（API キー不要） |

全オプションは `microcms <command> --help` で確認できます。機械可読な仕様は `microcms spec --json` です。

## Agent Skill / CI

AI エージェント向けに、リポジトリ内の source から生成される Agent Skill を同梱しています（npm パッケージにも含まれます）。

```bash
npx skills add mrmtsu/mcms-cli --skill mcms-cli
```

CI では `--json` の `.ok` と終了コードで判定してください。成功時は `{"ok": true, "data": {...}, "meta": {...}}`、失敗時は `{"ok": false, "error": {"code": ..., "message": ..., "retryable": ...}, "meta": {...}}` を返します。終了コードは `0` 成功 / `1` 不明なエラー / `2` 入力エラー / `3` 認証エラー / `4` 権限エラー / `5` ネットワーク・タイムアウト / `6` 競合です。詳しくは [AI・CIから利用する](https://microcms-blume-lab.vercel.app/ai-and-ci) を参照してください。

## 認証の落とし穴

- 認証は API キーのみです（OAuth 未対応）。`auth profile add` が保存するのは service domain だけで、API キーは別途 `auth login` で OS キーチェーンへ保存します。
- keychain のない環境では `auth login` がキーを保存できないことがあります。`auth status` の `apiKeyAvailable` を確認し、`false` なら環境変数 `MICROCMS_API_KEY` で渡してください（手順は「まず試す」参照）。
- CI や非対話実行では `MICROCMS_SERVICE_DOMAIN` と `MICROCMS_API_KEY` の環境変数が推奨です。`--api-key` はシェル履歴やプロセス一覧に露出しうるため非推奨です。
- 接続先とキーの取得元は `microcms auth status --json` と `microcms config doctor --json` で確認できます。詳細は [インストールと認証](https://microcms-blume-lab.vercel.app/installation) を参照してください。

## ドキュメント

- [概要](https://microcms-blume-lab.vercel.app/) / [インストールと認証](https://microcms-blume-lab.vercel.app/installation) / [コンテンツを安全に操作する](https://microcms-blume-lab.vercel.app/content-operations)
- [スキーマと型を管理する](https://microcms-blume-lab.vercel.app/schema-and-types) / [AI・CIから利用する](https://microcms-blume-lab.vercel.app/ai-and-ci)
- [コマンドリファレンス](https://microcms-blume-lab.vercel.app/command-reference) / [FAQ・トラブルシューティング](https://microcms-blume-lab.vercel.app/faq)

## FAQ・免責

- 命名: `mcms-cli` はリポジトリ名とローカル識別子、`@mrmtsu/mcms-cli` は npm パッケージ名、実行コマンドは `microcms` です。
- 型生成が主目的の場合は、[wato787/microcms-cli](https://github.com/wato787/microcms-cli) も比較してください。複雑なリレーションやリピーターを含む型生成に優れています。
- 本ソフトウェアは MIT License の下で「現状有姿（as is）」で提供され、いかなる保証もありません。本番利用前にご自身の環境で検証し、必要なバックアップを取得してください。API キーの管理と本 CLI で実行した操作の責任は利用者にあります。

## 開発

```bash
npm install
npm run check:ci   # skill:check、lint、format、typecheck、test、build
```

- [Contributing](./CONTRIBUTING.md) / [Security](./SECURITY.md) / [Changelog](./CHANGELOG.md) / [License](./LICENSE)
