> **歴史資料** [互換検証時点のソース](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/) に対応する記録です。現行版の操作・配布手順は [README](../../../README.ja.md) を参照してください。

# TypeScript 版テストの移行先

比較元は `e731cb05217e9088a27fa0724c2b1ec0b4bb80d2`。旧ファイル名はすべて当該コミットの `tests/` からの相対パス。全 61 ファイルを以下の表に 1 行ずつ記載した。複数の旧テストを同じデータ駆動テストで検証する箇所があるため、Rust のテスト関数数と旧版のケース数は一致しない。

## contract と e2e

26 ファイル、137 テストの 199 回の呼び出しを [tests/fixtures/contract.json](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/fixtures/contract.json) に記録した。全行の移行先は [tests/contract.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/contract.rs)。元のファイル名とテスト名は各要素の `test.file` と `test.name` から検索できる。表の数値はテスト数と呼び出し数の順。補足欄の Rust ファイルは追加の検証先。

| 旧ファイル | 件数 / 呼び出し | 再生する観点と補足 |
|---|---:|---|
| `contract/auth-status.test.ts` | 1 / 1 | 認証状態の成功 JSON とメタ情報 |
| `contract/content-crud.test.ts` | 4 / 8 | 作成・取得・更新・削除、単一選択の配列化、プレビューと検証エラー |
| `contract/docs-search-spec-contract.test.ts` | 1 / 3 | 文書一覧、横断検索、仕様出力の成功 JSON |
| `contract/validate-invalid-json.test.ts` | 1 / 1 | 壊れた JSON の標準エラーと終了コード |
| `e2e/agent-workflow-eval.test.ts` | 3 / 3 | import と bulk の確認情報、提案内の dry-run |
| `e2e/api-create.test.ts` | 4 / 4 | 認証なしのプレビュー、オプション補完、必須設定と選択肢 ID の検査 |
| `e2e/config-and-completion.test.ts` | 5 / 6 | 設定元、警告、補完の設置・撤去、リンク拒否、未認証時の候補 |
| `e2e/content-bulk.test.ts` | 9 / 12 | 4 操作、停止・継続、進捗、構造と警告、全件競合時の復旧 |
| `e2e/content-diff.test.ts` | 5 / 5 | 公開と下書きの追加・削除・変更、管理項目除外、欠損、plain と table |
| `e2e/content-doctor.test.ts` | 2 / 2 | スキーマ・ルール診断、スキーマ取得不可時の継続、固定時計 |
| `e2e/content-export.test.ts` | 5 / 5 | JSON、CSV、全 API、オブジェクト形式の除外、引数不足 |
| `e2e/content-import.test.ts` | 7 / 11 | エクスポート形式、upsert、検証、間隔、進捗、部分成功と詳細の表示範囲 |
| `e2e/content-list-all-safety.test.ts` | 2 / 2 | 初期オフセット、途中の空ページ、件数上限 |
| `e2e/content-managed.test.ts` | 6 / 15 | 取得・検証・実行、競合、force、単一選択、同期状態、作成後の読み戻し失敗。更新と書き戻し失敗は `tests/content_managed.rs` でも検査 |
| `e2e/content-references.test.ts` | 18 / 37 | 逆引き、統合試算、除外、表示名、対象外と欠損、グラフ、保存・再生と差分終了コード |
| `e2e/docs-search-spec.test.ts` | 10 / 12 | 偽プロセス、代替経路、無認証、Markdown・raw・切り詰め、横断検索、仕様、オプション異常。既定の文書取得経路は後述 |
| `e2e/exit-codes.test.ts` | 3 / 3 | キー不足、未知コマンド、各実装自身のバージョン |
| `e2e/output-modes.test.ts` | 2 / 2 | plain と table の空白、改行 |
| `e2e/profile-and-dryrun.test.ts` | 5 / 16 | プロファイル、全ページ取得、書き込み前確認、メディア引数、既定プロファイル維持 |
| `e2e/schema-diagram.test.ts` | 9 / 16 | Mermaid、JSON、自己完結 HTML、外部参照、対象範囲、権限、保存済みスキーマ、差分とエラー |
| `e2e/schema-diff.test.ts` | 3 / 3 | 基準ファイルとの比較、差分の有無に応じた終了コード |
| `e2e/schema-pull.test.ts` | 8 / 8 | 形式、単独・複数 API、拡張、インポート形式、別名コマンド |
| `e2e/schema-types.test.ts` | 3 / 3 | ローカル生成、取得と生成の同期、対象 API の限定 |
| `e2e/security-and-input.test.ts` | 15 / 15 | 値域、URL、認証入力、秘密値非表示、詳細の表示範囲、設定ファイルと権限 |
| `e2e/task-command.test.ts` | 5 / 5 | カタログ、候補、JSON と Markdown の手順、未知タスク |
| `e2e/validate-details.test.ts` | 1 / 1 | verbose なしの構造化診断 |

