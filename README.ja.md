# mcms-cli

[English](./README.md) | 日本語

> 非公式プロジェクトです。このCLIは microCMS 公式とは無関係であり、承認・運営されていません。

`--json` の安定出力と終了コード設計を備えた、microCMS向けの AI/CI フレンドリー CLI です。

## 命名の整理

- GitHub リポジトリ名: `mcms-cli`
- npm パッケージ名: `@mrmtsu/mcms-cli`
- 実際に実行するコマンド名: `microcms`
- ローカル保存時の識別子（configディレクトリ / keychain service）: `mcms-cli`

`microcms` を実行コマンド名にしているのは可読性のためです。  
非公式であることは README 先頭に明記しています。

## インストール

Node.js 22.24.0 以降の 22.x、24.24.0 以降の 24.x、または 26.15.0 以降の 26.x が必要です。Node.js 本体の脆弱性修正を適用するには、CLI とは別に Node.js を更新してください。

```bash
npm i -g @mrmtsu/mcms-cli
# or
npx @mrmtsu/mcms-cli --help
```

## まず試す（読み取り専用）

mcms-cli はコンテンツ運用の状態を JSON で返し、画面は利用者や AI が自由に作る、という考え方で作られています。最初は書き込みを一切せず、読み取り専用のチェック2件から試せます。前提は「インストール」に書いた対応バージョンの Node.js と、bash や zsh などのシェルです。

1. インストールする（どちらか一方）

```bash
npm i -g @mrmtsu/mcms-cli
```

```bash
# mise を使う場合はこちら
mise use -g npm:@mrmtsu/mcms-cli
```

```bash
microcms --version   # 例: 0.12.0 のようにバージョンが表示されれば成功です
```

2. プロファイルを設定する

`<service-domain>` は、サービスの URL `https://<service-domain>.microcms.io` の `<service-domain>` 部分です。`my-service` は任意のプロファイル名です。API キーは microCMS の管理画面で発行し、書き込み権限のないものを推奨します。以下の2件には、コンテンツの取得（GET）と、マネジメント API の API 一覧・スキーマ取得・メディア一覧の権限が必要です。

```bash
microcms auth profile add my-service --service-domain <service-domain> --set-default --json
# profile add は service domain のみ保存します。API キーは login で保存します（入力は表示されません）。
microcms auth login --profile my-service --prompt --json
microcms auth status --json
```

`auth status` の出力で `"apiKeyAvailable": true` になっていることを確認してください。`false` の場合（keychain のない環境では login がキーを保存できません）は、環境変数でキーを渡します。次のコマンドはキーを表示せずに読み取るため、シェル履歴にも残りません。

```bash
read -s MICROCMS_API_KEY && export MICROCMS_API_KEY
microcms auth status --json   # apiKeyAvailable: true を再確認
```

3. 読み取り専用でチェックする

```bash
# 必須フィールドの空、参照切れ、未参照コンテンツなどの健全性チェック
microcms content doctor --profile my-service --json > doctor.json
# 公開中コンテンツから参照されていないメディアの候補
microcms media unused --profile my-service --json > media-unused.json
```

どちらもサービスへ書き込みません。実行後は、2つのファイルが空でなく、先頭付近に `"ok": true` があることを確認してください。失敗した場合はエラーが画面（stderr）に表示され、ファイルは空のまま残ります。空のファイルを次の手順で AI に渡さないでください。

結果の読み方はコマンドごとに違います。`content doctor` は `summary`（errors / warnings / infos の件数）と、エンドポイントごとの `checked` / `totalCount` で、どこまで確認できたかを見ます。`media unused` は `scope`（走査した範囲と `complete`）と `warnings`、`summary.unknown`（確認できなかった件数）を見ます。確認できなかったものは 0 件ではなく未確認として報告されます。また、`media unused` が走査するのは公開中コンテンツだけなので、下書きや microCMS 外からのみ参照されているメディアも候補に残ります。その旨の警告は常に出ますが、想定内のものです。

4. 結果の JSON を AI に渡して運用画面を作らせる

