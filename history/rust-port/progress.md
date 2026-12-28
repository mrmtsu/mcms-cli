# ネイティブ版への切り替え記録

[Draft PR #92](https://github.com/mrmtsu/mcms-cli/pull/92) の作業ブランチは `codex/rust-migration`。比較元は `origin/main` の `e731cb0`。記録は[設計判断](design.md)、[3 版の測定](results.md)、[互換検証時点の資料](compatibility/)に分けた。

## 進捗

- [x] 旧 57 操作を移植し、TypeScript と Rust を自動比較。互換検証時点のソースと測定を `3a8d4ce` に固定。
- [x] 方針変更後に Rust CLI の実装と公式資料を比較。clap、serde、JSON の復旧情報、認証、静的補完、公式目次と Skill を更新。
- [x] ランチャー、OS 別パッケージ生成、比較専用 CI と重複するテストを整理。開発、ビルド、試験、配布から Node.js の必須依存を除去。
- [x] 5 ターゲットのアーカイブ、ハッシュ、来歴証明、再ビルド検査、Homebrew Formula の生成を実装。mise では 7 通りの OS・CPU・libc の選択と更新・削除を確認。
- [x] 日英の案内と変更履歴、開発・セキュリティ手順、Skill と参照資料、3 版の計測結果と生データを保存。
- [x] 独立レビューと再現試験を実施し、下記の修正を反映。PR に添付した PC・モバイルの画像 8 枚を本文の表示用 HTML から取得して原本の SHA-256 と照合。
- [x] 実装版 `6a64b17` の [5 ターゲット、組み立て、セキュリティ](https://github.com/mrmtsu/mcms-cli/actions/runs/52328190531)と[依存レビュー](https://github.com/mrmtsu/mcms-cli/actions/runs/52328190664)を確認。記録追加後の最終結果は [PR の Checks](https://github.com/mrmtsu/mcms-cli/pull/92/checks) から参照できる。

## レビューで確認したこと

1. **管理ディレクトリの保護**。編集済みレコードの上書き、別サービスでの利用、応答の ID 不一致、マニフェスト消失を拒否する。管理ファイル消失後に無関係な 1 件だけを pull すると、既存ファイルが次の push で新規作成扱いになる問題も再現した。新しいマニフェストを作れるのはローカルのレコードと削除指定が空の場合に限った。[回帰試験](../../tests/content_managed.rs)
2. **入力と再実行**。空白のプロファイルやサービス指定、複数選択の不正な要素、無効なインポート ID を処理前に検出する。部分更新は送ったフィールドを検査する。`--force` はプレビューと実行の双方で日時競合だけに使う。作成失敗時の再試行と、作成後の応答・再取得の失敗を区別し、`--upsert` の重複リスクも明記した。[入力試験](../../tests/content.rs)・[HTTP 試験](../../tests/http.rs)
3. **配布**。Windows の先行 CI 成果物から `VCRUNTIME140.dll` への依存を確認し、静的 CRT と ZIP 内の依存検査を追加した。PowerShell の展開先は毎回新しい場所にする。配布用の再ビルドが一致しなければ公開ジョブに進まない。[配布試験](../../scripts/test_archive.py)
4. **隔離と再確認**。実キーチェーンを無効にした上で CLI の成功・失敗両方を検証。macOS ARM64 では Node を PATH に含めず 131 件が成功し、明示的なプレビューを含む README の例など 30 通りの JSON 出力を合成データで確認した。Rust 1.88.0 と 1.101.0 の fmt と Clippy が通過。RustSec の 1,695 件のアドバイザリとロック内の外部 179 件のライセンスを検査した。
5. **配布経路**。ローカル HTTP で GitHub のリリース応答を模擬し、隔離した mise 2026.11.4 に実際の macOS ARM64 用アーカイブをバージョン指定で導入。実行ファイルの SHA-256、Skill、`spec --json` の版を照合して削除した。公開 URL と実際の来歴証明は未発行。
6. **Homebrew**。CI が生成した Formula を Homebrew の Formulary で読み込み、SimulateSystem で macOS と Linux の ARM64 と Intel を指定した。4 通りの URL と実アーカイブの SHA-256 が一致した。Tap への追加やインストールは行っていない。

## 公開時に残る作業

今回は Draft を維持する。公開担当者が[手動リリースの検証手順](../../distribution/README.ja.md#メンテナー向けの検証手順)に沿って保護環境、タグ、証明発行と配布を確認する。Homebrew Tap は別途作成し、安定版の URL とハッシュを照合してから Formula を反映する。コード署名と公証、実際の OS 資格情報ストアや本番サービスでの操作はこの検証に含めていない。
