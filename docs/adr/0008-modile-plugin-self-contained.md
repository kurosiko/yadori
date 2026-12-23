# ADR-0008: `plugins/modile` の自己完結型同期 Moodle REST クライアント実装

- 状態: 承認（2026-12-23）／リポジトリ分離については [ADR-0010](0010-external-plugin-repositories.md) で更新（2026-12-24）
- 日付: 2026-12-23
- 関連: [計画書](../01-implementation-plan.md) §7.1、§7.2、§7.13、§8、[ADR-0001](0001-wasm.md)、[ADR-0007](0007-wasip2-std-cli-stubs.md)

## 背景

[計画書 §7.13](../01-implementation-plan.md#713-modile-プラグインの移植-m5) は当初、Modile リポジトリ側で `moodle-api` を `trait HttpClient` に抽象化し、`plugins/modile` から git 依存として取り込む方針としていた。

しかし実装時点（M5）の制約を確認したところ、次の 2 点が課題となる。

1. `kurosiko/modile` は外部リポジトリであり、GitHub Actions（`persist-credentials: false`）および `cargo deny check`（既定で外部 git 依存を拒否）から再現可能に取得できない。
2. `moodle-api` は `tokio` と `reqwest`（非同期 trait）を直接前提としている一方、`yadori-plugin-sdk` の `wasi:http/outgoing-handler` ラッパーは同期 API であり、WASM コンポーネントに `tokio` / `reqwest` を抱え込むとサイズと複雑性が不要に増大する。

## 決定

1. `plugins/modile` 内に、自己完結型・同期の Moodle REST クライアント（`src/moodle.rs`）を実装する。
   - `MoodleFunction` の関数名、`application/x-www-form-urlencoded` フォームエンコード規則、Moodle JSON 例外（`exception` / `errorcode` / `error`）判定、レスポンスサイズ上限チェックは `modile` の `crates/moodle-api` を参考に移植する。
   - HTTP 層は `trait MoodleHttp` で抽象化し、`wasm32` では `yadori_plugin_sdk::http::request`、ネイティブ単体テストではモック実装を差し込む。
   - 外部 git 依存・`tokio`・`reqwest` は持たず、`serde` / `serde_json` / `yadori-plugin-sdk` のみで軽量な `wasm32-wasip2` コンポーネントを構築する。
2. 認証情報と秘密情報の扱い:
   - `moodle_token` は `secrets.get("moodle_token")` からのみ読み取る。未設定かつ `moodle_username` / `moodle_password` が設定されている場合のみ、呼び出し単位で `login/token.php` によりメモリ上でトークンを取得する。
   - トークンおよびパスワードをプラグイン KV（非暗号化 BLOB）へ保存したり、エラー文・ログ・応答本文へ出力したりしない。
   - エラー型はレスポンス本文・URL・サーバー詳細情報を意図的に含めない。
3. ツール構成:
   - 読み取り系 15 ツール（`readOnlyHint: true`, `default_policy: "allow"`）と、変更・提出系 8 ツール（`readOnlyHint: false`, `default_policy: "ask"`）の計 23 ツールを実装し、`manifest.json` と実行時 `list_tools()` を完全一致させる。
   - `notifications` は使用しないため、`manifest.json` では `false` とし `notify` は import しない。

## 検討した選択肢

| 選択肢 | 利点 | 欠点 |
|---|---|---|
| A: `plugins/modile` 内で同期クライアントを自己完結実装（採用） | CI・`cargo deny` がオフライン/非特権で再現可能。WASM バイナリが軽量でテストしやすい | `moodle-api` の REST エンコード定義を二重管理する |
| B: 外部リポジトリ `modile` を git 依存で参照 | 型と関数定義を共有できる | CI の認証・`cargo deny`・`tokio`/`reqwest` 依存が障壁となり、他リポジトリ変更も必要になる |

## 結果

- `plugins/modile` は `cargo build --locked --release --target wasm32-wasip2 -p modile` で単独ビルドでき、ネイティブ単体テスト（`cargo test -p modile`）および `YadoriCore` 統合テスト（`crates/yadori-core/tests/modile_plugin.rs`）で全 23 ツールと Egress Guard / ポリシー強制を検証できる。
- 実 Moodle サイトとの接続確認（SSO 対応や実データ応答差分）は引き続き `docs/verification/deferred.md` の `D-M5-LIVE-1` として管理する。
