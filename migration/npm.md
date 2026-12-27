# Optional npm distribution / npm での導入と配布

## Users

The Rust release candidate is unpublished. Before publication, a registry install still
gets the previous release. Use a supported Node.js with its matching npm for the npm
route, including when starting the installed command. Only the npm launcher uses
Node. The executable in the direct release archive runs independently.

After publication, install the exact version you have verified. For example, if
`0.13.0-rc.1` is published, use these commands.

```sh
npm install --global --include=optional @mrmtsu/mcms-cli@0.13.0-rc.1
microcms spec --json
npx @mrmtsu/mcms-cli@0.13.0-rc.1 spec --json
```

The wrapper pins one package per supported OS and CPU. npm chooses the one for
your Node runtime, including under emulation. Linux packages require glibc. No
lifecycle script fetches an executable. If optional packages were skipped, reinstall
with `--include=optional` or use a verified direct archive for the matching platform.
To roll back, substitute `0.12.0` and meet that version's Node requirements. Check the
server state before repeating any write whose outcome was uncertain.

## Maintainers

1. Keep the Cargo version, launcher version and all five optional dependency versions
   equal. Produce the native release archives from the same commit. From the
   repository root run `python3 npm/pack.py --test` with Python 3.11+, Node and npm.
   Add `--all` to require every archive. The script checks the source SHA, archive
   checksum and executable digest, then inspects all native tarballs. The offline
   install and npx tests execute only on the current host. The script writes the
   tarballs and an ordered checksum list to `artifacts/npm/`. It cannot publish.
2. For an unpublished package name, arrange package ownership and any required
   first publication separately. For **each** package in `package.json` (launcher
   and five native packages), configure the [npm trusted publisher](https://docs.npmjs.com/trusted-publishers/)
   for GitHub Actions, owner `mrmtsu`, repository `mcms-cli`, filename `npm.yml`,
   environment `npm`. Allow direct publish only for an approved release. Protect
   that environment and release tags in GitHub. Do not add registry tokens.
   Setup and external authorization are outstanding.
3. On a GitHub-hosted runner, dispatch `npm.yml` with the successful `release.yml`
   workflow run ID for the identical commit. Leave `publish` off to verify only.
   Inspect the six tarballs and their hashes. Publishing also compares each archive
   and sidecar with the existing GitHub Release and verifies its source attestation. An approved publish requires a
   matching `v<VERSION>` tag, explicit `publish`, and the protected environment.
   Publishing uses OIDC (Node ≥22.14.0 and npm ≥11.5.1) with the five native
   packages first. Prereleases use `next`. If publishing stops partway, inspect
   the registry versions and integrity values before any retry. The workflow
   preflights all six packages and skips a published version only if its
   SHA-512 integrity matches the verified local tarball. A mismatch stops the
   entire run before any new publication. Run `python3 -B npm/test_publish_plan.py`
   for offline checks of partial releases using temporary package metadata.
4. Public npm packages from a public repository can carry [npm provenance](https://docs.npmjs.com/generating-provenance-statements/).
   Inspect the package page for the expected workflow and source revision after
   publication. In a project with the local dependency and lockfile, run
   `npm audit signatures` and compare the installed native executable against the
   verified direct archive. Published provenance has not been verified for this candidate.

## 利用者向け

Rust 版は未公開のリリース候補です。現時点でレジストリから通常のインストールをすると
従来版が入ります。npm 経由の場合はサポート中の Node.js と対応する npm を用意してください。
インストール後も npm 版の起動には Node.js が必要です。直接配布アーカイブの実行ファイルは
Node.js なしで使えます。

上の導入例は `0.13.0-rc.1` が公開された場合の手順です。npm は Node が報告する OS と CPU
に合う、同じバージョンの実行ファイルを選びます。Linux は glibc が必要です。
インストールスクリプトからの追加ダウンロードはありません。実行ファイルが見つからない場合は
`--include=optional` を付けて再インストールするか、検証した直接配布版を使ってください。
従来版に戻すときは従来の Node 要件を満たし、バージョンを `0.12.0` に指定します。
結果不明の書き込みは再実行前にサーバー側の状態を確認してください。

## 保守担当者向け

1. Cargo、本体パッケージ、5 つの optionalDependencies のバージョンを揃えます。同じコミットの
   直接配布物を用意し、Python 3.11 以降と Node、npm のある環境で
   `python3 npm/pack.py --test` を実行します。全アーカイブを検証するときは `--all` を追加します。
   作成元 SHA、アーカイブと実行ファイルのハッシュ、各 tarball の内容を照合します。
   オフラインでのインストールと npx の実行対象はホスト環境だけです。
   出力先は `artifacts/npm/` で、このコマンドは公開しません。
2. 新規のパッケージ名については所有権の確保や必要な初回公開を別途行います。本体と OS 別の計 6 件
   それぞれで [npm Trusted Publishing](https://docs.npmjs.com/trusted-publishers/)
   の GitHub Actions、所有者 `mrmtsu`、リポジトリ `mcms-cli`、ファイル名 `npm.yml`、
   環境 `npm` を指定します。GitHub の環境とタグを保護し、承認済みリリースに限り
   直接公開を許可します。レジストリトークンは使いません。これらの外部設定は未実施です。
3. 同じコミットで成功した `release.yml` の実行 ID を指定して GitHub ホストランナーで
   `npm.yml` を起動します。`publish` をオフにして 6 件のアーカイブとハッシュを確認します。
   公開時には GitHub Release にある配布物・付属ファイルと照合し、各来歴証明のソース SHA も検証します。
   実際の公開には、版と一致する `v<VERSION>` タグ、明示的な `publish` 指定、保護環境の承認が必要です。
   OIDC での公開には Node 22.14.0 以上、npm 11.5.1 以上を使います。OS 別の 5 件を先に公開し、
   プレリリースでは `next` を使います。中断時は各版の公開状況と整合性を確認してください。
   公開作業を再開すると、6 件を事前に照合し、公開済みで SHA-512 が一致するものだけを
   スキップします。不一致があれば新たな公開を始める前に停止します。中断時の処理は
   `python3 -B npm/test_publish_plan.py` で一時データを使ってオフライン検証できます。
4. 公開リポジトリから公開パッケージを配布した後、[provenance](https://docs.npmjs.com/generating-provenance-statements/)
   のワークフローとコミットを npm 上で確認します。ローカル依存とロックファイルのあるプロジェクトで
   `npm audit signatures` を実行し、実行ファイルも検証済み直接配布版と照合します。
   この候補の公開後の証明は未確認です。
