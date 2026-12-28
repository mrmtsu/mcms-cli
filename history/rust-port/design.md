# 互換検証後に選び直したもの

実装前に参照したソースと、個人で保守する CLI での採否を記録する。移植時の判断は[以前の検証記録](compatibility/compatibility.md)、採用後の費用は[3版の実測](results.md)にまとめた。外部のブランチへのリンクは今後変わり得る。

## コマンドをどう定義するか

[fd の引数処理](https://github.com/sharkdp/fd/blob/master/src/cli.rs)、[uv のコマンド定義](https://github.com/astral-sh/uv/blob/main/crates/uv-cli/src/lib.rs)、[Codex CLI のサブコマンド](https://github.com/openai/codex/blob/main/codex-rs/cli/src/main.rs)を調べた。型ごとに derive を使うと、パーサーと処理の境界を明確にできる。[ripgrep のフラグ定義](https://github.com/BurntSushi/ripgrep/blob/master/crates/core/flags/defs.rs)では、独自の処理と説明を定義の近くに置く方法も確認した。

この CLI は、人が読むヘルプと、エージェントが列挙する引数・既定値・競合・書き込み条件の両方が必要になる。[clap の Command](https://docs.rs/clap/latest/clap/struct.Command.html) を直接組み立て、[コマンド定義](../../src/args/commands.rs)からパース、ヘルプ、補完、[spec](../../src/args/spec.rs)を生成する。書き込みを定義するヘルパーが相互排他的な実行フラグを追加する。リスクの理由とガイドの文言は別ファイルに残し、全操作のテストで突き合わせる。独自文法と静的な仕様の二重管理をやめた。

操作名は入力の短さ、対象の見つけやすさ、同じ対象を複数の形式で扱う必要性で判断した。`content`、`media`、`schema` は目的語から探せるため維持した。`api schema export` は API 作成用の単体スキーマ、`schema pull` は比較や型生成用の一括取得が主用途で、既定形式と対象範囲が異なる。`schema relations` と `diagram` は出力形式が重なるため実装を共通化し、テキストで調べる入口と描画用の入口を残した。自動検出できないシェルや CI 用に `completion generate` を加え、58 操作になった。補完中のネットワーク呼び出しをなくし、必要な場合だけ `completion endpoints` を呼ぶ。

## JSON とエラー

- [serde_json のストリーム出力](https://docs.rs/serde_json/latest/serde_json/fn.to_writer.html) を使い、借用したデータを成功・失敗の構造体からバッファへ出力する。設定と一括操作は型で形を検証する。利用者が定義するコンテンツのフィールドには `Value` を使う。HTTP は CLI の順序付き処理に合わせて blocking の reqwest と rustls を採用した。
- 独自の JavaScript 数値変換、プロパティ順序、照合規則を削除した。64 ビット整数は整数として保つ。任意精度の計算は提供しない。管理用のハッシュだけは、キーを再帰的にソートしてから計算する。方式変更に合わせて `managed-json/v2` で固定し、サービスを記録する。既存データを暗黙に書き換えない。
- [thiserror](https://docs.rs/thiserror/latest/thiserror/) も検討した。変換元の型が同じ通信エラーでも、読み取り、書き込み、複数処理の途中、書き込み後の再取得では安全な復旧方法が変わる。現状は [Error](../../src/error.rs) がコード、終了値、開示できる詳細と復旧案内を組み立て、標準の Error、Display、From を実装する。静的な変換が増えた場合に derive の採否を再検討する。
- `--json` では診断とデータを分離し、バージョン情報を付ける。ヘルプや表の桁揃えには依存させない。部分成功は失敗として返す。再試行可能な通信エラーでも、直前の処理が反映済みの可能性を別に伝える。

## 書き込みと保存の境界

11 操作はプレビューを既定にした。プレビューは承認トークンを発行しない。確認から実行までに入力やサービスの状態が変わり得るため、同じファイルと引数を維持し、結果を読み戻す。処理全体をアトミックにはできない。一括操作の中断時は完了済み ID と不明な操作を切り分ける。`--upsert` でも作成時に新しい ID が採番される場合は再実行で重複し得る。

管理ディレクトリを最初に開く場合と、管理ファイルを失った場合を区別する。部分取得でも既存のレコードや削除指定が残る場合は空のマニフェストを作らない。別サービス、未保存のローカル編集、記録済みファイルの取り違え、レスポンスの ID 不一致を検出したら止める。日時競合に対する `--force` は他の検証を解除しない。

OS の認証ストアはテストごとに明示的に無効化する。HOME を変えても同じ OS ユーザーの認証ストアが残るからである。認証の正常系には合成キーとテスト用ヘルパーを使う。実データや OS ストアの移行は行わない。

## 配布と運用

[bat](https://github.com/sharkdp/bat/blob/master/.github/workflows/CICD.yml)、[starship](https://github.com/starship/starship/blob/master/.github/workflows/release.yml)、[uv](https://github.com/astral-sh/uv/blob/main/.github/workflows/release.yml) のリリース構成と [cargo-dist の Homebrew 対応](https://github.com/axodotdev/cargo-dist/blob/main/book/src/installers/homebrew.md)を調査した。配布を GitHub 上の 5 アーカイブに集約し、検証したバイト列からチェックサムと Formula を作る。通常の PR と手動配布は同じビルド定義を共有する。配布時だけ再ビルドの一致を必須にし、公開権限はタグ確認を行う専用ジョブに限定する。CI 内の Action はコミットで固定する。

[直接配布の手順](../../distribution/README.ja.md)を基本に、[mise の GitHub Backend](https://mise.jdx.dev/dev-tools/backends/github.html) と[アセット選択処理](https://github.com/jdx/mise/blob/main/src/backend/asset_matcher.rs)に合わせ、リポジトリ名、バージョン、Rust のターゲットをファイル名に含める。独自インストーラー、別のパッケージレジストリ、公開先ごとのバイナリを増やさない。Cargo はソースビルドに使う。Homebrew の別リポジトリへ自動書き込みする権限を持たせず、照合済みの Formula を渡せるところまでを自動化した。

Linux では 1 つの CPU につき musl の静的実行ファイルを 1 つ配る。glibc の下限や実行時ローダーの差を減らせる。Windows も [CRT を静的リンク](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes)し、要求 DLL を検査する。静的に取り込んだライブラリの更新には再配布が必要になる。macOS と Windows には OS のシステムライブラリ依存が残る。OS 固有の署名、公証は今回の公開フローに含めていない。

[Cargo の最適化設定](https://doc.rust-lang.org/cargo/reference/profiles.html)はサイズと実行時間を[実測して選んだ](results.md)。テストと Skill 生成は Rust のみ。アーカイブやライセンスの検査、計測は Python 標準ライブラリに限定した。生成する HTML の中ではブラウザ用 JavaScript を使う。CLI での HTML 生成や型生成に追加の実行環境は要らない。