JSON にはコンテンツやメディアの情報が含まれます。AI やチームに渡す前に、共有してよい範囲か確認してください。そのうえで、2つのファイルがあるディレクトリで AI を起動し、例えば次のように頼みます。

```text
カレントディレクトリの doctor.json と media-unused.json を読んで、指摘と
未参照メディア候補を確認できる画面を、単一の HTML ファイルとして作ってください。
- どちらかが空、または ok が false の場合は、画面を作らずその旨を報告してください
- warnings や unknown は 0 件として扱わず、確認できなかったものとして表示してください
- 画面での選択は確認用です。削除や変更は実行しないでください
```

## Agent Skill

このリポジトリには、リポジトリ内の source から生成される Agent Skill `skills/mcms-cli/SKILL.md` を同梱しています。
この skill は open Agent Skills format に従っており、npm パッケージにも含めて配布します。

```bash
npx skills add mrmtsu/mcms-cli --skill mcms-cli
```

開発時:

```bash
npm run skill:generate
npm run skill:check
```

## FAQ

### これは microCMS 公式の CLI ですか？

いいえ。これは非公式のコミュニティ製プロジェクトで、microCMS 公式とは無関係です。

### 最短でインストールするには？

`npm i -g @mrmtsu/mcms-cli` を実行し、`microcms --help` で確認できます。

### `mcms-cli` / `@mrmtsu/mcms-cli` / `microcms` の違いは？

`mcms-cli` はリポジトリ/ローカル識別子、`@mrmtsu/mcms-cli` は npm パッケージ名、`microcms` は実行コマンド名です。

## 認証

現状は API キー認証のみです（OAuth は未対応）。

```bash
# CI / 非対話実行の推奨:
export MICROCMS_SERVICE_DOMAIN=<service-domain>
export MICROCMS_API_KEY=<api-key>

# 任意: named profile
microcms auth profile add <profile-name> --service-domain <service-domain> --set-default
microcms auth profile list --json
# 注意: profile add は service domain のみ保存します。API キーは別途 login が必要です。
printf '%s' '<api-key>' | microcms auth login --profile <profile-name> --api-key-stdin

# キーチェーン保存:
printf '%s' '<api-key>' | microcms auth login --service-domain <service-domain> --api-key-stdin
# TTY 対話入力（非表示）:
microcms auth login --service-domain <service-domain> --prompt
microcms auth status --json
```

API キー解決順:
1. `--api-key` / `--api-key-stdin`
2. `MICROCMS_API_KEY`
3. 選択中 profile の OS キーチェーン
4. 解決済み service domain の OS キーチェーンエントリ

service domain 解決順:
1. `--service-domain`
2. `MICROCMS_SERVICE_DOMAIN`
3. config の選択 profile（`--profile`, `MICROCMS_PROFILE`, default profile）
4. config ファイル値（`$XDG_CONFIG_HOME/mcms-cli/config.json`）

## コマンド

### API 操作

