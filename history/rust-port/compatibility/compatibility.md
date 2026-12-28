> **歴史資料** [互換検証時点のソース](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/) に対応する記録です。現行版の操作・配布手順は [README](../../../README.ja.md) を参照してください。

# TypeScript 版との互換性

比較元は公開版に #90 と #91 を加えた `e731cb05217e9088a27fa0724c2b1ec0b4bb80d2`。
比較対象は `0.13.0-rc.1`。ここに挙げる変更は CLI の挙動であり、microCMS の製品仕様を示すものではない。

## 変更点と確認方法

| 場面 | 旧版の例 | Rust 版の例と理由 | 影響と試験 |
|---|---|---|---|
| 版の取得 | `spec --json` の `data.version` は `0.12.0` | `0.13.0-rc.1`。実際にビルドした版を返す | `meta.version` は両版とも `0.x`。版ごとに期待値を検査してから比較する。[paths.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/paths.py)、[discovery.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/discovery.rs) |
| 実行環境 | Node の最低パッチ版を起動時に検査 | 直接配布物にはこの処理がない。npm 版だけが薄い Node ランチャーを経由する | npm の optionalDependencies を省いた環境では再導入方法を案内する。[no-node.sh](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/scripts/no-node.sh)、[pack.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/npm/pack.py) |
| 資格情報 | keytar がなく macOS でもない環境では `config doctor` が keytar 導入を勧めた | OS のストアや `--api-key-stdin`、Linux では `secret-tool` を案内する。macOS は security、Windows は Credential Manager を直接使用する | 保存先の名前は `mcms-cli` と `profile:work` または `service:mock` の組み合わせを維持。ストアの有無によって available と警告は変わる。[auth_compare.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/auth_compare.py)、[auth.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/auth.rs) |
| 文書一覧 | `docs list --source local --json` は空の一覧 | 0.2.5 の索引から85件。入れ子の1件も正確なパスで取得可能 | オフラインの一覧と検索が利用可能。空の一覧を前提にした呼出元は件数を確認する。[discovery.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/discovery.rs)、[check_docs.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/check_docs.py) |
| 文書本文 | 依存パッケージに同梱されたサーバーから `docs get` が本文を取得 | 本文の再配布許諾は確認できず、利用者の初回取得時に固定 tarball の SHA-512 を検証。未取得かつオフラインなら終了2とキャッシュ案内 | [事前準備](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/guide.ja.md) が必要。既存の `sourceResolved: "mcp"` はデータソース名として維持する。通常はプロセスを起動しない。明示した外部コマンドが JS の場合だけ Node が必要。[contract.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/contract.rs) の偽プロセス、[check_docs.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/check_docs.py) |
| 転送 | 307 を受けた旧版の GET と POST が別のループバック先へ進んだ | 3xx は追跡しない。資格情報と書き込み本文の転送を防ぐ | 自動転送を前提にしない。POST は `outcome: "unknown"` と `safeToRepeat: false`。確認してから再実行する。[http_compare.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/http_compare.py) |
| キーの扱い | API がキーをエラー本文やリクエスト ID に含めると、その値が出力に残り得た | エラーの項目名、文字列、成功時を含むリクエスト ID のキーを `[redacted]` に置き換える。再試行診断の URL からクエリを除き、認証ヘルパーの環境から `MICROCMS_API_KEY` を除く | 成功時のコンテンツやエクスポートしたファイル自体には引き続き注意する。[http.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/http.rs)、[auth.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/auth.rs) |
| モック | `MICROCMS_CONTENT_MOCK_FILE` で扱えない操作は通常の API に送信し得た | 追加の API 通信は `127.0.0.1` と `localhost` のみ許可する | テストでは API のベース URL と認証ヘルパーを個別に設定する。文書の取得は別経路。[client.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/src/client.rs)、[SECURITY.md](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/SECURITY.md) |
| 管理ファイル | 外部の ID をファイル名に組み立て、移動先が既存でも上書きし得た | `../escaped`、区切り文字やコロンを含む名前、管理ファイルのリンク、作成後に別のローカル記録と衝突する ID を拒否する。`_manifest.json` の `records` の型や ID、件数が不正な場合は終了2で停止する | 対象ファイルを確認し、修復する。作成済みなら `landedOperation` を確認し、重複作成を避ける。[layout.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/src/content/layout.rs)、[content_managed.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/content_managed.rs) |
| 同期対象 | 空の ID 指定などが全件に拡大し、全件取得後に消えた ID のファイルが新規作成候補になり得た | 明示的な空指定や全件取得での管理済みローカルレコードの欠落は終了2。後者は該当 API の保存前に停止 | `content sync-status` と別ディレクトリの取得結果を照合する。[回帰試験](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/content_managed.rs) |
| スナップショット | 同一 API 内で ID が重複すると後の値が前の値を隠し得た | ファイル入力は終了2。取得時の重複はその API を未確認として扱う | 更新が落ち着いた時点で再取得する。[試験](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/src/analysis/tests.rs) |
| スキーマ図 | dagre が HTML 内のノード座標と経路を生成 | Rust の配置処理で横長・縦長の SVG を生成。座標、曲線、図全体の寸法が変わる | ラベル、順序、参照、エスケープ、操作スクリプトを保持。座標だけを検証後に置換する。[schema.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/schema.rs)、[graph.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/src/schema/graph.rs) |
| 文字コード | Node が OS 引数を文字列へ変換 | UTF-8 として解釈できない引数は、値を表示せず終了2。JSON では INVALID_INPUT | 引数の文字コードを確認する。[auth.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/tests/auth.rs) |
| 端末の整形 | Node の `util.inspect` が幅に応じて折り返した | Rust で色とインデントを描画する | 複雑な入れ子や大きな配列では折り返しや色の位置まで同じとは限らない。機械処理は `--json` を使う。[output.rs](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/src/output.rs)、[paths.py](https://github.com/mrmtsu/mcms-cli/blob/3a8d4ce05db2ff296eb0c0803745cbdf1906e27c/migration/paths.py) |

## 維持した境界

- 引数なしのトップレベルは終了2。例として `--json --verbose` だけなら
  `error.details.commanderCode` は `commander.help`。一部のサブコマンドの
  引数解析失敗は従来どおり終了1で、`--json` 指定時には出力が空になる。
  補完の `completion endpoints` はシェル用のテキストを返す。
- `--exit-code` 付きの差分検出や一部の bulk 結果では `ok: true` でも終了0とは限らない。
  終了コード、出力先、`ok`、処理別の結果を個別に検査する。
- `content push` は `--execute` を付けない状態で計画を返す。`_manifest.json` 自体がない場合は
  新規の作業ディレクトリとして扱うため、修復目的でマニフェストを削除しない。
- API が書き込みを受理した直後の切断、結果不明のタイムアウト、取り込みの途中停止、
  全件競合、更新後の読み戻し失敗を区別する。終了コードだけで再実行しない。
  旧版に戻しても、不確定な書き込みの状態は変化しない。
- POSIX の一時ディレクトリで profile、設定の権限、managed JSON、snapshot の読み書きを確認した。
  [旧61テストファイルとの対応](test-map.md) と [実行結果・未実行環境](results.md) を参照。
