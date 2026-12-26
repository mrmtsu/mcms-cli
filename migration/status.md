# Rust 移行進捗
基準 e731cb05217e9088a27fa0724c2b1ec0b4bb80d2 (origin/main, 2026-12-26 開始時に fetch)。codex/rust-migration。npm @mrmtsu/mcms-cli 0.12.0 = b7997d510a3451b0cca2ff3b94beab248b1b90ec。差分 #84, #83, #90, #91。macOS arm64 Darwin 25.6.0、rustc/cargo 1.88、Node 24.24、npm 11.21.3。
比較用 git archive は /private/tmp/mcms-ts.Ljs6SMDn。元の61テストファイル。次は npm ci --include=dev && npm run check:ci と契約抽出、比較ハーネスの実行。
工程1〜9、全コマンド未検証。未完了は比較・基盤、認証、API、スキーマ、更新、同期、分析、エージェント、配布と実測。実サービス書込、公開、push、設定変更、マージは禁止。

## 基準実行
- npm ci --include=dev 成功、npm run check:ci は profile-and-dryrun の auth login タイムアウト 1件 (298/299)。初回は一時 HOME でも keytar がロード可能だった。profile:work にテスト用キーを書き込んだ可能性があり、以後は keytar を隔離し security を差替。npm run build 成功。
- node migration/extract.mjs (archive から実行、出力先 assets) で Commander 登録と再帰 help 74 件を照合、spec 57 パス。管理外 CLI_SPECIFICATION.md は 0.4.0、現行 spec を優先。python3 migration/prepare.py <archive> 後、配布版の contract/e2e は 137/137。
