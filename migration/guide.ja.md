# Rust 版への移行

[English](./guide.md) · 日本語

`0.13.0-rc.1` はローカルで検証しているリリース候補です。GitHub Releases と npm への公開、
署名、来歴証明の検証は未実施です。以下の手順ではローカルの配布物を使います。ソースからの
ビルドは [README](../README.ja.md)、npm での導入は [npm と npx](./npm.md) を参照してください。

## 配布物を選ぶ

現在の実行ファイルのパスを `command -v microcms`、PowerShell では `Get-Command microcms` で
記録します。検証中は旧版を残し、新しい実行ファイルを絶対パスで指定すると切り替えが簡単です。

| 環境 | ターゲット | 移行時のローカル検証 |
| --- | --- | --- |
| macOS Apple シリコン | `aarch64-apple-darwin` | 手元で実行済み |
| macOS Intel | `x86_64-apple-darwin` | Apple シリコン上の Rosetta で実行済み |
| Linux x64 | `x86_64-unknown-linux-gnu` | Debian 12 と Ubuntu 22.04 のコンテナでエミュレーション実行済み |
| Linux arm64 | `aarch64-unknown-linux-gnu` | Debian 12 と Ubuntu 22.04 のコンテナで実行済み |
| Windows x64 | `x86_64-pc-windows-msvc` | クロス環境で cargo check と Clippy を実施 |