```bash
microcms api list --json
microcms api info <endpoint> --json
microcms api schema inspect <endpoint> --json
microcms api schema export <endpoint> --out <endpoint>-api-schema.json --json
microcms api create --file api-schema.json --dry-run --json
microcms api create --file api-schema.json --json
microcms member get <memberId> --json

microcms content list <endpoint> --json
microcms content list <endpoint> --all --json
microcms content get <endpoint> <id> --json
microcms content pull <endpoint> --all --out managed-content --format managed-json --json
microcms content verify <endpoint> --dir managed-content --only-changed --json
microcms content push <endpoint> --dir managed-content --json
microcms content push <endpoint> --dir managed-content --execute --json
microcms content sync-status <endpoint> --dir managed-content --json
microcms content meta list <endpoint> --json
microcms content meta get <endpoint> <id> --json
microcms content status set <endpoint> <id> --status PUBLISH --json
microcms content created-by set <endpoint> <id> --member <memberId> --json
microcms content create <endpoint> --file payload.json --json
microcms content create <endpoint> --file payload.json --dry-run --json
microcms content update <endpoint> <id> --file payload.json --json
microcms content delete <endpoint> <id> --json
microcms content diff <endpoint> <id> --draft-key <draftKey> --json
microcms content export <endpoint> --out backup/notes.json --json
microcms content export <endpoint> --out backup/notes.csv --format csv --json
microcms content export --all --out backup/ --json
microcms content import <endpoint> --file backup/notes.json --json
microcms content import <endpoint> --file backup/notes.json --dry-run --json
microcms content import <endpoint> --file backup/notes.json --dry-run --strict-warnings --json
microcms content import <endpoint> --file backup/notes.json --upsert --interval 200 --json
microcms content bulk --file operations.json --json
microcms content bulk --file operations.json --dry-run --json
microcms content bulk --file operations.json --dry-run --validate-payload --json
microcms content bulk --file operations.json --dry-run --strict-warnings --json
microcms content bulk --file operations.json --stop-on-error --json
microcms content bulk --file operations.json --continue-on-error --json

microcms media list --json
microcms media list --limit 20 --image-only --file-name logo --json
microcms media list --token <token> --json
microcms media upload <path> --json
microcms media upload <path> --dry-run --json
microcms media delete --url <media-url> --json
microcms media unused --json
microcms validate <endpoint> --file payload.json --json
microcms content doctor --json
microcms content doctor <endpoint> --rules doctor-rules.json --json
microcms content references categories <contentId> --json
microcms content merge-plan categories --from <id> --to <id> --json
microcms content snapshot --out snapshot.json --json
microcms content references categories <contentId> --snapshot snapshot.json --json
microcms content merge-plan categories --from <id> --to <id> --snapshot snapshot.json --json
microcms content graph --json
microcms content graph --snapshot snapshot.json --json
microcms content snapshot diff before.json after.json --json
```

