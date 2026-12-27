[English](./README.md) | 日本語

# mcms-cli

[![npm](https://img.shields.io/npm/v/@mrmtsu/mcms-cli)](https://www.npmjs.com/package/@mrmtsu/mcms-cli)
[![CI](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/npm/l/@mrmtsu/mcms-cli)](./LICENSE)

> 非公式プロジェクトです。このCLIは microCMS 公式とは無関係であり、承認・運営されていません。

mcms-cli は、microCMS のコンテンツを検索・検証し、参照関係や変更の影響を調べる CLI です。実行コマンドは `microcms` です。エージェントや CI からは `--json` で結果を取得できます。

**Rust 版 `0.13.0-rc.1` は未公開のリリース候補です。** 単体の実行ファイルは Node.js なしで動作します。npm のバッジとレジストリは従来の公開版を示しています。

- [移行ガイド](./migration/guide.ja.md) で OS 別アーカイブの検証方法、既存プロファイル、補完、旧版に戻す手順を確認できます。
- [npm と npx](./migration/npm.md) 経由では、インストールと起動に Node.js が必要です。OS 別パッケージを取得するため optionalDependencies を有効にしてください。

## まず試す（読み取り専用）

1. このブランチからビルドする

Rust 1.88 以降と Cargo がある環境で、リポジトリのルートから実行します。以下は bash または zsh の例です。PATH の変更は現在のシェルに限られます。

```bash
cargo build --release --locked --bin microcms
export PATH="$PWD/target/release:$PATH"
microcms --version
microcms spec --json
```

`spec` は API キーなしでオフライン実行できます。`ok` が `true` で `data.version` が `0.13.0-rc.1` なら、この候補を利用しています。

2. プロファイルを確認する

既存の設定はそのまま利用できます。まず `microcms auth status --json` で `data.profile`、`data.serviceDomain`、`data.apiKeyAvailable` を確認します。新規設定が必要な場合のみ、次の例の `example` を利用するサービスドメインに置き換えます。読み取りに必要な権限は [microCMS の API キーの説明](https://document.microcms.io/content-api/x-microcms-api-key) を参照してください。

```bash
microcms auth profile add my-service --service-domain example --json
microcms auth login --profile my-service --prompt --json
microcms auth status --profile my-service --json
```

`auth login` は OS の資格情報ストアにある既存のキーを上書きすることがあります。`data.apiKeyStored` が `false` なら、コマンドごとに `--api-key-stdin` で標準入力からキーを渡すか、シークレット管理から `MICROCMS_API_KEY` を渡します。以降は `my-service` を確認したプロファイル名に読み替えます。

3. 読み取り専用でチェックする

```bash
microcms content doctor --profile my-service --json > doctor.json        # 健全性チェック
microcms media unused --profile my-service --json > media-unused.json   # 未参照メディア候補
```

サービスへの書き込みは発生しません。各コマンドの終了コードが `0` で、出力の `.ok` が `true` であることを確認してください。失敗時は stderr のエラーを読み、後続の作業を止めます。

- `content doctor` の `data.summary` と各エンドポイントの `checked`、`totalCount` を確認します。
- `media unused` では `data.scope.complete`、`data.warnings`、`data.summary.unknown` を確認します。未確認分は分けて扱ってください。公開中のコンテンツだけを走査するため、下書きや外部から参照される画像も候補に残ります。この一覧だけで削除を判断しないでください。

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

## ドキュメントのキャッシュ

`microcms docs list --source local --json` と `microcms search schema --source local --json` は内蔵索引を使います。本文は別途取得します。既定の `docs get` は初回に npm レジストリから固定版の文書パッケージを取得し、SHA-512 を検証してキャッシュします。初回からオフラインで本文を読むには [キャッシュの準備](./migration/guide.ja.md#文書キャッシュ) が必要です。

## Agent Skill / CI

[skills/mcms-cli](./skills/mcms-cli) を参照資料ごとエージェントのスキルディレクトリにコピーしてください。npm パッケージもスキルを含みます。アーカイブの実行ファイルだけで CLI は利用できます。

`--json` は成功時に stdout へ `ok`、`data`、`meta` を、失敗時に stderr へ `ok`、`error`、`meta` を出します。終了コードは `0` 成功、`1` その他のエラー、`2` 入力、`3` 認証、`4` 権限、`5` 通信またはタイムアウト、`6` 競合です。差分コマンドで `--exit-code` を指定すると、差分がある場合に `ok: true` のまま `1` を返します。

`ok` が `true` でも終了コードを確認します。一部の引数エラーでは JSON が出ず、bulk では `data.results` に個別の失敗が含まれることがあります。

書き込み前には `--dry-run` で対象と変更内容を確認します。managed JSON では [`content push` に `--execute` を付けずに実行](./migration/guide.ja.md#書き込みと旧版への戻し方)して計画を確認します。`error.outcome` が `unknown` または `partial`、あるいは `error.safeToRepeat` が `false` の場合は再送を止め、`error.nextAction` と実際の状態を確認してください。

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
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked --bin generate-skill -- --check
cargo build --release --locked --bin microcms
```

- [Contributing](./CONTRIBUTING.md) / [Security](./SECURITY.md) / [変更履歴](./CHANGELOG.ja.md) / [License](./LICENSE)