各環境での実行ファイルと npm の検証状況は
[Native CI](https://github.com/mrmtsu/mcms-cli/actions/workflows/ci.yml) で対象コミットの実行結果を確認してください。

Linux は [Ubuntu 22.04 の glibc 2.35](https://packages.ubuntu.com/jammy/libc6) をビルド環境として想定しています。古い libc と musl は
未検証です。アーカイブには単一の実行ファイル、`LICENSE`、`THIRD_PARTY.md`、
`THIRD_PARTY.txt`、ビルド元コミットの `SOURCE` が入ります。実行時は OS のライブラリと
資格情報ストアを利用します。Node.js は不要です。

## ローカルアーカイブを検証して起動する

アーカイブと同名の `.sha256` と `.json` を同じディレクトリに置きます。信頼できるチェックアウトの
コミットとマニフェストの `sourceSha` を照合します。SHA-256 でファイルの変更を検出できます。
来歴証明の公開後は展開前に、アーカイブと付属ファイル 2 件をそれぞれ
[`gh attestation verify FILE --repo mrmtsu/mcms-cli --source-digest COMMIT`](https://cli.github.com/manual/gh_attestation_verify)
で検証します。`COMMIT` は信頼できるコミットの完全な SHA に置き換えます。

bash または zsh でアーカイブのあるディレクトリに移り、`target` を上表の値に置き換えます。
Linux で `shasum` がなければ `shasum -a 256` を `sha256sum` に置き換えます。
ハッシュとファイル名を一緒に照合し、検証が失敗したらそこで止めます。

```bash
target=aarch64-apple-darwin
archive="microcms-0.13.0-rc.1-$target.tar.gz"
shasum -a 256 "$archive" | cmp - "$archive.sha256" &&
cat "$archive.json" &&
candidate=$(mktemp -d) &&
tar -xzf "$archive" -C "$candidate" &&
cat "$candidate/SOURCE" &&
shasum -a 256 "$candidate/microcms"
```

`SOURCE` とマニフェストの `sourceSha`、実行ファイルのハッシュと `executableSha256` を照合します。
一致したら専用の場所にインストールして、現在のシェルだけ PATH を切り替えます。

```bash
bin="$HOME/.local/opt/mcms-cli/0.13.0-rc.1/bin"
mkdir -p "$bin"
install -m 755 "$candidate/microcms" "$bin/microcms"
export PATH="$bin:$PATH"
microcms --version
microcms spec --json
```

PowerShell ではアーカイブのあるディレクトリで次のように実行します。

```powershell
$file = 'microcms-0.13.0-rc.1-x86_64-pc-windows-msvc.zip'
$manifest = Get-Content "$file.json" -Raw | ConvertFrom-Json
$expected = (Get-Content "$file.sha256" -Raw).TrimEnd()
$actual = (Get-FileHash $file -Algorithm SHA256).Hash
if ("$actual  $file" -ne $expected -or $actual -ne $manifest.sha256) { throw 'Archive mismatch' }
$bin = Join-Path $env:LOCALAPPDATA 'mcms-cli\0.13.0-rc.1'
Expand-Archive $file -DestinationPath $bin
if ((Get-Content "$bin\SOURCE") -ne $manifest.sourceSha) { throw 'Source mismatch' }
if ((Get-FileHash "$bin\microcms.exe" -Algorithm SHA256).Hash -ne $manifest.executableSha256) { throw 'Binary mismatch' }
$env:Path = "$bin;$env:Path"
microcms --version
microcms spec --json
```

終了コード `0`、`ok: true`、`data.version` が `0.13.0-rc.1` であることを確認します。
JSON の `meta.version` は `0.x` のままです。PATH の恒久的な変更は次の確認後に行います。
再配布の際はライセンスと帰属表示も一緒に保管してください。

## プロファイルと補完を引き継ぐ

```bash
microcms auth profile list --json
microcms auth status --json
microcms config doctor --json
```

サービスドメイン、プロファイル、API キーの取得元を確認します。設定ファイルは
`MICROCMS_CLI_CONFIG_HOME`、`XDG_CONFIG_HOME`、`~/.config` の順で決まるディレクトリ配下の
`mcms-cli/config.json` です。プロファイルは `--profile`、`MICROCMS_PROFILE`、
`defaultProfile` の順で選びます。明示したドメインまたは環境変数の値がプロファイルより
優先されます。オプション、標準入力、対話入力または環境変数で渡したキーは保存済みキーよりも優先されます。

資格情報のサービス名は `mcms-cli`、アカウント名は `profile:<name>` と `service:<domain>` です。
macOS は `/usr/bin/security`、Linux は `secret-tool` とロック解除済みの Secret Service、
Windows は資格情報マネージャーを利用します。新旧版の相互読み取りは隔離した代替環境で確認しました。
Linux arm64 では一時的な GNOME Keyring 上で実際の keytar 7.9.0 と両形式のアカウントを
相互に読み書きしました。macOS キーチェーンと Windows 資格情報マネージャーとの相互運用は
未確認です。[検証結果](results.md) に詳細を記載しています。
`apiKeyAvailable` が `false` なら選択したアカウントと OS の権限を確認します。
必要に応じて `--api-key-stdin` を使うか、シークレット管理から `MICROCMS_API_KEY` を渡します。
設定ファイル、シェル履歴、ログにはキーを残さないでください。
`auth login` を再実行すると保存済みのキーを上書きすることがあります。HOME や設定ディレクトリを
変更するだけでは [OS の資格情報ストア](../SECURITY.md#protect-credentials-and-writes) を隔離できません。

既存の補完は引き続き `microcms` を呼びます。手動変更を退避してから
`microcms completion install zsh --json` で更新し、`data.reloadHint` に従ってください。
`bash` と `fish` も指定できます。`microcms completion uninstall --json` は 3 シェル分の
対象ファイルを削除します。Agent Skill はリポジトリと npm パッケージの
`skills/mcms-cli/` にあります。`references/` を含むディレクトリ全体をコピーします。

## 文書キャッシュ

`spec`、タスク、`docs list --source local`、ローカル検索は内蔵データを使います。
固定索引の一覧には 85 件があり、加えて階層下の 1 ファイルを正確なパス指定で取得できます。
文書本文には別途キャッシュが必要です。外部コマンドを設定していない状態で初回だけオンラインで
取得し、続けてオフラインで読めることを確認します。

```bash
microcms docs get --category manual --file 'はじめに.md' --json
microcms docs get --source local --category manual --file 'はじめに.md' --json
```

`microcms-document-mcp-server` 0.2.5 の配布アーカイブを [固定した SHA-512](../assets/documents.json)
で検証してから文書を読みます。アーカイブ内のプログラムは実行しません。
オフライン環境へ事前配置する場合、`MICROCMS_CLI_CONFIG_HOME`、`XDG_CACHE_HOME`、`~/.cache`
の順に決まる保存先へ `mcms-cli/documents-0.2.5.tgz` をコピーします。キャッシュのない状態での
オフライン本文取得は失敗します。ハッシュが一致しない場合は対象ファイルを隔離し、再取得してください。
互換性のため `sourceResolved` には `mcp` が入る場合があります。`MICROCMS_DOC_MCP_COMMAND` を
明示すると `--source auto` または `mcp` で外部プロセスを起動できます。
`--source local` では起動しません。

## 書き込みと旧版への戻し方

managed JSON、スナップショット、プロファイルを変換せずに利用できます。managed JSON の変更は
`--execute` を付けずに事前確認します。エンドポイントとディレクトリは自分の環境に合わせてください。

```bash
microcms content verify notes --dir ./managed --json
microcms content push notes --dir ./managed --json
```

全件を対象とするときは絞り込みを省きます。`--id`、`--ids`、`--endpoints` に空の値は指定できません。
全件取得で、手元に残っている管理済みレコードを取得できないと、その API の上書き前に停止します。
`content sync-status` で状態を調べ、別のディレクトリに取得して照合してください。
複数 API を取得した場合、先に処理した API のファイルは更新されている場合があります。

`data.hasFailures` と `data.endpoints` の各レコードの操作を確認します。シンボリックリンクや
`_manifest.json` の不整合で止まった場合はファイルを調べて正常な状態に戻してください。
マニフェストを削除すると、更新が新規作成に変わる場合があります。計画を確認してから
`--execute` を付けます。その他の API 書き込みは `--dry-run` で事前検証します。

終了コード、`.ok`、対象、変更内容を確認します。応答が途切れても書き込みが届いている可能性があります。
結果不明や部分成功の場合は `error.nextAction`、`error.details.importProgress`、
`error.details.landedOperation` または bulk の個別結果を確認します。managed JSON の push では
`data.execution.results` の各レコードのエラーを確認します。対象を読み戻してから
再実行の要否を判断してください。旧版へ戻した後も結果不明の書き込みは自動再送しません。

元の PATH で新しいシェルを開くか、記録したパスで旧版を直接呼び出します。公開済み TypeScript 版の
再導入には対応する修正済み Node.js と `npm install -g @mrmtsu/mcms-cli@0.12.0` を使用します。
版、`auth status --json`、読み取り専用操作を確認します。Skill と補完を更新した場合は
旧版も戻してください。設定の変換や削除は不要です。