再生時は一時ディレクトリに初期状態を復元し、引数、標準入力、標準出力、標準エラー、終了コードと変更ファイルを照合する。終了コード改変と余分なファイル変更を検出する自己試験も含む。シンボリックリンクのケースは Unix 限定。ファイルモードの検査は `tests/auth.rs` と `tests/analysis.rs` に分けた。

- doctor ではテスト用の時計を注入する。その他の日時は対象フィールドを限定して形式を検査する。版番号は旧版の 0.12.0 と Cargo の版をそれぞれ検査する。
- HTML 内の座標はレイアウト実装の変更に伴い比較対象から外した。文字列、要素、スクリプトの比較は維持し、座標・経路・重なりは `src/schema/graph.rs` で、置換対象の個数は `tests/schema.rs` で検証する。
- 旧テスト名に「bundled MCP runtime」を含むケースでも、実 MCP の起動を避けるため比較用アーカイブには偽プロセスを指定する。Rust の既定経路には組み込み索引と利用者側の検証済み本文キャッシュを使う。初回オフラインで本文を取得できない制約がある。偽プロセスとの一致から本文再配布や実 MCP の動作を推定しない。

## unit

旧 35 ファイルの検証先。Rust の `src/` 内のテストは `cargo test --locked --lib`、`tests/` 内は `cargo test --locked --tests` に含まれる。Python の差分テストは移行比較時のみ使う。

| 旧ファイル | 検証先 | 観点または廃止理由 |
|---|---|---|
| `unit/agent-skill.test.ts` | `tests/discovery.rs`、`src/bin/generate-skill.rs` | 生成元情報、結果不明時の状態確認、チェックインした Skill の一致 |
| `unit/api-client.test.ts` | `tests/http.rs` | 管理 API v1 の POST、課金許可クエリの明示時のみ送信 |
| `unit/api-creation-validation.test.ts` | `src/schema/create.rs`、`tests/schema.rs` | 設定上書き、カスタムフィールド参照、選択肢 ID 長、エラー箇所 |
| `unit/auth-store.test.ts` | `tests/auth.rs`、`migration/auth_compare.py` | 偽キーチェーンによる取得・保存・欠損、service と profile の旧アカウント形式。実 OS の資格情報を使わない |
| `unit/bulk-operations.test.ts` | `src/content/batch.rs` | 4 操作の構造と余分なキー、欠落、エラーの JSON パス |
| `unit/completion-endpoints.test.ts` | `src/schema.rs`、`migration/paths.py` | API 一覧から候補を抽出、重複排除、apiId と id からの補完 |
| `unit/content-client-http-unification.test.ts` | `tests/http.rs`、`migration/http_compare.py` | 一覧・詳細・作成・更新・削除の URL、メソッド、本文、requestId、204 |
| `unit/content-client-runtime-env.test.ts` | `tests/http.rs` | コマンドごとに異なる模擬ストアを指定。旧モジュールを同一プロセスで直接呼ぶ API は公開 CLI の対象外 |
| `unit/content-created-by-client.test.ts` | `tests/http.rs` | createdBy の PATCH とメンバー ID |
| `unit/content-graph.test.ts` | `src/analysis/tests.rs`、`tests/analysis.rs` | ノードと辺、箇所数とコンテンツ数、対象外・不明・欠損、展開済み表示名 |
| `unit/content-list-all.test.ts` | `src/content/read.rs` | ページ間で totalCount が変化した場合の停止 |
| `unit/content-managed.test.ts` | `src/content/layout.rs`、`tests/content_managed.rs` | 正規化、削除指定、マニフェストの更新・削除、旧ハッシュと出力バイト列 |
| `unit/content-meta-client.test.ts` | `tests/http.rs` | 管理 API v1 の一覧と詳細、limit と offset |
| `unit/content-references.test.ts` | `tests/analysis.rs`、`src/analysis/tests.rs`、`tests/contract.rs` | 生 ID、繰り返し定義、参照箇所、除外、置換順、表示名と対象別 entities |
| `unit/content-snapshot-diff.test.ts` | `src/analysis/tests.rs`、`tests/analysis.rs` | 変化なし、追加・削除・改名、移動と順序、対象外、異なるサービス、参照定義、両方 full の条件 |
| `unit/content-snapshot.test.ts` | `src/analysis/tests.rs`、`tests/analysis.rs` | 本文の除外、full、範囲、ゼロと不明、繰り返し、破損検出、オフライン再生 |
| `unit/content-status-client.test.ts` | `tests/http.rs` | status の PATCH と配列形式 |
| `unit/docs-provider.test.ts` | `tests/contract.rs`、`tests/discovery.rs` | ソース選択、Markdown 切り詰めと元の長さ |
| `unit/doctor.test.ts` | `src/analysis/doctor.rs`、`tests/analysis.rs` | 必須値と 0・false、選択肢、欠損参照、重複検査の統合、孤立、期限、ルールと取得フィールド |
| `unit/error-mapping.test.ts` | `src/error.rs`、`tests/http.rs`、`migration/http_compare.py`、`migration/content_compare.py` | HTTP と終了コード、詳細、リトライ可否、適用結果と次の操作 |
| `unit/http-retry.test.ts` | `tests/http.rs`、`migration/http_compare.py` | 429・5xx、打ち切り、診断ログと URL、読み書きのタイムアウト、競合、再送禁止。旧内部ヘッダーの 3 件は後述 |
| `unit/media-client.test.ts` | `tests/http.rs` | 管理 API v2 の一覧・削除、URL と検索条件のエンコード |
| `unit/media-unused.test.ts` | `src/analysis/media.rs` | 画像・入れ子・リッチテキスト、URL 正規化、箇所、未完了、トークンとオフセット、単体形式、ページ失敗 |
| `unit/member-client.test.ts` | `tests/http.rs` | 管理 API v1 のメンバー取得、ID のエンコード |
| `unit/node-version.test.ts` | 本体から廃止 | 起動時の Node バージョン判定 12 件。単一バイナリの実行に Node を使わない。npm 経由の起動は配布テストで別途検証 |
| `unit/operation-risk.test.ts` | `src/content.rs` | API 作成、削除を含む更新操作と未知操作のリスク、理由、確認要否 |
| `unit/schema-convert.test.ts` | `src/schema/convert.rs`、`tests/schema.rs` | JSON Schema draft-07、独自拡張の有無、単一・複数 API |
| `unit/schema-diagram.test.ts` | `src/schema/diagram.rs`、`src/schema/html.rs`、`tests/schema.rs` | 再帰と再利用、繰り返し、外部参照、孤立、同名ラベル、エスケープ、言語切替スクリプト |
| `unit/schema-diff.test.ts` | `src/schema/diff.rs`、`tests/contract.rs` | 同等のスキーマ、API とフィールドの変更 |
| `unit/schema-graph.test.ts` | `src/schema/graph.rs`、`src/schema/html.rs` | 横・縦方向の配置、自己参照、平行辺、外部・孤立 API、参照なし |
| `unit/schema-types.test.ts` | `src/schema/types.rs`、`tests/schema.rs` | インターフェース生成、フィールド欠落の警告 |
| `unit/search.test.ts` | `tests/discovery.rs`、`tests/contract.rs` | 一致度による順位と件数制限 |
| `unit/spec.test.ts` | `tests/discovery.rs`、`tests/contract.rs`、`migration/paths.py` | メタデータ、関連コマンド、確認フラグ、探索のヒント、全パスと登録の一致 |
| `unit/task-workflow.test.ts` | `tests/discovery.rs`、`tests/contract.rs` | 候補、リスク、ガイド、文書参照、削除前の参照確認、書き込み後の再取得 |
| `unit/validation-v2.test.ts` | `src/schema/validation.rs`、`tests/schema.rs` | 型、列挙値、単一選択の文字列と配列、型ヒント、未知フィールド種別 |