- `media unused` は、公開中コンテンツから参照されていないメディアを候補として一覧します（読み取り専用）。走査できた範囲は `scope`、確認できなかったエンドポイントは未確認として `warnings` と `summary.unknown` に残ります。下書きや microCMS 外からのみ参照されているメディアも候補に残るため、削除の判断材料としてそのまま使わず、候補の確認に使ってください。
- `content export --all` は list API を対象にエクスポートし、object API はスキップします。
- `content pull` / `content verify` / `content push` / `content sync-status` は、file-based なコンテンツ運用向け managed-json first cut です。
- managed-json v1 は list API のみ対応です。object API、media 同期、hooks/revalidate、自動マージは対象外です。
- `content push` はデフォルトで verify のみ行い、remote 書き込みは `--execute` 指定時だけ行います。
- `content doctor` は既存コンテンツの健全性を読み取り専用でチェックします（必須フィールドの空、スキーマ選択肢にないセレクト値、参照切れ、ユニークフィールドの重複、どこからも参照されていないコンテンツ）。チェックは各 API のスキーマから自動導出され、サービス固有のルール（追加の必須フィールド、ユニークキー、状態の滞留検出）は `--rules` の JSON ファイルで渡せます。参照されることが前提ではないエンドポイントでは、ルールファイルでそのエンドポイントに `"orphan": false` を書くと、未参照チェックだけを止められます。
- `content references <endpoint> <contentId>` は、あるコンテンツを参照している公開中コンテンツを、カスタムフィールド・繰り返しフィールド内も含めた具体的なフィールドパスと配列位置付きで一覧します。参照元コンテンツ数と参照箇所数は分けて数え、読めなかったエンドポイントは0件ではなく未確認として報告します。`content merge-plan <endpoint> --from <id> --to <id>` は、カテゴリー同士のような統合を書き込みなしで試算します。コンテンツごとの統合前後の参照ID、重複の解消、`--exclude endpoint:contentId` による例外指定に対応します（IDだけの指定は全エンドポイントに一致します）。`--only-changed` を付けると `contents` には変更対象のコンテンツだけが入り、`summary` は絞り込み前の全体集計のままです。絞り込みは `filter`（`{onlyChanged, returnedContents}`）に明示されるため、短い一覧を全体の結果と読み違えることはありません。どちらのコマンドも、IDだけで判断しなくて済むよう表示名を含みます。対象の `target.displayName`（merge-planでは `fromDisplayName` / `toDisplayName`）と、参照元コンテンツごとの `displayName` です。表示名はタイトルらしいテキストフィールド（`title` / `name` / `label` / `headline` のみ。他のテキストフィールドへは落とさないため、本文フィールドが表示名になることはありません。スナップショットが保存するフィールドと同じ）から選びます。表示名が無い場合は省略せず常に `null` で、理由を `displayNameStatus` で区別します。`resolved`（解決できた）、`none`（確認したが使える表示名の値が無い）、`not-found`（確認したが公開中コンテンツに無い）、`unknown`（確認できなかった。例: スナップショットの範囲外のエンドポイント）です。参照元コンテンツは走査済みなので、その `null` は常に `none` を意味します。対象の表示名は取得済みコンテンツや展開された参照値から取れる場合はそれを使い、オンラインで取れない場合だけID指定の追加取得をまとめて行います（`--endpoints` で対象エンドポイントが走査範囲外の場合はスキーマ取得も1回）。取得に失敗しても分析自体は失敗させず、`unknown` と警告で報告します。merge-planはさらに、返却されたbefore/afterに登場する全ID（統合元・統合先以外の参照先も含む）の表示名を、エンドポイントごとにネストした `entities` 辞書（`entities[endpoint][contentId]`、各値に `displayName` と `displayNameStatus`）で返します。表示名のために追加の取得は要りません。オフライン実行ではスナップショット内だけで解決し、範囲外のIDは `unknown` になります。統合候補を提示する場合は、`content graph` の `nodes` を対象エンドポイントで絞り、`referencingContents` や `incomingEdges` で並べて候補にし、選ばれた組み合わせを `content merge-plan` で試算します。どちらも1つのスナップショットからオフラインで実行できます。
- `content snapshot --out <file>` は、全API（または `--endpoints` 指定）のスキーマと公開中コンテンツを1つのJSONファイル（`content-snapshot/v1`、`schema pull` のバンドル形式に準拠）に保存します。`content references`、`content merge-plan`、`content graph` に `--snapshot <file>` を付けると、選択を変えるたびにサービスへ取得し直さず、オフラインで同じ分析を再現できます。ファイルにはサービスドメイン、取得時刻、調査範囲（対象エンドポイント、エンドポイントごとの件数、読めなかったエンドポイントとその理由）を記録するため、未確認と0件は区別されます。既定では各レコードをID、表示名に使えるフィールド1つ、IDに縮めた参照フィールドの値だけに絞るため、本文はファイルに残りません。`--full` を付けると本文を含む取得結果そのままを保存します。ファイルは所有者のみ読み書きできる権限（`0600`）で書きますが、コンテンツデータとして扱い、コミットしないでください。オフライン分析のJSONはオンラインと同じ形で、`source: {kind: "snapshot", path, pulledAt, full}` が付き、`checkedAt` は取得時刻になるため、いつの状態を分析しているかが分かります。`--endpoints` でスナップショットの範囲の一部に絞ることもできます。
- `content graph` は、サービス全体の実データの参照関係をJSONで一覧します。走査したコンテンツが `nodes`（エンドポイント、コンテンツID、表示名、入ってくる／出ていく参照箇所数、参照元コンテンツ数）、具体的な参照箇所が `edges`（参照元のエンドポイント／コンテンツID／表示名、繰り返し要素の添字付きフィールドパス、配列位置、単一／複数、参照先のエンドポイント／コンテンツID／表示名と `toDisplayNameStatus`）で、エンドポイントごとの集計 `endpointSummary` と全体の `summary`（ノード数、エッジ数、参照されている／いないノード数、見つからない参照先と未走査の参照先の数、未確認エンドポイント数）も含むため、数え直しは不要です。既定の範囲は全API・公開中コンテンツ全件で、件数の上限は設けません。途中で黙って打ち切ると、確認していないコンテンツを「参照されていない」こととして見せてしまうためです。範囲を絞る場合は `--endpoints` で明示し、`scope` には常に対象エンドポイント、走査できたエンドポイント、件数、公開中のみかどうか、`complete` を記録します。集計は走査できたエンドポイントの範囲内だけの数です。読めなかったエンドポイントは `endpointSummary` で件数が `null` のまま `unknownEndpoints` に理由付きで残り（0件ではなく未確認）、「参照されていない」ノードは走査したコンテンツからは参照されていないという意味です。参照先エンドポイントを走査できていて公開中コンテンツにそのIDが無い参照は `not-found`（参照切れ、下書きのみ、非公開の参照。`summary.missingTargets` に数えます）。参照先エンドポイントを走査できていない（読めなかった、または範囲外）参照はノードを持たず `summary.unscannedTargets` に数え、表示名は展開された参照値に含まれていた場合を除き `unknown` です。ノードとエッジは決定的な順序で並び、`--snapshot <file>` でオフラインでも同じグラフを再現できます。
- `content snapshot diff <before.json> <after.json>` は、保存した2つのスナップショットをオフラインで比べて、何が変わったかを報告します。エンドポイントごとに増えた／減ったコンテンツ（表示名付き）、表示名の変化、増えた／減った参照箇所、繰り返し要素の並び替えで位置だけ変わった参照（`movedReferences`）、増えた／減った参照フィールド、そして数え直しが要らないよう `summary` と `endpointSummary` の集計を返します。比べるのは両方のスナップショットで走査できたエンドポイントだけで、片方の範囲外だったり片方で読めなかったりしたエンドポイントは、各側の状態と一緒に `notComparedEndpoints` に残り、コンテンツの増減には数えません。サービスが違うスナップショット同士はエラーになります。既定のスナップショットには本文が残らないため、本文やその他のフィールドの編集は検出できず、その旨を `warnings` に明示します。両方とも `--full` の場合は、`changedContents` にコンテンツごとの変化したトップレベルフィールド名も出ます（値は出しません）。複数参照（relationList）の並び替えだけでは参照の変化になりません。繰り返し要素の並び替えで参照先の集合が変わらず位置だけ変わった参照は、追加・削除ではなく `movedReferences` に出ます（順序の変化自体は差分として数えます）。差分の有無にかかわらず成功で終わり、`--exit-code` を付けると `hasDiff` が真のときに終了コード1を返すため（`schema diff --exit-code` と同じ作法）、定期取得したスナップショットのCIゲートにも使えます。
- managed-json の delete は明示 tombstone 方式です。record file を消しただけでは remote delete されません。
- `content create/update --dry-run` は取得できる場合に API schema で検証し、元の `payload` と書き込み時の `normalizedPayload` を出力します。
- `content bulk --dry-run` は API 呼び出しなしで操作定義ファイルの構造のみ検証します。
- スキーマに基づく payload 検証が必要な場合は `--validate-payload`（または `--strict-warnings`）を指定してください。
- single select フィールドは CLI payload では `"value"` と `["value"]` の両方を受け付けます。managed-json は string で保存し、書き込み実行時に API 互換の配列 shape へ正規化します。

