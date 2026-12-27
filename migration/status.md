# Rust 移行進捗
基準 e731cb05217e9088a27fa0724c2b1ec0b4bb80d2 (origin/main, 2026-12-26 開始時に fetch)。codex/rust-migration。npm @mrmtsu/mcms-cli 0.12.0 = b7997d510a3451b0cca2ff3b94beab248b1b90ec。差分 #84, #83, #90, #91。macOS arm64 Darwin 25.6.0、rustc/cargo 1.88、Node 24.24、npm 11.21.3。
比較用 git archive は /private/tmp/mcms-ts.Ljs6SMDn。元の61テストファイル。次は npm ci --include=dev && npm run check:ci と契約抽出、比較ハーネスの実行。
工程1〜9、全コマンド未検証。未完了は比較・基盤、認証、API、スキーマ、更新、同期、分析、エージェント、配布と実測。実サービス書込、公開、push、設定変更、マージは禁止。

## 基準実行
- npm ci --include=dev 成功、npm run check:ci は profile-and-dryrun の auth login タイムアウト 1件 (298/299)。初回は一時 HOME でも keytar がロード可能だった。profile:work にテスト用キーを書き込んだ可能性があり、以後は keytar を隔離し security を差替。npm run build 成功。
- node migration/extract.mjs (archive から実行、出力先 assets) で Commander 登録と再帰 help 74 件を照合、spec 57 パス。管理外 CLI_SPECIFICATION.md は 0.4.0、現行 spec を優先。python3 migration/prepare.py <archive> 後、配布版の contract/e2e は 137/137。

## 統合初回
- Rust 0.13.0-rc.1 を全57パスに接続。cargo build --locked --offline と cargo test --locked --offline 成功。PATH=$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin で release build 27.24s、8,413,328 bytes。初回1回ずつの参考値 (ms) は TS/Rust の順に spec 88.0/748.19、auth status 55.97/4.41、mock list 60.19/3.84、get 61.33/4.11、create --dry-run 59.08/4.37。正式測定は別途行う。
- sh migration/compare.sh <archive> "$PWD/target/debug/microcms" は両版137/137。最初の失敗はバージョンの期待値が TS 側のみだったため、Rust では Cargo.toml のバージョンと照合。199呼び出しの記録を <archive>/trace1 に作成。cargo run --locked --bin generate-skill 実行。
- 次は呼び出しのfixture化・差分の修正、全パス・HTTP・リカバリ追加検証、セキュリティ検査、配布・CIと実測、文書、旧版撤去、全再検証。実サービス未接続。文書本文再配布は見送り、索引86件と検証済み利用者キャッシュ方式。旧版テストでの keytar 注意点は基準実行欄参照。

## 全コマンド統合（12/27）
- 57パスの成功・異常、help 74件、引数位置など6件が migration/paths.py で合格。tests/contract.rs は199/199。比較器は意図的な終了コード変更とファイル追加を検知。成功・異常の詳細は下記の最終結果に記載予定。
- 2の偽資格情報・PTY・設定、3/5/6のHTTPと管理ファイル比較、4の生成物・画面確認、7の分析、8のSkillを実施。旧61ファイルの対応表は test-map.md。文書は一覧85件＋入れ子1件で計86件の本文を check_docs.py で旧パッケージと照合。chrono 保守停止警告を受け jiff に切替、188外部crateのライセンスとRustSecを再確認。
- 残りは release で再検証、配布CI・日英文書、スナップショット含むベンチマーク、TS撤去、最終報告。基準 main は12/27の再取得でも変更なし。

## 切替前の検証
- 基準の新規 archive に対し sh migration/baseline.sh で元の CI 299/299 とビルド成功（keytar の native ビルドを無効にし、文書と security を差替）。/usr/bin/time -p で依存復元込み 11.30s。sh migration/differential.sh で release 版も各137/137、全57パス成功・異常、74 help、追加6、HTTP 16+42+2、content 54と切り戻し両方向、auth 19+8件合格。
- Node なしのクリーンターゲットで sh scripts/no-node.sh が 56.11s、うち release 21.55s。45単体、25統合と199呼び出し、fmt/clippy/Skill が合格。空キャッシュから docs get を一時 HOME に実行し、0.2.5 の SHA-512 と本文86件・一覧85件をオフライン照合した。
- 最初の通常ビルド間で Mach-O の UUID と署名領域の違いを検出した。配布ビルドだけパスを置換し、再現性オプションを付けて再比較する。5種の native CI、監査、公開を伴わないリリース検証と保護環境の公開を分離し actionlint v1.7.12 で構文確認。
- 次は旧実装の撤去、配布物の再ビルドとnpmのテスト、配布バイナリでの再計測・差分再検証、文書と最終監査。実 OS のキーチェーンと macOS arm64 以外の実行は手元で未確認。

