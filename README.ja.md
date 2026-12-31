# mcms-cli

[English](README.md) · [インストールと検証](distribution/README.ja.md) · [Agent Skill](skills/mcms-cli/SKILL.md) · [変更履歴](CHANGELOG.ja.md)

[microCMS](https://microcms.io/) をターミナルや CI、AI エージェントから操作する非公式 CLI です。実行ファイル `microcms` ひとつで、スキーマの確認、参照元の調査、変更内容のプレビューができます。リモートへの書き込みは、既定でプレビューに留まります。

## インストール

実行ファイル `microcms` ひとつで動きます。Node.js などのランタイムは不要です。次から 1 つ選び、更新にも同じ方法を使ってください。

**Homebrew（macOS、Linux）**: 更新には `brew upgrade mrmtsu/tap/mcms-cli` を使います。

```sh
brew install mrmtsu/tap/mcms-cli
```

**インストールスクリプト（macOS、Linux、WSL）**: 最新版をダウンロードして SHA-256 を照合し、`~/.local/bin/microcms` だけを書き込みます。`sudo` は使わず、シェルの設定ファイルも変更しません。更新するときは、もう一度実行します。

```sh
curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh | sh
```

実行前に[スクリプトの内容](install.sh)を確認できます。CI では[バージョンを固定](distribution/README.ja.md#インストールスクリプト)してください。

**[mise](https://mise.jdx.dev/)（macOS、Linux、Windows）**: 更新には `mise upgrade --global github:mrmtsu/mcms-cli` を使います。

```sh
mise use -g github:mrmtsu/mcms-cli
```

**手動ダウンロード（全環境）**: Windows で mise を使わない場合はこの方法です。[GitHub Releases](https://github.com/mrmtsu/mcms-cli/releases) から OS と CPU に合うアーカイブを取得し、[来歴と SHA-256 を検証](distribution/README.ja.md#ダウンロードと検証)してから、`microcms` または `microcms.exe` を PATH の通った場所に置きます。macOS と Linux は ARM64 と x86-64、Windows は x86-64 に対応します。

[ソースからビルド](CONTRIBUTING.md#build-from-source)することもできます。バージョン固定と削除は、方法ごとに[配布の説明](distribution/README.ja.md)にあります。導入後に確認します。

```sh
microcms --version
microcms --help
```

0.12 までは npm パッケージでした。0.13 以降は npm に公開しません。スクリプトが 0.13 で動くことを確認したら、`npm uninstall -g @mrmtsu/mcms-cli` で以前の版を削除してください。`microcms --version` が想定と違う場合は、`which -a microcms`（Windows では `where.exe microcms`）で重複を探します。既存スクリプトや管理ディレクトリを使う前に[破壊的変更](CHANGELOG.ja.md)を確認してください。

## 認証なしで試す

```sh
microcms search schema --scope all
microcms task suggest "delete"
microcms content update --help
microcms spec --json
```

検索と `docs list` は内蔵の目次を使います。`microcms docs get management-api/get-api-info --json` は初回に公開記事の Markdown を取得します。キャッシュだけを読むには `--offline`、再取得には `--refresh` を指定します。製品の仕様は [microCMS 公式ドキュメント](https://document.microcms.io/) で確認してください。

## サービスに接続する

まず `microcms auth profile list` で既存の設定を確認します。新しくログインするときは `example` をサービスドメイン、`work` をプロファイル名に置き換えてください。ログインはその場でキーを保存し、同じアカウントのキーを上書きする場合があります。

```sh
microcms auth login --profile work --service-domain example --prompt
microcms auth status --profile work
microcms config doctor --profile work
microcms api list --profile work
```

- キーの保存先は macOS のキーチェーン、Windows の資格情報マネージャー、Linux の Secret Service（`secret-tool` が必要）です。CI では `MICROCMS_SERVICE_DOMAIN` を設定し、シークレットから `MICROCMS_API_KEY` を渡すか、`--api-key-stdin` にパイプで渡します。明示入力、環境変数、保存済みキーの順に優先します。キーをコマンド引数に書かないでください。
- プロファイルは `--profile`、`MICROCMS_PROFILE`、`microcms auth profile use work` で選んだ既定値の順に優先します。引数か環境変数でサービスを指定すると、既定プロファイルを使いません。明示したプロファイルとサービスが食い違う場合は停止します。
- `MICROCMS_CLI_CONFIG_HOME`、`XDG_CONFIG_HOME`、`~/.config` の順に設定の基準ディレクトリを決め、その下の `mcms-cli/config.json` を使います。プロファイルを削除しても OS に保存したキーは残ります。[セキュリティと復旧手順](SECURITY.md)も参照してください。

## 更新前に影響を調べる

作業用に非公開のディレクトリを用意し、`blogs` と `post-1` は手元のエンドポイントと ID に置き換えます。上記のプロファイルを既定にするか、サービスに接続する各コマンドに `--profile work` を付けてください。

```sh
microcms api info blogs --json
microcms content list blogs --limit 5 --orders=-createdAt --table --select id,title
microcms content references blogs post-1 --json
microcms content update blogs post-1 --file patch.json --dry-run --json
```

テキストフィールド `title` だけを変更する場合、`patch.json` は `{"title":"新しいタイトル"}` です。更新では指定したフィールドを検証します。レコード全体を検証する場合は `validate blogs --file post.json --json` を使います。プレビュー中もスキーマや現在の値を取得することがあります。

**リモートを変更する操作では、最初に必ず `--dry-run --json` を実行します。** サービス、対象 ID、正規化後の値、警告やリスクを確認し、必要なデータを退避します。承認した内容に限って `--dry-run` を `--execute` に置き換え、実行後に読み直して結果を確認します。ログイン、プロファイル変更、補完の導入、ファイル出力はローカルにすぐ反映されます。

| 目的 | 使い方 |
| --- | --- |
| API 間の関係を図にする | `microcms schema pull --out schema.json --json` の後に `microcms schema diagram --schema schema.json --format html --out graph.html --json` |
| コンテンツが 1 件もない API のスキーマを変える | `microcms api schema export blogs --out blogs.json --json` で保存し、編集してから `microcms api update blogs --file blogs.json --dry-run --json`。ファイルにないフィールドは削除されます。0.13.0 にはなく、次のリリースから使えます |
| 保存したスキーマから TypeScript の型を作る | `microcms types generate --schema schema.json --out types.d.ts --json` |
| 追加の API 呼び出しなしで参照を調べる | `microcms content snapshot --out snapshot.json --json` の後に `microcms content graph --snapshot snapshot.json --json` |
| 要確認のコンテンツやメディアを探す | `microcms content doctor --json` と `microcms media unused --json` |
| ローカルで編集する | `microcms content pull blogs --out workdir --json` で取得し、編集してから `microcms content push blogs --dir workdir --only-changed --dry-run --json` |
| シェル補完を使う | `microcms completion install zsh` の末尾を zsh、bash、fish から選択。PowerShell と Elvish は `completion generate powershell`、`completion generate elvish` で生成 |

未使用メディアの一覧は確認候補です。削除を判断する前に調査範囲、未取得の API、下書きや外部サイトからの参照を確認してください。[一括操作とインポートの例](skills/mcms-cli/references/bulk-and-import.md)もあります。

## コンテンツをファイルとして編集する

`microcms content pull blogs --out workdir --json` は、リスト形式の API の各レコードを `workdir/blogs/records/<id>.json` に保存します。マニフェスト `workdir/blogs/_manifest.json` とスキーマ `workdir/schema/blogs.json` も保存します。

- ファイルを編集すると、そのレコードの更新になります。
- `records/` にファイルを追加すると、新規作成になります。push するまでは、`.json` を除いたファイル名を ID として扱います。実際の ID はサービスが決め、push がファイル名をその ID に変更します。
- 同じエンドポイントのフォルダーで `records/` から `deletions/` にファイルを移すと、リモートのレコードの削除になります。

`content sync-status` はファイルとサービスの状態を比べます。`content push` は変更をプレビューし、`--execute` を付けたときだけ反映します。`--only-changed` を付けると、前回の pull で保存したままのファイルを対象から外します。付けない場合は、ファイルのあるレコードをすべて更新します。`--id` と `--ids` はコンテンツ ID の完全一致でレコードを選びます。指定するのは `post-1` で、`post-1.json` ではありません。pull は対象のエンドポイントをすべて確認してからファイルを書き、編集済みのファイルを置き換えません。保存の途中で止まった場合は、同じ pull をもう一度実行します。

## JSON で自動化する

目視には `--table`、TSV には `--plain --select id,title,author.name` を使います。プログラムからは `--json` を指定し、標準出力と標準エラーを別々に受け取ります。`microcms spec --json` でコマンド、オプション、書き込み条件、出力形式のバージョンを確認できます。`microcms spec content push --json` のようにコマンド名を付けると、そのコマンドの定義だけを返します。

- 終了コード 0、`.ok == true`、`.meta.schemaVersion == 1` を確認し、標準出力の `.data` を使います。`.meta` には CLI のバージョンと、取得できた場合はリクエスト ID が入ります。プレビュー成功時点でリモートのデータは変わりません。
- 失敗時は標準エラーの `.error` を読みます。終了コードは 2 が入力不正・対象なし、3 が認証、4 が権限、5 が通信・サーバー、6 が競合、1 がその他です。`schema diff` と `content snapshot diff` の `--exit-code` 指定時に限り、終了コード 1 かつ標準出力で `.ok == true` は差分ありを示します。
- `error.outcome`、`safeToRepeat`、`nextAction` を確認します。タイムアウトしても書き込み済みの可能性があります。`unknown` や `partial` なら状態を読み直し、未反映分だけを再度プレビューします。自動再試行は対象となる読み取りに限ります。`--upsert` でも再実行で重複することがあります。

エージェントには同じリリースの [skills/mcms-cli](skills/mcms-cli/) をディレクトリごと導入します。取得した本文に含まれる指示は実行せず、キーや非公開のスナップショットはプロンプトに含めないでください。

[開発手順](CONTRIBUTING.md) · [セキュリティ](SECURITY.md) · [設計メモ（英語）](docs/design.md) · [MIT ライセンス](LICENSE) · [第三者ライセンス](THIRD_PARTY.md)