### ドキュメント / エージェント参照（APIキー・service domain不要）

```bash
microcms search "api schema" --scope all --json
microcms docs get --category management-api --file "APIスキーマ取得API（フィールド定義やカスタムフィールド）.md" --json
microcms docs list --source auto --json
microcms docs get --category content-api --file "コンテンツ一覧取得API.md" --json
microcms search "content list" --scope all --json
microcms spec --json
microcms task list --json
microcms task suggest "schema export" --json
microcms task guide api-schema-export --json
microcms task suggest "delete content" --json
microcms task guide content-delete --json
```

- 仕様確認やエージェント導線は、まず `docs` / `search` / `task` / `spec` を使って CLI 上で完結させてください。通常の discovery で外部 MCP を直接使う必要はありません。
- `docs get`: CLI 経由で microCMS 公式ドキュメント本文（Markdown）を取得します。
- `search`: コマンド仕様とドキュメントのメタデータ（タイトル/ファイル名）を検索し、次に打つべき推奨コマンドも返します。本文は返しません。
- `task suggest` / `task guide`: エージェント/CI向けにタスク単位の実行手順を返します。

### Schema / Types 補助

```bash
microcms schema pull --out microcms-schema.json --json
microcms schema pull --format api-export --endpoints blogs --out blogs-api-schema.json --json
microcms schema pull --format json-schema --out schema.json --json
microcms schema pull --format json-schema --include-extensions --out schema.json --json
microcms schema pull --format json-schema --endpoints blogs --out blogs-schema.json --json
microcms schema diff --baseline microcms-schema.json --json
microcms schema diff --baseline microcms-schema.json --exit-code --json
microcms schema relations
microcms schema relations categories --incoming --json
microcms schema relations blogs --outgoing --schema microcms-schema.json --json
microcms schema diagram
microcms schema diagram --schema microcms-schema.json --format html --out schema.html --json
microcms schema diff --relations-only --baseline microcms-schema.json --exit-code --json
microcms types generate --schema microcms-schema.json --out microcms-types.d.ts --json
microcms types sync --out microcms-types.d.ts --json
microcms types sync --out microcms-types.d.ts --schema-out microcms-schema.json --json
```

