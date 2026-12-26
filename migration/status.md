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