## 配布候補 dd62ffa の検証
- 2411181 で旧実装とロック等122ファイルを撤去。通常のコマンド実行・テスト・Skill生成にNode不要。JSは生成HTML内の操作、移行比較、任意のnpm起動処理に限定。
- 0e1dc8c でパス置換、デバッグ情報の分離無効、macOSリンカーの設定を変更した。初期の2ビルドは 288524aa… と 40efabc5… で不一致。変更後は別々の新規ビルド先で SHA-256 一致。dd62ffa の macOS arm64 実行ファイルは b7618e98fca87c65226b332878dd64ef13687f9acf817f2fa6bab49d5e8361f2。npm版も同一。アーカイブはリポジトリ直下 artifacts/。
- 入力ミスのサジェスト、ヘルプ位置、余分な改行、引数なしの終了コード、値としての --json の差を修正。展開した macOS arm64 配布候補で199/199、旧E2E・契約は両版137/137、全57パス成功・異常、固有失敗38件、help 74件、出力等6件、引数26件、HTTP16+42+2、content54と双方向、auth19+8の比較合格。npm 公開済み0.12.0実物のSHA-512を検証し、管理JSONと偽認証の双方向切替も合格。
- 188 crateのライセンスとRustSec 1691件を照合、警告・脆弱性0件。#84相当の模擬パッチで旧版10ファイル、本体とnpmランチャーの必須変更・再配布0件を確認。macOS x64 (Rosetta) と Docker 内の Linux 2種を追加検証中。残りは別OSの結果、最新 stable の検査、測定と最終報告、main 再照合、最終コミットでの梱包。

## 候補 ac6ed98 での再検証
- Linux の Python 3.11.2 では tarfile の filter 引数が使えなかった。検証用の展開は梱包した5ファイルとファイル種別・モードを検査し、固定ファイル名で取り出す方式に修正。Linux x64 エミュレーションで HOME に自動生成された Rosetta キャッシュの空ディレクトリを試験の初期状態に分離した。存在しない絶対パスの文書プロセスが子プロセス起動後の失敗になったため、起動前にも確認する。Rust 1.101.0 の Clippy 警告を解消し、Windows の認証コードの分岐を維持。
- macOS arm64 で Rust 1.101.0 の fmt、clippy（全ターゲット警告0）、cargo test、Skill 検査、release ビルドを Node・npm・npx・tsx なしで完走。Linux arm64、Rosetta 上の macOS x64 でも通常71件と契約199/199件合格。契約は終了0〜6を網羅し、旧61テストファイルの名前と対応表が全件一致。
- この時点で最新 origin/main は e731cb05217e9088a27fa0724c2b1ec0b4bb80d2。次に配布物の照合、Linux x64 と Windows の確認、最終計測・報告を行う。

## 追加検証と公開前検査
- Linux x64 で補完試験の HOME が設定ディレクトリと異なる4件のキャッシュ判定を修正。変更はテストのみ。単体45件・統合26件・契約199件が再実行で合格。macOS arm64、Rosetta、Linux arm64 と合わせ4種類で展開、起動、独立再ビルドに成功。Windows x64 は cargo check と Clippy に合格したが起動未確認。
- Linux arm64 の一時 Secret Service で旧版の keytar 7.9.0 と直接相互読取。profile と service の両方向4件合格。migration/keytar-linux.sh の再実行でも合格。macOS arm64 と Linux arm64/x64 の npm オフライン導入・npx 合格。4種の npm バイナリが直接配布と一致。
- npm の中断再開では、準備した6件すべての公開状況と SHA-512 を最初に照合し、不一致で停止するよう変更。python3 -B npm/test_publish_plan.py の模擬試験と actionlint 合格。公開は行っていない。