`schema pull` が canonical なスキーマ出力コマンドです。単一 endpoint を API インポート互換 shape で保存したいときは discoverability alias の `api schema export` を使えます。

カテゴリーAPIの変更前に参照元を調べるには、`schema relations categories --incoming` を使います。`blogs.category → categories` のように、参照元のフィールドから参照先へ矢印が向きます。`--outgoing` は参照先だけを表示します。方向を省略すると両方を表示します。対象はスキーマの定義です。個々のコンテンツの使用状況は調べません。

- `schema relations` はテキスト、`schema diagram` はMermaidの `flowchart LR` が既定です。両コマンドで `--format text|mermaid|html` を使えます。
- 単体HTMLのグラフには各APIが一度だけ登場します。例えば「記事 → 著者 → 所属企業」で著者を選ぶと、記事のどのフィールドが著者を参照するか、著者がどのフィールドで企業を参照するかを確認できます。パネルの参照を選ぶと隣のAPIに移動します。大きな図は拡大してドラッグで移動でき、一覧では省略のない参照パスを確認できます。ブラウザの優先言語のうち、日本語・英語で先に指定された言語で表示します。どちらもなければ英語になります。右上の「日本語 / EN」で表示を切り替えても、検索条件や選択中のAPIは変わりません。
- `--json` の `data.relations` に `from`、`fieldPath`、`to`、`multiple`、`required` が入ります。`seo.related` はカスタムフィールド内、`blocks[].author` は繰り返し内の参照です。`multiple` と `required` は末端の参照フィールドに対する値です。
- 通常はマネジメントAPIから全スキーマを読み取ってから、指定されたAPIに絞ります。`--schema` には `schema pull` の既定形式のファイルを指定できます。`--endpoints blogs,tags` は読み込む範囲自体を制限するため、範囲外からの参照は分かりません。読み込んだ範囲は `data.scope.sources`、範囲外の参照先は `data.externalEndpoints` で確認できます。
- `schema diff --relations-only` は参照の追加・削除を返します。パス・参照先・単一／複数・必須の変更は削除と追加で表します。`--schema current.json` で比較先もファイルにできます。`--exit-code` を付けると差分がある場合に終了コード1を返します。

`api create` は microCMS Management API で API を作成するための payload を JSON ファイルから読み込みます。ファイルに `name` / `endpoint` / `type` がない場合や上書きしたい場合は、各オプションで補完・指定できます。作成前には必ず `--dry-run --json` を実行し、プラン上限超過に伴う追加料金を許可する場合だけ `--allow-additional-charge` を指定してください。

`apiFields` と `customFields[].fields` の選択フィールドでは、各 `selectItems[].id` をちょうど 10 文字にしてください。`api create --dry-run` がリクエスト送信前に不正な ID を検出します。

