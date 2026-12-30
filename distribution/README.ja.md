# ネイティブ版の配布

[English](README.md) · [プロジェクトの README](../README.ja.md)

正式な配布先は [GitHub Releases](https://github.com/mrmtsu/mcms-cli/releases) です。
ネイティブ版のアーカイブは 0.13.0 から配布しています。
実行に必要なファイルは `microcms`（Windows では `microcms.exe`）だけです。

| 方法 | OS | 検証 | 更新 | Agent Skill |
| --- | --- | --- | --- | --- |
| [Homebrew](#homebrew) | macOS、Linux | SHA-256 | `brew upgrade` | `share/mcms-cli` の下 |
| [インストールスクリプト](#インストールスクリプト) | macOS、Linux、WSL | SHA-256 | 再実行 | 導入しない |
| [mise](#mise) | macOS、Linux、Windows | mise が実施 | `mise upgrade` | 実行ファイルと同じ場所 |
| [手動](#ダウンロードと検証) | すべて | アテステーションと SHA-256 | 手順を繰り返す | アーカイブに同梱 |

## インストールスクリプト

[install.sh](../install.sh) の実行には `curl`、`tar` と、`sha256sum` または `shasum` が必要です。

```sh
curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh | sh
```

オプションは `sh -s --` の後に指定します。CI ではバージョンを固定し、PATH の通った
ディレクトリを指定してください。

```sh
curl -fsSL https://raw.githubusercontent.com/mrmtsu/mcms-cli/main/install.sh |
  sh -s -- --version 0.13.0 --bin-dir "$HOME/.local/bin"
```

リリースの `SHA256SUMS` を読み、アーカイブを 1 つ取得して SHA-256 を照合します。
展開した `microcms --version` が動くことを確かめてから以前のファイルを置き換えるため、
失敗しても以前のファイルは変わりません。配置先がシンボリックリンクの場合は、
別のツールが管理している可能性があるため中止します。`PATH` から新しいファイルが
起動しない場合は、その旨を表示します。更新は再実行、アンインストールは
`~/.local/bin/microcms` の削除です。

アーカイブとチェックサムの取得元は同じリリースなので、検出できるのは破損で、
リポジトリの侵害は検出できません。配布元まで確かめる場合は、次のアテステーションの
手順を使ってください。Skill とライセンス文書は導入しません。どちらもアーカイブにあります。

## ダウンロードと検証

ファイル名は `mcms-cli-<version>-<target>.<拡張子>`、タグ名は先頭に `v` を付けた形式です。
各アーカイブには `.sha256` と `.json` が付属します。JSON にはコミット、コンパイラ、
ロックファイルと実行ファイルのハッシュ、サイズ、再ビルド結果を記録します。

| OS | CPU | ターゲット | 拡張子 |
| --- | --- | --- | --- |
| macOS | Apple Silicon | `aarch64-apple-darwin` | `tar.gz` |
| macOS | Intel | `x86_64-apple-darwin` | `tar.gz` |
| Linux | ARM64 | `aarch64-unknown-linux-musl` | `tar.gz` |
| Linux | x86-64 | `x86_64-unknown-linux-musl` | `tar.gz` |
| Windows | x86-64 | `x86_64-pc-windows-msvc` | `zip` |

macOS と Linux では `uname -sm` で環境を確認して `target` を選びます。
以下は認証済みの [GitHub CLI](https://cli.github.com/manual/gh_attestation_verify) で
最新安定版を取得する例です。空のディレクトリで実行してください。プレリリースや
特定の版を選ぶ場合は `tag` に対象タグを直接指定します。
検証が失敗したら中断してください。チェックサムで破損を、アテステーションで
配布元リポジトリ、ワークフロー、タグと配布ファイルの対応を確認します。

```sh
set -eu
target=aarch64-apple-darwin
repo=mrmtsu/mcms-cli
tag=$(gh release view --repo "$repo" --json tagName --jq .tagName)
file="mcms-cli-${tag#v}-$target.tar.gz"
gh release download "$tag" --repo "$repo" -p "$file" -p "$file.sha256"
gh attestation verify "$file" --repo "$repo" --source-ref "refs/tags/$tag" \
  --signer-workflow "$repo/.github/workflows/release.yml"
shasum -a 256 "$file" | cmp - "$file.sha256"
tar -xzf "$file"
mkdir -p "$HOME/.local/bin"
install -m 755 microcms "$HOME/.local/bin/microcms"
"$HOME/.local/bin/microcms" --version
```

Linux では `shasum -a 256` を `sha256sum` に置き換えられます。
`~/.local/bin` に `PATH` を通してください。更新時は別の空ディレクトリで手順を繰り返し、
自分で配置した実行ファイルだけを上書きします。アンインストール時は
`~/.local/bin/microcms` を削除してください。

Windows では同じタグから ZIP と `.sha256` を取得します。ダウンロード先で PowerShell を開き、
例のバージョンを実際の値に置き換えてから検証と展開を行います。

```powershell
& {
  $ErrorActionPreference = "Stop"
  $version = "0.13.0"
  $file = "mcms-cli-$version-x86_64-pc-windows-msvc.zip"
  gh attestation verify $file --repo mrmtsu/mcms-cli --source-ref "refs/tags/v$version" --signer-workflow mrmtsu/mcms-cli/.github/workflows/release.yml
  if ($LASTEXITCODE -ne 0) { throw "Attestation verification failed" }
  $sha = (Get-FileHash -Algorithm SHA256 $file).Hash
  if ((Get-Content -Raw "$file.sha256").Trim() -ne "$sha  $file") { throw "Checksum mismatch" }
  $out = New-Item -Path ("verified-" + [guid]::NewGuid()) -ItemType Directory
  Expand-Archive -LiteralPath $file -DestinationPath $out.FullName -ErrorAction Stop
  & (Join-Path $out.FullName "microcms.exe") --version
  if ($LASTEXITCODE -ne 0) { throw "Executable check failed" }
  $out.FullName
}
```

検証した実行ファイルをユーザーの `PATH` に含まれるディレクトリへコピーします。
更新時はそのファイルを差し替え、アンインストール時は削除します。
全環境で `SOURCE`、ライセンス、任意で利用できる `skills/mcms-cli/` が付属します。
`SKILL.md` と参照ファイルはまとめて配置してください。
実行ファイルを削除してもプロファイルや認証情報は残ります。

## mise

[mise](https://mise.jdx.dev/dev-tools/backends/github.html) を有効にしてリポジトリ名を
指定します。バージョンを省略する場合は対応ファイルを含む安定版の公開が必要です。

```sh
mise use -g github:mrmtsu/mcms-cli
mise which microcms
microcms --version
mise upgrade --global github:mrmtsu/mcms-cli
mise unuse -g github:mrmtsu/mcms-cli
```

末尾の2行はそれぞれグローバル設定の更新と解除です。版を固定するには
`mise use -g github:mrmtsu/mcms-cli@<version>` の `<version>` を先頭の `v` を除いた
バージョンに置き換えます。固定した版の更新時は改めて版を指定します。
プロジェクト側の設定が優先される場合があります。Skill はインストールされた
実行ファイルと同じディレクトリの `skills/mcms-cli/` にあります。

## Homebrew

```sh
brew install mrmtsu/tap/mcms-cli
brew upgrade mrmtsu/tap/mcms-cli
brew uninstall mrmtsu/tap/mcms-cli
```

省略せずに指定してください。Homebrew 6 以降では、
[この Formula だけが信頼され](https://docs.brew.sh/Tap-Trust)、
[Tap](https://github.com/mrmtsu/homebrew-tap) 全体は信頼されません。
Tap で配布するのは最新の安定版だけです。
Formula は同じリリースの実行ファイルを使い、Skill を
`$(brew --prefix mcms-cli)/share/mcms-cli/skills/mcms-cli/` に配置します。
このリポジトリに Tap 用の認証情報を登録する必要はありません。

## メンテナー向けの検証手順

- Python 3.11 以上で `python3 -B scripts/test_archive.py` を実行します。両アーカイブ形式、
  改ざんの拒否、配布一覧、Homebrew の4つの URL、`install.sh` をオフラインで検査します。
  `install.sh` のテストは `scripts/test_install.py` にあり、ループバック上の模擬サーバーを使います。
  任意で macOS または Linux から `python3 -B scripts/test_mise.py` を実行すると、
  一時 HOME とループバック上の模擬サーバーで手元の mise を検証できます。
  導入・更新・削除のほか、glibc と musl の Linux を含む7環境で `mise lock` が選ぶ
  URL とチェックサムを確認します。mise 2026.11.4 で検証済みです。
- 未コミットの変更がない状態で `cargo fetch --locked` と
  `rustup component add rust-docs` を実行します。Ubuntu は `musl-tools` と `binutils`
  を導入し、`rustup target add "$(uname -m)-unknown-linux-musl"` も実行します。
  各環境で `python3 scripts/archive.py --rebuild` を実行して `artifacts/` を確認します。
  独立した2つのディレクトリでビルドし、パスとアーカイブのメタデータを正規化します。
  展開した実行ファイルは空の `PATH` と隔離した認証環境でテストします。
  再現性の検証範囲は同一ランナー・ツールチェーン内です。リンカー、SDK、コンパイラの
  バージョンが異なるとバイト列が変わる場合があります。
- **Native archives** の **publish** をオフにしたまま実行すれば、公開せずに全環境を
  検証できます。読み取り専用のジョブで5種類のアーカイブと内容物、コミット、
  付属ファイル、ロックファイル、実行ファイルのハッシュ、再ビルドの一致を確認します。
  手元でまとめて検証する場合は5組各3ファイルを空のディレクトリに配置して
  `python3 -B scripts/release.py --artifacts DIR --require-rebuild` を実行します。
- 公開時は既存の `v<package.version>` タグに同じワークフローを指定し、**publish** と
  保護された `releases` 環境を使用します。書き込み権限を持つ公開ジョブだけが
  タグと検証済み一覧のハッシュを再照合し、全配布ファイルにアテステーションを発行して
  検証します。公開物には `SHA256SUMS` を含みます。タグにハイフンがある版はプレリリースです。
- 安定版では同じ実行の `release-index` を取得します。`SHA256SUMS` とアテステーションを
  検証した公開物の一覧を照合し、`Formula/mcms-cli.rb` 内の URL と SHA-256 を4組とも
  確認した上で Tap に提出します。Tap 側で `brew audit --strict mrmtsu/tap/mcms-cli`、
  インストール、`brew test mrmtsu/tap/mcms-cli` を行います。
  信頼していない Formula は監査できないため、先にインストールします。
  このワークフローから Tap の作成や書き込みは行いません。
- 公開後に `install.sh` を1回実行し、新しいバージョンが表示されることを確認します。

## 設計上の判断

[ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/.github/workflows/release.yml) と
[fd](https://github.com/sharkdp/fd/blob/master/.github/workflows/CICD.yml) を参考に、
ターゲットごとのアーカイブにまとめました。ファイル名にリポジトリ名とターゲットを
含めると [mise の判定処理](https://github.com/jdx/mise/blob/main/src/backend/asset_matcher.rs)
が OS と CPU を識別でき、実行コマンドは `microcms` を保てます。
5環境のビルドと1つの [Formula](https://docs.brew.sh/Formula-Cookbook) に絞り、
[配布フレームワーク](https://github.com/axodotdev/cargo-dist/blob/main/book/src/installers/homebrew.md)
の追加による作業の重複を避けています。

以前は独自インストーラーも見送っていました。mise を使わない人に 1 行で入れる方法が
なかったため、インストールスクリプトを追加しました。バージョンやチェックサムを
持たないので、リリースごとの変更は不要です。
[just](https://github.com/casey/just#pre-built-binaries)、
[zoxide](https://github.com/ajeetdsouza/zoxide#installation)、
[uv](https://docs.astral.sh/uv/getting-started/installation/) も、パッケージマネージャーと
並べてスクリプトを案内しています。GitHub API には回数制限があり、just の README も
注意を促しているため、リリースのファイルだけを使います。次の方法は今は採用していません。

- Scoop と winget はバージョンごとにマニフェストが必要で、
  [winget](https://learn.microsoft.com/windows/package-manager/package/repository) は毎回審査があります。
- PowerShell のインストーラーは、`PATH` の設定も扱う 2 本目のスクリプトになります。
- `homebrew/core` は、作者自身の申請では
  [スター 225、フォーク 90、ウォッチ 90 のいずれか](https://docs.brew.sh/Package-Acceptance-Policy)が目安です。
- `cargo binstall` は crates.io を起点に探しますが、このパッケージは公開していません。

Linux は静的リンクで glibc と musl の両環境に配布できます。
パッケージ作成時に ELF の `INTERP` と `NEEDED` がないことを検査します。
比較用にコミット `3a8d4ce`、Rust 1.88.0、Debian Bookworm ARM64 で
`cargo build --locked --offline --release --bin microcms --target <target>` を実行した結果、
musl は 8,525,496 バイト、GNU は 8,853,800 バイトでした。過去の同一ソースでの比較値です。
[musl 1.2.5 の著作権表示](musl-COPYRIGHT) は
[上流の配布物](https://musl.libc.org/releases/musl-1.2.5.tar.gz) から取得しています。
ツールチェーンの更新時に見直してください。静的リンクしたライブラリの修正を反映するには再ビルドが必要です。