### 内部専用の再送制御

旧 `requestWithRetry` は直接呼び出した場合に限り任意ヘッダーを受け取った。全コマンドの呼び出し元は冪等性キーを渡しておらず、CLI にその入力経路もない。そのため旧テストが内部でキーを注入する 3 件（再送の許可、競合の維持、結果不明時に同一キーでの再試行を案内）は対象外とした。Rust では実リクエストにキーを付加しないことを確認し、書き込みが届いてから接続が切れたときの送信回数、競合と結果不明の区別、再実行の危険性を検査する。

## 比較の実行範囲

- `cargo test --locked` が通常の検証。HTTP テストはループバックへのバインドが必要。
- [compare.sh](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/compare.sh) は隔離した旧版アーカイブで元の contract と e2e を再実行する。旧テストの期待値には版番号ごとの検査を適用する。
- [paths.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/paths.py) は基準の 57 パスを列挙し、各成功例と `--retry 11` の拒否を比較する。この共通の異常例に加え、上表の固有の失敗ケースを実行する。
- [content_compare.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/content_compare.py) は模擬ストアと旧版への切り戻しを双方向で確認する。[http_compare.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/http_compare.py) はループバックでメソッド、URL、認証・Content-Type、本文、送信順と回数を比較する。multipart の境界値は各クライアントが生成するので整合性を検査してからパートを比較する。307 の転送は Rust で拒否する。旧版が別のローカルオリジンへ送った偽キーと本文を Rust が転送しないことを別途検査する。
- [auth_compare.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/auth_compare.py) は POSIX の疑似端末と偽の認証ストアを使う。実 OS 別のキーチェーンや別 CPU での実行を保証する試験には含めない。