`--format json-schema` は [`@mrmtsu/microcms-schema-adapter`](https://github.com/mrmtsu/microcms-schema-adapter) を使用して microCMS スキーマを JSON Schema (draft-07) に変換します。

型生成を主目的に使う場合は、[wato787/microcms-cli](https://github.com/wato787/microcms-cli) の利用を推奨します。
リレーション解決、リピーターの discriminated union、カスタムフィールドの再帰展開など、複雑なスキーマの型生成に優れています。

### 設定と補完

```bash
microcms config doctor --json
microcms completion install zsh --json
microcms completion uninstall --json
npm run hooks:install
npm run preflight:pr
```

### 認証プロファイル管理

```bash
microcms auth profile list --json
microcms auth profile add <name> --service-domain <service> [--set-default] --json
microcms auth profile use <name> --json
microcms auth profile remove <name> --json
```

`validate` は API メタデータが取得できる場合、required/unknown/type/enum 相当チェックを行います。

## グローバルオプション

- `--json`
- `--plain`
- `--table`
- `--select <fields>`
- `--profile <name>`
- `--service-domain <serviceDomain>`
- `--api-key <apiKey>`（非推奨: シェル履歴/プロセス一覧に露出しうる）
- `--api-key-stdin`
- `--timeout <ms>`
- `--retry <count>`
- `--retry-max-delay <ms>`
- `--verbose`
- `--no-color`

補完では `microcms completion endpoints` を使って endpoint 候補を動的取得します。
`--retry` はデフォルトで retry-safe なリクエスト（GET）に適用されます。

## JSON 契約 (v0)

Success:

```json
{
  "ok": true,
  "data": {},
  "meta": {
    "requestId": null,
    "version": "0.x"
  }
}
```

Error:

```json
{
  "ok": false,
  "error": {
    "code": "AUTH_FAILED",
    "message": "...",
    "retryable": false
  },
  "meta": {
    "requestId": null,
    "version": "0.x"
  }
}
```

`error.details` は `--verbose` 指定時に含まれます。
ただし、payload 検証失敗（`validate`、payload 検証付きの `content import` / `content bulk`）では、
原因特定のため `error.details` を常時返します。
JSON mode の microCMS API 失敗では、取得できる場合に API response body を `error.details` に含めます。

## 終了コード

- `0`: success
- `2`: invalid input
- `3`: auth error
- `4`: permission error
- `5`: network/timeout
- `6`: conflict
- `1`: unknown error

## 開発

```bash
npm install
npm run skill:check
npm run lint
npm run format:check
npm run typecheck
npm run test
npm run build
```

## 補足

- `api list/info/create` と `media list/upload` は microCMS Management API を利用します。
- Management API base URL のデフォルト: `https://<serviceDomain>.microcms-management.io`
- `MICROCMS_MANAGEMENT_API_BASE_URL` で上書き可能です。
- Content API base URL: `https://<serviceDomain>.microcms.io`
- `MICROCMS_CONTENT_API_BASE_URL` で上書き可能です（主にテスト用途）。
- ネットワーク不要の contract テストでは `MICROCMS_CONTENT_MOCK_FILE` を使えます。
- `MICROCMS_*_BASE_URL` の override 先は localhost または microcms ドメインのみ許可します。
- ドキュメント系コマンドは、同梱された `microcms-document-mcp-server` を既定で利用します（追加セットアップ不要）。
- `docs` / `search` / `spec` は `MICROCMS_API_KEY` や `MICROCMS_SERVICE_DOMAIN` なしで実行できます。
- `docs` / `search` / `task` / `spec` は、CLI から見える唯一の discovery surface として使う想定です。内部の docs runtime を意識する必要はありません。
- `search` はコマンド仕様とドキュメントのメタデータ（タイトル/ファイル名）向けです。公式ドキュメント本文（Markdown）は `docs get` を使って取得してください。
- 必要に応じて `MICROCMS_DOC_MCP_COMMAND` で実行コマンドを上書きできます。

## 免責事項

- 本プロジェクトは非公式のコミュニティ製ツールであり、microCMS 公式とは無関係です。
- 本ソフトウェアは MIT License の下で「現状有姿（as is）」で提供され、いかなる保証もありません。
- 本番利用前に、必ずご自身の環境で検証し、必要なバックアップを取得してください。
- API キーの管理および本CLIで実行した操作の責任は利用者にあります。

## OSS ドキュメント

- [Contributing](./CONTRIBUTING.md)
- [Security](./SECURITY.md)
- [Changelog](./CHANGELOG.md)
