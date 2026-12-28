> **歴史資料** [互換検証時点のソース](https://github.com/mrmtsu/mcms-cli/tree/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/) に対応する記録です。現行版の操作・配布手順は [README](../../../README.ja.md) を参照してください。

# Rust 移行の検証結果

以下は初回移行時の記録。レビューで修正した版は[独立レビュー](review.md)を参照。

## 比較条件

基準は `e731cb05217e9088a27fa0724c2b1ec0b4bb80d2` から `git archive` した TypeScript 版の
`node dist/cli.js`。公開済み `0.12.0` の gitHead は
`b7997d510a3451b0cca2ff3b94beab248b1b90ec`。その後の #84、#83、#90、#91
を含む main で比較した。候補版は `0.13.0-rc.1`。測定したアーカイブのソースは
`ac6ed9878509492da74569c698a856a88d61a6a5`、実行ファイルの SHA-256 は
`ecc20ab505d367e2b4e9846e927c986ba2bd7861e0ba2cdb6673c77f6b4188bd`。事後に追加した補完試験の修正、認証試験、npm 公開前検査と報告はこのコミットに含まれない。

- ホストは Apple M4、macOS-26.6.2-arm64-arm-64bit-Mach-O。Node v24.24.0、npm 11.21.3、
  rustc 1.101.0 (4fe83d837 2026-12-22)、cargo 1.101.0 (6b5fa4792 2026-12-16)。測定開始は 2026-12-27T08:03:28.892082+00:00。
- Cargo の release 設定は thin LTO、strip 有効。ロック済み依存をオフラインでビルドし、
  [梱包スクリプト](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/scripts/archive.py) のパス置換とリンカー設定を適用した。
  アーカイブから取り出した実行ファイルを使った。
- 両版ともコマンドごとに新しい子プロセスを起動し、標準出力と標準エラーは同じ一時ファイルに
  向けた。最初の1回を別掲し、さらに各5回のウォームアップ後、旧→新の順で交互に各50回。
  OS キャッシュは消去していない。初回は各操作の最初の1回であり、完全なコールドスタートの分布ではない。
  外部 API、資格情報ストア、ネットワーク待ちは含まない。
- 一覧は模擬データ100件。差分は両側10,005件ずつで posts 10,000件と参照先など5件。
  連続実行は auth status、search、task suggest、content list、content get の順。
  wait4 で得た子プロセスの最大 RSS を使用。連続実行の時間は5回の和、RSSは最大値。
- 差は新−旧、比率は旧÷新。p95 は昇順の48番目。丸める前の値から計算した。
  各回の数値、引数、3入力の SHA-256 は [measurements.json](measurements.json) に記録。

### 実行時間（ミリ秒）

| 操作 | 初回 旧→新 | 中央値 旧→新 | 差 | 旧/新 | p95 旧→新 | 差 | 旧/新 |
|---|---:|---:|---:|---:|---:|---:|---:|
| --help | 68.92 → 3.01 | 60.46 → 3.21 | -57.25 | 18.84× | 68.68 → 3.63 | -65.05 | 18.94× |
| spec | 62.35 → 3.25 | 62.43 → 3.39 | -59.04 | 18.42× | 77.56 → 3.89 | -73.67 | 19.95× |
| content list | 67.96 → 3.28 | 62.08 → 3.39 | -58.68 | 18.29× | 66.20 → 4.14 | -62.06 | 15.99× |
| snapshot diff | 126.05 → 30.71 | 134.89 → 28.93 | -105.95 | 4.66× | 140.41 → 30.27 | -110.14 | 4.64× |
| 5コマンド連続 | 309.85 → 15.50 | 308.07 → 13.46 | -294.61 | 22.89× | 325.68 → 14.29 | -311.39 | 22.79× |

### 最大 RSS（MiB）

| 操作 | 初回 旧→新 | 中央値 旧→新 | 差 | 旧/新 | p95 旧→新 | 差 | 旧/新 |
|---|---:|---:|---:|---:|---:|---:|---:|
| --help | 72.16 → 2.92 | 71.95 → 2.93 | -69.02 | 24.56× | 72.12 → 2.95 | -69.17 | 24.42× |
| spec | 72.14 → 3.61 | 72.17 → 3.57 | -68.60 | 20.21× | 72.39 → 3.64 | -68.75 | 19.88× |
| content list | 72.52 → 3.67 | 72.24 → 3.67 | -68.57 | 19.67× | 73.08 → 3.69 | -69.39 | 19.82× |
| snapshot diff | 158.30 → 45.64 | 150.86 → 45.62 | -105.23 | 3.31× | 159.22 → 45.66 | -113.56 | 3.49× |
| 5コマンド連続 | 74.47 → 4.02 | 74.52 → 3.98 | -70.54 | 18.70× | 75.30 → 4.03 | -71.27 | 18.68× |

## 互換性と安全性

| 工程 | 実行した検査 | 結果 |
|---|---|---|
| 基準 | 固定 SHA の `npm run check:ci`、tsc ビルド | 61ファイル299件合格。初回の失敗と隔離方法は下記参照 |
| 1 基盤 | 登録、spec、CLI の呼び出し、引数位置、help、JSON・plain・table、終了0〜6 | 57/57 パスで成功と異常が一致。固有エラー38件、help 74件、引数解析26件、グローバル引数・出力6件合格 |
| 2 認証・環境 | 環境と profile の優先順位、設定の権限と順序、補完、stdin、疑似端末、偽 keytar と security | 19件一致、両方向の読み戻し8件成功。実 OS に関する範囲は下記 |
| 3 読み取り | 実際の HTTP エンコード、ページ取得、フィルタ、Unicode、429・5xx・拒否・タイムアウト・切断 | ループバックで16/16件一致 |
| 4 スキーマ | API 情報、生成ファイル、型、差分、参照、図、検証、終了コード | 45/45件合格。図の位置と経路以外の生成バイトを照合 |
| 5 更新 | 適用前プレビュー、拒否、成功、5xx、応答切断、multipart、復旧情報 | HTTP 10操作42/42件一致。転送拒否の検査2件合格 |
| 6 ファイル同期 | managed JSON、競合、部分成功、再取得・書き戻し失敗、旧版への復帰 | 内容操作と合わせ54/54件一致。main と公開版の双方で切り戻しに成功 |
| 7 分析 | 読み取り範囲、欠損・循環、参照の移動、除外、異なるサービス、未使用と未比較、full | [分析試験](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/analysis.rs) と[単体試験](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/src/analysis/tests.rs)、契約再生に合格 |
| 8 エージェント | 独立した文書照合、外部コマンドの偽プロセス、検索、タスクとガイド、Skill 生成 | 一覧85件、入れ子を含む本文86件、タスク14件と生成済みSkillが一致 |
| 9 切替 | Rust 単体45件、統合26件、記録済み呼び出し、npm、配布の検査、旧実装の撤去 | macOS arm64 は71/71件と199/199件。旧契約・E2Eは旧新それぞれ137/137件 |

検査群には重複があるため合算しない。対象は[登録情報](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/assets/commands.json)から列挙した。
比較対象に未実装のパス、原因を説明できない差、移行先や廃止理由が不明な旧テストファイルは各0件。
全入力での同一性を保証する数値ではない。[61ファイルの対応表](test-map.md)には Node 起動判定と
CLI から到達しない旧内部の冪等性キーテストの廃止理由も記した。
[変更点](compatibility.md)に文書キャッシュ、転送拒否、認証ストア、端末表示の制約を示す。

- 出力先と終了コード、配列順、null と欠落、生成ファイルとその改行、リクエストの宛先・順序・回数、
  認証ヘッダー・メディアタイプ・本文を確認。固定時計または形式確認済みの時刻、一時パス、
  検証済みの版、multipart のランダムな境界などだけを比較時に調整した。
  故意に壊した終了コードとファイル差分の両方を検出した。
- 模擬サービスで dry-run 時の変更要求、結果不明時の不正な再送、偽キーのログ出力は各0件。
  旧版が別オリジンに転送した307の検査でも、Rust は2番目のホストへ送信しなかった。
  一括処理、importProgress、landedOperation、更新済みだが再取得できない場合を分けて検査した。
- HTML の表示は幅1280pxと390pxで旧新を比較した。図の4ノード（取得対象外1）、別枠の孤立API 1件と6辺、
  ラベル、切替操作を確認し、対象の図に重なりはなかった。dagre からの置換により座標は異なる。
- 旧版の初回のテストは298/299件。ログインがタイムアウトした。一時 HOME でもネイティブの
  keytar を読み込めたため、macOS の `mcms-cli` の `profile:work` にテスト用の値を
  保存または上書きした可能性を否定できない。実際の保存内容は調べず、削除もしていない。
  再実行ではインストールスクリプトを無効にし、認証と文書のヘルパーを差し替えた。
  旧版の型検査後は keytar 自体も隔離した。実サービスのデータを変更する試験はしていない。

## Node 更新を模擬した保守負担

[模擬更新の生データ](maintenance.json)には仮適用した行単位の差分と、
[再現スクリプト](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/maintenance.py)で実行したパッチ判定の結果を収録した。

| 対象 | 変更するファイル | 再配布 | 確認方法 |
|---|---:|---:|---|
| 過去の #84 | 10 | 発行回数は対象外 | `git diff --numstat 4b98dab^ 4b98dab` は追加27行、削除14行。依存更新も含む |
| 旧版で仮に 24.24.0 → 24.24.1 | 10 | ガードを届けるには1回 | 一時領域で追加17行、削除8行。実際のガードで 24.24.0 の判定が true から false に変化 |
| Rust 直接配布 | 0 | 0 | 旧パッチ固定がなく、変更前後とも Node のない PATH で `spec` が成功。実行ファイルのハッシュと結果が一致 |
| npm ランチャー | 0 | 0 | engines にパッチ固定なし。利用者側では npm と Node の更新が残る |
| 任意のジョブ | 通常0、緊急の固定時は2 | 0 | 旧版比較の24.x指定1行と npm の24指定2行を固定値に変更する場合を別に仮適用 |

仮の版番号は更新負担の測定用。実際のリリースや利用者の Node 更新はしていない。
再配布回数は変更を届けるのに必要な回数であり、実施した回数ではない。
CI 上のキャッシュ済み Node に修正が行き渡ったかの確認は残る。

Rust 側には、コンパイラ、標準ライブラリ、組み込みの TLS とルート証明書、
依存ライブラリの更新を各 OS・CPU の実行ファイルに反映する作業が加わった。
Cargo.lock にある外部188件のライセンスと配布用本文を照合した。
最終確認では RustSec の DB `a2b2d223778c83426a56eee2f20ae3eb3127c50e` の1,695件を使い
`cargo audit --deny warnings` で既知の脆弱性と警告はともに0件。
途中で保守停止の警告が出た依存経路を除き、時刻処理を jiff に変更した。
この検査だけでは Rust 本体とOSの更新はカバーしない。更新時の判断と再配布手順は
[SECURITY.md](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/SECURITY.md) に記載した。

## 配布サイズとビルド負担

サイズは論理バイト数。旧 npm 本体には実行時依存と Node 自体を含めていない。
新アーカイブについては、展開後に実行ファイル、ライセンス、帰属、ソース SHA を合算した。

| 配布物 | 圧縮 | 展開後 | 実行ファイルのみ |
|---|---:|---:|---:|
| TypeScript 版 main の npm pack（162 ファイル） | 214,254 | 1,073,580 | 別途 Node |
| Rust 版 macOS arm64 | 3,625,573 | 11,091,187 | 8,195,024 |
| Rust 版 macOS x64 | 3,896,839 | 9,835,991 | 9,050,892 |
| Rust 版 Linux arm64 | 3,767,654 | 9,638,899 | 8,853,800 |
| Rust 版 Linux x64 | 4,040,802 | 10,806,419 | 10,021,320 |
| npm ランチャーと Skill | 17,868 | 54,451 | 別途 Node |
| npm macOS arm64 分 | 3,777,760 | 11,091,606 | 8,195,024 |
| npm macOS x64 分 | 4,001,781 | 9,836,404 | 9,050,892 |
| npm Linux arm64 分 | 3,949,934 | 9,639,334 | 8,853,800 |
| npm Linux x64 分 | 4,180,278 | 10,806,848 | 10,021,320 |

- 旧版の通常依存5件、任意1件。開発用を除いてインストールした結果は135か所、名前と版で
  134組。通常ファイル合計20,760,440 B（隠しロック60,227 Bを含む）。ライフサイクルスクリプト
  を止めたため keytar ネイティブバインディングは含まない。共有の Node 本体は122,846,176 B。
  npm 本体、キャッシュ、リンク、ファイルシステムの割当単位は含まない。
- macOS arm64 の新 npm 版は本体と対象 OS 分で圧縮3,795,628 B、展開11,146,057 B。
  旧 npm 本体と比べ圧縮サイズが約17.72倍。旧依存込みの展開21,834,020 Bより小さい。
  再利用される依存の有無によって実際のダウンロード量は変わる。新 npm 版も Node が必要。
  直接配布では実行時の npm 依存は0。新しい依存管理の対象は macOS arm64 の通常ビルドで
  直接16件、間接込み131組。開発、ビルド、他のターゲットを含む Cargo.lock は外部188組。
- macOS の動的リンク先は libiconv.2.dylib と libSystem.B.dylib。Linux は libgcc_s.so.1 と
  libc.so.6、アーキテクチャ別ローダー。両 Linux 版で確認した最も新しい GLIBC シンボルは
  2.34。実行確認した下限は2.35で、2.34の動作保証や musl 対応を意味しない。
- 同一 Mac で1回ずつのローカル計測。旧版の単独ビルドは0.38秒、依存復元と元の CI
  （ビルドを含む）は11.30秒。新規の Cargo ターゲットで Node を PATH から外し、
  fmt、Clippy、テスト、Skill チェック、release ビルドまで53.00秒。うち release は21.06秒。
  旧版は依存取得あり、新版は取得済み。手順と試験内容が異なるため単純な性能比にはしない。
  別のターゲットを並行ビルドした際は同じ Rust 検査が249.60秒かかった。
  GitHub ホストランナーの実時間と課金時間は未計測。push とワークフロー起動は依頼範囲外。
- この測定では5操作とも実行時間と最大 RSS の中央値・p95 が減った。初期の試作で最初の
  spec が748.19ミリ秒かかった記録もある。[当時の条件](status.md) と最終測定は異なる。
  未キャッシュの初回文書取得、外部 API の応答、OS の初回実行審査が加わる時間は別途発生する。

## 実際に検証した環境

| 環境 | コンパイラ | 実施したこと |
|---|---|---|
| Apple M4、macOS arm64 | Rust 1.101.0 | 71件、契約199件、全差分比較、単体配布と npm の実行 |
| 同ホスト上の Rosetta、macOS x64 | Rust 1.88.0 | 71件、契約199件、配布物の実行。Intel 実機は未確認 |
| Docker Desktop、Linux arm64 | Rust 1.88.0 | Debian 12 で71件と契約199件、Ubuntu 22.04 でも配布物起動、npm 実行 |
| Docker Desktop、Linux x64 エミュレーション | Rust 1.88.0 | Debian 12 で71件と契約199件、Ubuntu 22.04 でも配布物起動、npm 実行 |
| Windows x64 MSVC ターゲット | Rust 1.101.0 | macOS から全ターゲットの cargo check と Clippy。MSVC リンク、実行、配布物は未確認 |

- Linux x64 の補完4件はエミュレーターが上書き先 HOME にも空のキャッシュディレクトリを
  作ったため初回に失敗した。ファイル内容の比較は維持し、実行前に同じディレクトリを
  準備する試験修正だけを加えて全件を再実行した。契約199件のうち日付に依存する
  content doctor の2件はテスト用の固定時計で同じ Rust ライブラリを実行する。
- macOS と Linux の4アーカイブをビルド先とは別の場所に展開し、PATH を空にして
  版、spec、auth status、ローカル文書一覧を確認。Ubuntu 22.04 ではネットワークを切り、
  glibc 2.35 で両 CPU の spec と全コマンド数を検査した。
- 4実行ファイルすべてで、同一ターゲットの別のクリーンビルドと SHA-256 が一致。
  macOS x64 は2回に分けて生成したアーカイブと JSON がそれぞれ cmp で一致した。
  このため同ターゲットのマニフェストの rebuild 欄は null。残る3つは
  `scripts/archive.py --rebuild` の identical が true。別のツールチェーンや OS を
  またいだバイト再現性は保証しない。
- Linux arm64 では個人のストアと分離した D-Bus、GNOME Keyring 42.1 と
  libsecret-tools 0.20.5 を使用。旧ロックの SHA-512 と照合した keytar 7.9.0 を
  Node 18.20.4 用にコンテナでビルドし、mcms-cli の profile:work と service:mock で
  それぞれ keytar → Rust、Rust → keytar の4件を通した。ここでの Node は旧バインディングの
  試験用。macOS の通常キーチェーンと Windows 資格情報マネージャーは未検証。
- npm の各ネイティブパッケージで取り出した実行ファイルが直接配布版と一致した。
  macOS arm64 と Linux 両 CPU で npm install、パッケージ名とコマンド名による npx、
  標準入力、空白・記号・日本語を含む引数、終了0、1、2と optional 省略時の案内を確認。
  未対応 OS の案内は macOS 上で起動処理に未対応値を与えて確認。
  macOS x64 ではパッケージ内容までの検査。Windows 版を含む6件の公開処理について、
  中断後の再開と不一致時の停止は模擬メタデータで検査した。
- 手元の配布物は `artifacts/bin/microcms`、`artifacts/verified/microcms-0.13.0-rc.1-<target>.tar.gz`
  と各 `.sha256`・`.json`、`artifacts/npm/*.tgz` と SHA256SUMS。Git 管理外。
  npm はローカル確認用に4ターゲットとランチャーを用意した。通常の梱包はホスト分、
  CI で `--all` を指定した場合は全5ターゲットが必要。
- [CI](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/.github/workflows/ci.yml)、[直接配布](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/.github/workflows/release.yml)、
  [npm 配布](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/.github/workflows/npm.yml) は actionlint v1.7.12 で検査した。
  CI は5ターゲットに対応。Windows のネイティブ確認、GitHub 上の実行と来歴証明、
  署名・公証、保護環境の設定、npm Trusted Publishing と provenance は手元では未実施。
  本番データ変更、push、PR、マージ、タグ作成、公開は行っていない。

## 再現方法

macOS のリポジトリルートで実行する。Rust stable と rustfmt、Clippy、rust-docs、
Python 3.12以上を使う。比較専用の環境では Node 24.24.0、npm 11.21.3 と
旧版を含む Git 履歴を使う。依存取得と文書、公開済みパッケージ、脆弱性データベースの
確認にネットワークが必要。比較は本番 API を使わない。以下は公開もタグ作成もしない。

```sh
set -eu
work=$(mktemp -d)
cargo fetch --locked
CARGO_TARGET_DIR="$work/target" /usr/bin/time -p sh scripts/no-node.sh
python3 scripts/audit.py --notices "$work/THIRD_PARTY.txt"
python3 scripts/archive.py --rebuild --out "$work/archives"
python3 npm/pack.py --test --artifacts "$work/archives"
python3 -B npm/test_publish_plan.py
mkdir "$work/standalone"
(cd "$work/archives" && shasum -a 256 -c *.sha256)
tar -xzf "$work"/archives/*.tar.gz -C "$work/standalone"
bin="$work/standalone/microcms"
MCMS_TEST_BINARY="$bin" cargo test --locked --test contract

/usr/bin/time -p sh migration/baseline.sh "$work/ts"
sh migration/differential.sh "$work/ts" "$bin"
python3 -B migration/rollback.py "$work/ts" "$bin"
curl --fail --proto '=https' "$(jq -r .url assets/documents.json)" -o "$work/docs.tgz"
python3 migration/check_docs.py "$work/docs.tgz" "$bin"
python3 migration/maintenance.py --binary "$bin" > "$work/maintenance.json"
python3 migration/bench.py "$work/ts" "$bin" "$work/measurements.json"
```

- `scripts/check.sh` が整形、全ターゲットのClippy警告、テスト、Skill生成結果、
  release ビルドを検査する。`scripts/no-node.sh` はその PATH を制限する。
  `scripts/audit.py` の準備は [SECURITY.md](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/SECURITY.md) に記載した。
- 旧版の npm サイズは比較用のディレクトリで `npm pack --offline --ignore-scripts --json`
  の size と unpackedSize を取得。Node 本体、CLI、依存のサイズは別々に記録した。
- 旧テストから候補データを再抽出する場合だけ、空の `"$work/trace"` を作って
  `MCMS_TRACE="$work/trace" sh migration/compare.sh "$work/ts" "$bin"` を実行し、
  `python3 migration/fixture.py "$work/trace" "$work/candidate.json"` の結果をレビューする。
  既存の期待値への上書きを禁止している。
- 認証名と設定を残したまま戻す手順は[移行ガイド](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/guide.ja.md)、公開環境の条件は
  [npm の案内](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/npm.md)と[セキュリティ方針](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/SECURITY.md)に記載した。

### 追加の環境別検査

Linux 用のアーカイブと .json マニフェストの出所とハッシュを検証しておく。
Docker の Linux コンテナにアーカイブと試験スクリプトだけを読み取り専用で渡す。
以下は依存取得のためインターネット接続を使い、個人のキーチェーンには接続しない。

```sh
sh migration/keytar-linux.sh artifacts/verified/microcms-0.13.0-rc.1-aarch64-unknown-linux-gnu.tar.gz
```

Windows では [CI](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/.github/workflows/ci.yml) の Windows 2025 ホストで
`sh scripts/check.sh` と `python scripts/archive.py --target x86_64-pc-windows-msvc --rebuild`
を実行する。今回は macOS 上で Rust の x86_64-pc-windows-msvc 標準ライブラリを一時環境に
導入し、C 依存を Apple Clang の freestanding モード、ライブラリアンを rust-lld の
`-flavor link /lib` で処理して以下の検査まで行った。

```sh
cargo check --locked --offline --all-targets --target x86_64-pc-windows-msvc
cargo clippy --locked --offline --all-targets --target x86_64-pc-windows-msvc -- -D warnings
```
