# 変更履歴

このプロジェクトにおける注目すべき変更は、このファイルに記録します。

形式は [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) に準拠し、
バージョニングは [Semantic Versioning](https://semver.org/spec/v2.0.0.html) に従います。

## [Unreleased]

### 追加

- エラーJSONに、既存の `code`/`message`/`retryable` に加えて構造化した復旧情報を返すようにした。`outcome`（`not-started` / `failed` / `partial` / `unknown`）、`safeToRepeat`（同じコマンドを再実行しても、既に入っているかもしれない変更を重複させないかどうか）、`nextAction`（`verify-state`、`fix-credentials`、`retry` などの `code` と `message`）の3つ。書き込みのタイムアウトやサーバーエラーは `unknown` で再実行不可とし、読み取り、レート制限、認証・権限・入力の拒否は変更が入っていないことを示す。失敗のあるbulk実行には集計した `recovery` を付け、途中で止まったimportは `outcome: "partial"` と `details.importProgress` でどこまで進んだかを示す。既存フィールドと終了コードは変えていない。生成式Agent Skillにも新しいフィールドを載せ、importのtask guideは実在しない `failed`/`skipped` ではなく実際の `created`/`updated`/`results` を指すように直した。復旧判定はコマンド全体の副作用を基準にし、managed-jsonの作成・更新・削除が入った後の読み戻しやローカル同期の失敗は `partial` として `details.landedOperation` に入った操作を示す。全件が競合で拒否されたbulkは `unknown` ではなく `failed` / `resolve-conflict` に集計する。

### 変更

- README（日英）を短縮し、読み取り専用で試せる入口を追加した（インストール、プロファイル設定、`content doctor` と `media unused` の実行、JSONをAIに渡す流れ）。詳細はドキュメントサイトと `--help` / `spec --json` へ寄せた。
- 生成式のAgent Skillの入口に `media unused` を追加した。
- Agent Skillの終了コード5（ネットワーク・タイムアウト）の案内を、結果が判明していない可能性がある旨に改めた。書き込みの再実行前に状態を確認すること（作成後は一覧で存在確認、更新・削除後は読み戻し）を案内し、実際は成功していた作成を再実行して重複させる余地を減らした。終了コード1（不明なエラー）の案内も、エラー詳細と部分的な結果（bulk/importの部分成功があり得る）を確認し、書き込みは再実行前に状態を確かめる形に改め、終了コード6（競合）は書き込みの繰り返しが安全な場合に限って再試行する案内にした。書き込み系のtask guideには、削除・公開終了・メディア削除の前の参照確認（`content references` / `media unused`）と、実行後の読み戻し確認を追加した。import/bulkのガイドは `results`/`failed`/`skipped` の確認と対象ごとの読み戻しを先に行い、`content doctor` の健全性確認は任意の補助に位置付けた。削除のガイドは、存在確認（`content meta get`）と参照への影響確認（`content references`）を分けた。

### Rust 版のリリース候補

- `0.13.0-rc.1` は未公開。全 57 コマンドを Rust に移植し、実行ファイル名 `microcms`、JSON の `meta.version`、プロファイル、managed JSON、スナップショットの形式を維持した。通常のビルド、テスト、Agent Skill 生成、直接配布版の起動には Node.js が不要になった。
- OS と CPU ごとのアーカイブに実行ファイル、ライセンス、帰属、ビルド元を収録する。npm 版は同じバイナリを optionalDependencies から選び、Node.js で起動する。[移行と旧版への戻し方](./migration/guide.ja.md) と [npm 配布手順](./migration/npm.md) を追加した。
- 文書索引を内蔵した。本文は初回オンライン取得かキャッシュの事前配置が必要。`--source local` ではキャッシュだけを使い、初回オフライン時に本文を取得できない場合はエラーを返す。
- スキーマの HTML 図を Rust で配置するようにした。ノードの位置や経路は旧版と異なる場合がある。

### セキュリティ

- 直接配布版では、従来の Node.js バージョン制約と npm の実行時依存を廃止した。Rust と依存ライブラリの修正は実行ファイルを更新して適用する。npm 経由で導入する場合は Node.js も更新する。
- API 要求のリダイレクトを無効にした。書き込みの応答を確認できない場合は自動再送を行わない。文書パッケージを SHA-512 で検証し、内部のコードを実行せずに本文を読み込む。
- 認証ヘルパーへの `MICROCMS_API_KEY` の継承を止め、API エラーの項目名、文字列、リクエスト ID に含まれるキーを伏せるようにした。`MICROCMS_CONTENT_MOCK_FILE` 設定時にモックが扱えない操作の通信先をローカル API に限定した。
- managed JSON の同期で空の絞り込みを拒否し、全件取得で手元の管理済みレコードを取得できなかった場合は、その API の上書き前に停止する。スナップショットの比較では同じ API 内の ID 重複を拒否する。
- managed JSON の push 前にマニフェストの記録の不整合やレコードのシンボリックリンクを検出して停止する。マニフェストを削除すると更新が新規作成に変わることがあるため、復元してから再試行する。

## [0.12.0] - 2026-12-16

### 追加

- 保存した2つのスナップショットをオフラインで比べて何が変わったかをJSONで報告する `content snapshot diff <before.json> <after.json>` を追加した（読み取り専用）。エンドポイントごとに増えた／減ったコンテンツ（表示名付き）、表示名の変化、増えた／減った参照箇所、繰り返し要素の並び替えで位置だけ変わった参照（`movedReferences`、前後のフィールドパス付き。複数参照の並び替えだけでは変化にならず、移動は `hasDiff` に数える）、増えた／減った参照フィールド、エンドポイントごとと全体の集計を返す。比べるのは両方で走査できたエンドポイントだけで、片方の範囲外や片方で読めなかったエンドポイントは各側の状態と一緒に未比較として残し、コンテンツの増減には数えない。サービスが違うスナップショット同士はエラーになる。既定のスナップショットでは本文やその他のフィールドの編集は検出できず、その旨を `warnings` に明示する。両方とも `--full` の場合は変化したトップレベルフィールド名も出す（値は出さない）。`--exit-code` で差分があるときに終了コード1を返す（`schema diff --exit-code` と同じ作法）。
- `content merge-plan` に `--only-changed` を追加した。`contents` には変更対象のコンテンツだけが入り、`summary` は絞り込み前の全体集計を維持する。絞り込みは新しい `filter`（`{onlyChanged, returnedContents}`）に明示される。JSONには、返却されたbefore/afterに登場する全ID（統合元・統合先以外の参照先も含む）の表示名をエンドポイントごとにネストした `entities` 辞書（`entities[endpoint][contentId]`、各値に `displayName` と `displayNameStatus`）も追加した。解決は取得済みデータと参照索引を優先し、オンラインの追加取得はID指定でまとめて最大限に抑え（リスト上限ごとに分割）、オフラインでは取得しない。解決できないIDは `unknown` のまま残る。既存の項目は変更していない。Agent SkillとREADMEには、`content graph` の `nodes` から統合候補を取り、選ばれた組み合わせを `content merge-plan` で試算する組み合わせ方（どちらも1つのスナップショットからオフライン実行可能）を追加した。
- サービス全体の実データの参照関係をJSONで一覧する `content graph` を追加した（読み取り専用）。走査したコンテンツがノード（エンドポイント、コンテンツID、表示名、入ってくる／出ていく参照箇所数、参照元コンテンツ数）、具体的な参照箇所がエッジ（繰り返し要素の添字付きフィールドパス、配列位置、単一／複数、参照先の表示名と状態）で、エンドポイントごとの集計と、参照されている／いないノード数を含む全体の集計も返す。既定の範囲は全API・公開中コンテンツ全件で件数の上限はなく、確認していないコンテンツを「参照されていない」こととして見せない。範囲を絞る場合は `--endpoints` で明示し、`scope` に対象・走査できたエンドポイント、件数、公開中のみかどうか、`complete` を記録する。読めなかったエンドポイントは件数が `null` のまま未確認として報告し（0件ではない）、集計は走査できた範囲内だけの数。走査できたエンドポイントの公開中コンテンツに無い参照先は `not-found`（`summary.missingTargets`）、未走査エンドポイントの参照先はノードを持たず（`summary.unscannedTargets`）、表示名は展開された参照値に含まれていた場合を除き `unknown`。`--snapshot <file>` でオフラインでも同じグラフを再現でき、参照索引は `content references` / `content merge-plan` と共有する。
- `content references` と `content merge-plan` のJSONに表示名を含めるようにした。対象の `target.displayName`（merge-planでは `fromDisplayName` / `toDisplayName`）と参照元コンテンツごとの `displayName` で、IDだけで判断しなくて済む。表示名はタイトルらしいテキストフィールド（`title` / `name` / `label` / `headline` のみ。他のテキストフィールドは使わないため、本文だけのスキーマでも既定のスナップショットに本文は保存されない）から選び、`content snapshot` が保存するフィールドと同じため、オンラインと `--snapshot` で一致する。表示名が無い場合は常に `null` で、`displayNameStatus` が理由を区別する。`none`（確認したが使える値が無い）、`not-found`（確認したが公開中コンテンツに無い）、`unknown`（確認できなかった）。参照元コンテンツは走査済みなので、その `null` は常に `none`。対象の表示名は取得済みコンテンツや展開された参照値を再利用し、オンラインの追加取得はID指定で最大1回（`--endpoints` で対象が範囲外の場合はスキーマ取得も1回）。取得失敗は分析を失敗させず `unknown` と警告で報告する。既存の項目は変更していない。
- 生成されるAgent Skillに、調査結果の可視化の指針を追加した。目的に応じて見せ方（関係図、逆引き一覧、統合前後の比較、スナップショットから再計算する対話型の選択UI、単体HTML、CIレポート）を選び、未確認のデータを0件として表現せず、選択と実行承認を分け、IDだけで判断させず表示名を補完する、という内容。
- 全API（または `--endpoints` 指定）のスキーマと公開中コンテンツを1つの `content-snapshot/v1` JSONファイルに保存する `content snapshot --out <file>` と、保存したスナップショットからサービスへ取得し直さずに同じ分析をオフラインで再現する `content references` / `content merge-plan` の `--snapshot <file>` を追加した。スナップショットにはサービスドメイン、取得時刻、調査範囲（対象エンドポイント、エンドポイントごとの件数、読めなかったエンドポイントとその理由）を記録するため、未確認と0件は区別される。レコードは既定でID、表示名に使えるフィールド1つ、IDに縮めた参照値だけに絞り、本文はファイルに残らない。`--full` で取得結果そのままを保存できる。ファイルは所有者のみ読み書きできる権限で書く。オフライン分析のJSONはオンラインと同じ形で、由来を `source`（`{kind: "live"}` または `{kind: "snapshot", path, pulledAt, full}`）に明示し、`checkedAt` はスナップショットの取得時刻になる。逆引きと統合試算は、オンライン取得結果からでもスナップショットからでも、同じ参照索引を使って分析するようになった。
- あるコンテンツを参照しているコンテンツを一覧する `content references <endpoint> <contentId>` を追加した。カスタムフィールド・繰り返しフィールド内も含め、具体的なフィールドパス（例: `blocks[0].author`）と配列位置を返す。参照元コンテンツ数と参照箇所数は分けて数え、調査範囲を明示し、スキーマやコンテンツを読めなかったエンドポイントは0件ではなく未確認として報告する。`--endpoints` で調査範囲を絞れ、既定は全APIが対象。
- カテゴリー同士のようなコンテンツの統合を、書き込みなしで試算する `content merge-plan <endpoint> --from <id> --to <id>` を追加した。参照元コンテンツごとに統合前後の参照IDを示し、重複は先に現れた順に一つだけ残す。集計には変更するコンテンツ数、重複が解消される箇所数、統合元を参照し続けるコンテンツ数、統合先を参照するコンテンツ数の変化を含む。`--exclude` で指定したコンテンツは試算でも変更しない。指定は `endpoint:contentId` 形式で、IDだけの指定は全エンドポイントに一致し、複数に一致した場合は警告する。繰り返し要素とカスタムフィールドの値はカスタムフィールド定義と照合するため、同じ繰り返しフィールド内で同じフィールドIDを持ちながら参照先が異なる定義同士を取り違えない。

## [0.11.0] - 2026-12-15

### 修正

- `schema relations` と `schema diagram` が繰り返しフィールドをたどるようにした。実際のスキーマでは、繰り返しフィールドのカスタムフィールド定義は `customFieldIds` 配列（古いエクスポートでは `customFieldCreatedAtList`）で識別されるが、単一定義の `customFieldId` 形式しかたどっていなかったため、繰り返しフィールド内の参照が出力から欠けていた。


### 追加

- `schema relations` で参照元・参照先を検索し、`schema diagram` でMermaidや日本語・英語を切り替えられる検索可能な単体HTMLを生成できるようにした。保存済みスキーマの読み込みと `schema diff --relations-only` による参照の差分確認にも対応した。
- どのコンテンツからも参照されていないメディアを一覧する `media unused` を追加した。マネジメントAPIのメディア一覧を全件取得し、全API（または `--endpoints` 指定）の公開中コンテンツを走査して、画像フィールド、リッチテキスト内のHTML、カスタムフィールドからメディアURLを集め、参照元も保持する。結果は参照あり、未参照候補、走査が一部失敗した場合の unknown を区別し、下書きやmicroCMS外からのみ参照されているメディアも候補として出ることを警告する。
- `content doctor` のルールファイルで、エンドポイントごとに `"orphan": false` と書くことで未参照チェックを止められるようにした。参照されることが前提でないエンドポイント向け。


### 修正

- macOS で、任意依存の `keytar` が使えない場合はシステム標準の `security` コマンドでキーチェーンの API キーを読み書きするようにした。任意のネイティブ依存を入れないインストール方法（mise の npm バックエンドなど）では、キーチェーンに保存したキーが読めず、`auth login` 済みでも「API key is required」で失敗していた。`config doctor` の文言も合わせて更新した。

### セキュリティ

- 2026年12月9日のセキュリティリリースに合わせ、Node.js の対応最小バージョンを 22.24.0、24.24.0、26.15.0 に引き上げた。起動時の案内は同じ最小バージョン表から生成する。

## [0.10.0] - 2026-12-11

### 追加

- 既存コンテンツの健全性を読み取り専用でチェックする `content doctor` を追加した。チェックは各 API のスキーマから自動導出する（必須フィールドの空、スキーマの選択肢にないセレクト値、参照切れ、ユニークフィールドの重複、どこからも参照されていないコンテンツ）。サービス固有のルール（追加の必須フィールド、ユニークキー、状態の滞留検出）は `--rules` の JSON ファイルで渡せる。検出結果は JSON ペイロードのデータとして返り、完走した実行は成功として終了する。

### 修正

- `content doctor` が、エンドポイントのスキーマを取得できない場合（マネジメントAPI権限のない API キーなど）に全体を失敗させなくなった。そのエンドポイントのスキーマ由来チェックは警告付きでスキップし、ルールによるチェックは実行する。エンドポイントの自動発見自体が失敗した場合は、明示的に渡す方法をエラーで案内する。
- `api create --dry-run` で選択肢 ID がちょうど 10 文字か検証するようにした。カスタムフィールド内の選択フィールドも対象とする。

### セキュリティ

- 2026年11月のセキュリティリリースに合わせ、Node.js の対応最小バージョンを
  22.23.5、24.22.3、26.13.1 に引き上げ、CIの対象バージョンと起動時チェックを更新した。
  Node.js 本体は CLI とは別に更新する必要がある。

## [0.9.0] - 2026-10-22

### 変更

- 対応する Node.js を各系列の修正版 22.23.4 以降、24.22.1 以降、26.12.1 以降に変更した。Node.js 20 の対応を終了し、CI で3系列を検証する。
- 対象外の Node.js では CLI 起動時にエラーを返すようにした。Node.js 本体は CLI と別に更新する必要があることを明記した。
- npm audit の検出事項を解消するため、lockfile の依存関係と oxfmt を更新した。

## [0.8.0] - 2026-09-05

### 追加

- microCMS Management API の API作成に対応する `api create` コマンドを追加した。公式の作成 payload、基本設定の補完・上書き、追加料金許可、dry-run、JSON 出力を扱う。

### テスト

- API 作成のバリデーション、リクエスト、コマンドメタデータ、dry-run ワークフローを対象とした unit / e2e / contract テストを追加した。

## [0.7.4] - 2026-05-17

このリリースでは、direct content write の dry-run を本実行の予測として信頼しやすくすることを主眼にした。
従来は `content create/update --dry-run` が `.ok == true` を返しても、validation・select 正規化・API error details の扱いが
本実行と揃っていないため、後続の本実行で 400 になるケースがあった。

### 変更
- `content create/update --dry-run` で、取得できる場合は API schema による payload 検証を行うようにした。
- direct write の dry-run で、ユーザーが渡した元の `payload` と、本実行時に microCMS へ送る `normalizedPayload` の両方を返すようにした。
- schema metadata に string 型ヒントが含まれる single select でも、単一要素の配列 payload を受け付けるようにした。
- JSON mode の API error で、取得できる場合は microCMS の response body を `--verbose` なしでも `error.details` に含めるようにした。
- direct write dry-run の契約と JSON API error details の挙動を README / README.ja に追記した。

### テスト
- dry-run 成功と本実行がズレるフィードバックケースに対する回帰テストとして、direct content dry-run validation、dry-run の normalized payload 出力、string 型ヒント付き single select 配列、JSON API error details を追加した。

## [0.7.3] - 2026-03-13

### 変更
- single select フィールドの CLI payload 検証で `"value"` と `["value"]` の両方を受け付けるようにしつつ、managed-json 上の保存形式は string のまま維持するようにした。
- `content create/update/import/bulk/push --execute` の書き込み実行前に、schema が取得できる場合は single select を microCMS API 互換の配列 shape へ正規化するようにした。
- README / README.ja に、managed-json・validate・execute をまたぐ single select 正規化の挙動を追記した。

### テスト
- single select を含む managed-json push 実行と direct content update の回帰テストを追加した。

## [0.7.1] - 2026-03-12

### 追加
- managed-json ベースのファイル運用向け first cut として、`content pull` / `content verify` / `content push` / `content sync-status` を追加した。

### 変更
- list API 向けに managed-json の正規化/manifest 管理を追加し、README / README.ja に first cut の制約を反映した。
- `npm pack` / `npm publish` のたびに最新の `dist` を含めるため、`prepack` で build を必ず実行するようにした。

### テスト
- managed-json ワークフローと、そのコマンド仕様公開を対象とした unit/e2e/contract テストを追加した。

## [0.6.0] - 2026-03-04

### 追加
- `task` コマンド群（`task list` / `task suggest` / `task guide`）を追加し、エージェント/CI向けにタスク起点の実行候補提示と runbook 出力を提供するようにした。
- 操作リスクメタデータ（`requiresConfirmation` / `riskLevel` / `confirmationReason`）を追加し、書き込み系 dry-run 出力および `content import` / `content bulk` の結果に含めるようにした。
- 日本語版の変更履歴ミラー（`CHANGELOG.ja.md`）を追加し、Contributor 向けの言語運用方針を整理した。

### 変更
- `validate`、`content import`、`content bulk` の payload 検証失敗時に、JSON モードでは常に詳細診断（`error.details`、`issues` を含む）を返すようにした。
- payload バリデーション結果に構造化された `issues`（`field` / `path` / `reason` / `expected` / `actual`）を追加し、失敗メッセージを簡潔な要因サマリ付きに改善した。
- `task` コマンド群の追加に合わせて、シェル補完およびコマンド仕様（`spec`）の公開メタデータを更新した。
- README / README.ja のコマンド例を更新し、task workflow helper の利用例を追加した。

### テスト
- 操作リスクポリシーと task workflow のランク付け/guide生成に対する unit テストを追加した。
- `task` コマンドと、dry-run 確認メタデータ契約を検証する agent workflow シナリオの e2e テストを追加した。

## [0.5.0] - 2026-03-01

### 追加
- `schema pull --format json-schema` を追加し、microCMS の API スキーマを JSON Schema（draft-07）として出力できるようにした。
- `schema pull --include-extensions` を追加し、`x-microcms-*` 拡張メタデータを含む JSON Schema を出力できるようにした。
- `@mrmtsu/microcms-schema-adapter` を依存に追加し、CLI から直接 JSON Schema 変換を利用できるようにした。
- `schema pull` 向けの e2e テスト、および schema adapter 連携の unit テストを追加した。
- `skills/mcms-cli/references/*` を追加し、セットアップ・安全運用・bulk/import・docs/search の手順をリファレンスとして分割した。

### 変更
- `schema pull --format` の入力検証を追加し、不正値は `INVALID_INPUT` として明示的に失敗させるようにした。
- `spec --json` の `schema pull` オプション定義を更新し、`--format <format>` と `--include-extensions` を公開仕様に反映した。
- `skills/mcms-cli/SKILL.md` を簡潔化し、詳細手順を `references/` 配下へ委譲する構成に整理した。

## [0.4.0] - 2026-02-28

### 追加
- `content export` コマンドを追加し、JSON/CSV 出力と `--all` によるエンドポイント一括エクスポートに対応した。
- `content import` コマンドを追加し、`--upsert`、`--interval`、スキーマベースのバリデーションに対応した。
- `content diff` コマンドを追加し、`--draft-key` を使って公開コンテンツと下書きコンテンツを比較できるようにした。
- `content bulk` コマンドを追加し、JSON 操作ファイルによる `create` / `update` / `delete` / `status` の一括実行に対応した。
- `schema diff` コマンドを追加し、baseline とリモートスキーマの比較、および CI 用の `--exit-code` に対応した。
- `types sync` コマンドを追加し、スキーマ取得と TypeScript 宣言生成を1ステップで実行できるようにした。
- `content bulk --validate-payload` オプションを追加し、bulk 実行時に明示的にスキーマ検証を有効化できるようにした。

### 変更
- `content bulk --dry-run` は API アクセス不要で操作ファイル構造のみ検証するようにし、payload/schema 検証は `--validate-payload`（または `--strict-warnings`）指定時のみ実施するようにした。
- `content bulk` に明示的な `--stop-on-error`（デフォルト動作）を追加し、`--stop-on-error` と `--continue-on-error` の競合指定を拒否するようにした。
- `content export --all` で object API をスキップし、`skipped` メタデータとして報告するようにした（list 型エンドポイントの出力に集中）。
- `content import` / `content bulk` は非 JSON モードで進捗行を出力するようにした。
- 新規コマンド・オプション公開に合わせて、コマンド仕様と補完メタデータを更新した（`content export/import/diff/bulk`, `schema diff`, `types sync`, `content bulk --validate-payload`）。

### 修正
- `content import` のバリデーションエラーメッセージを修正し、dry-run 失敗と非 dry-run の payload 検証失敗を区別できるようにした。
- `content bulk --dry-run` でスキーマ検証を実行した際の request-id 伝播を改善した。

### テスト
- `content export` / `content import` / `content bulk` / `content diff` / `schema diff` / `types sync` の e2e カバレッジを追加・拡張した。
- 新規追加コマンド・オプション（`--stop-on-error`, `--validate-payload`, `types generate --endpoints` など）に対する contract/spec アサーションを追加した。

## [0.3.1] - 2026-02-27

### 追加
- `src/core/api-field-utils.ts` を追加し、スキーマ/型生成と payload バリデーションで共有する API field 抽出・kind 正規化・許可値解析を集約した。
- `content list --all` の安全チェックを追加した（`totalCount` 不整合検出、マージ上限の安全値、ページ上限エラー）。
- Content API HTTP パス統一、`--all` 安全動作、mock file 解決の実行時環境切替、verbose/non-verbose リトライログ挙動に関するテストを追加した。

### 変更
- Content API 操作（`list/get/create/update/delete`）を内部 HTTP レイヤー（`requestJson`）へ統一し、`microcms-js-sdk` の実行時経路を撤廃した。
- コマンド action ハンドラを共有 command-context 配線の型付きシグネチャへリファクタリングし、`actionArgs[...] as ...` パターンを削減した。
- 環境オーバーライド値（`MICROCMS_*_BASE_URL`, `MICROCMS_CONTENT_MOCK_FILE`）を `RuntimeContext` ベースの実行時解決へ移し、テスト容易性と一貫性を向上させた。
- prompt API key 入力を Node の readline キープレス処理で簡素化しつつ、TTY での no-echo 挙動を維持した。
- 型生成が主目的の場合に `wato787/microcms-cli` を案内する README ガイダンスを追加した。

### 修正
- content 操作における delete レスポンス整形を標準化し、JSON エンベロープ互換性を保ちながら request-id 伝播を維持した。
- 意図的に握りつぶすエラー（version 解決フォールバック、keychain 失敗、mock store 読み取りフォールバック）の verbose 診断を改善した。

## [0.3.0] - 2026-02-23

### 追加
- 管理メタデータ取得のための `content meta list` / `content meta get` コマンドを追加した。
- 管理ステータス遷移（`PUBLISH` / `DRAFT`）のための `content status set` コマンドを追加した。
- Management API v2 経由で URL 指定削除を行う `media delete` コマンドを追加した。
- Management API でメンバー詳細を取得する `member get` コマンドを追加した。
- コンテンツ作成者を変更する `content created-by set` コマンドを追加した。

### 変更
- 新しい `content` / `media` / `member` サブコマンドをシェル補完スクリプトに反映した。
- 新規管理操作に合わせて、コマンド仕様および README の例（英日）を拡張した。

### テスト
- `content meta`, `content status`, `content created-by`, `media delete`, `member get` の unit テストを追加した。
- 新規コマンド公開、dry-run 挙動、入力検証を対象に e2e/contract/spec テストを拡張した。

## [0.2.3] - 2026-02-23

### 変更
- `package.json` の discoverability メタデータ（description, keywords, homepage/repository/bugs）を改善した。
- README/README.ja の見出しと導入を整理し、プロジェクト名と導線を明確化した。
- 公式/非公式、インストール経路、命名差分に関する FAQ セクションを英日両 README に追加した。

## [0.2.2] - 2026-02-21

### 追加
- Management API 経由でメディア一覧を取得する `media list` コマンドを追加した。

### 変更
- 開発/CI 向けに `oxlint` / `oxfmt` ベースの `lint` と `format:check` ワークフローを追加した。
- CI が `typecheck` / `test` / `build` 前に `lint` / `format:check` を実行するようにした。

### 修正
- `.gitattributes` で LF 正規化を強化し、クロスプラットフォームでの整形チェック失敗を防止した。

## [0.2.1] - 2026-02-20

### 修正
- Windows で docs MCP コマンド上書き時に JavaScript MCP コマンドを `node` 経由で実行するように修正した。

## [0.2.0] - 2026-02-20

### 追加
- 公式ドキュメントのメタデータ参照用 `docs list` コマンドを追加した。
- 公式ドキュメント本文（Markdown）取得用 `docs get` コマンドを追加した（MCP ソース）。
- CLI 仕様/ドキュメント参照を横断検索できる `search` コマンドを追加した。
- CLI 機能を機械可読で出力する `spec` コマンドを追加した。
- ドキュメント系コマンドに `--source auto|mcp|local` を追加し、自動フォールバック警告を提供するようにした。
- `microcms-document-mcp-server` を同梱し、追加セットアップなしで docs/search を利用可能にした。
- `docs` / `search` / `spec` を API key / service domain 設定なしで実行可能にした。

### 修正
- 改行区切り JSON メッセージを使うサーバーに対する docs/search/spec の MCP トランスポート互換性を改善した。

## [0.1.0] - 2026-02-19

### 追加
- microCMS 向け非公式 `mcms-cli` の初回リリース。
- 安定した `--json` 出力契約と決定的な終了コード。
- プロファイルベース認証解決（`auth profile list|add|use|remove`、グローバル `--profile`）。
- 安全な認証入力オプション（`--api-key-stdin`, `auth login --prompt`）と keychain 保存対応。
- `content list --all` のページネーション統合モード。
- 書き込み操作向け `--dry-run`。
- `--retry` / `--retry-max-delay` と `Retry-After` 対応のリトライ/バックオフ制御。
- 人間向け出力モード（`--plain`, `--table`, `--select`）。
- 動的 endpoint 候補付きシェル補完インストール/アンインストール（`completion install|uninstall`）。
- トラブルシューティング用 `config doctor` コマンド。
- スキーマ取得と型生成コマンド（`schema pull`, `types generate`）。
- 強化されたスキーマ対応 payload バリデーション。
- OSS 向けコミュニティ/セキュリティ文書（`CONTRIBUTING.md`, `SECURITY.md`, issue/PR templates）。

### 修正
- 不正な env/config 入力経路でも `--json` エラーエンベロープと終了コードの安定性を維持した。
- `auth login --profile` が `defaultProfile` を暗黙変更しないよう修正した。
- 不正なローカル設定 JSON を黙って上書きせず、即時失敗するようにした。
- ドキュメント/インストール例を package 名（`@mrmtsu/mcms-cli`）とコマンド命名に整合させた。
