# Yadori プラグイン開発ガイド

Yadori のプラグインは、WIT（`yadori:plugin@0.1.0`）に準拠した WASM Component（`wasm32-wasip2`）と `manifest.json`、Ed25519 署名をまとめた `.yadori`（zip）パッケージです。

## 1. 開発ツールと最小ループ

```bash
rustup target add wasm32-wasip2
cargo run -p yadori-cli -- keygen dev.key
cargo run -p yadori-cli -- plugin new my_plugin
cargo build --release --target wasm32-wasip2 -p my_plugin
cargo run -p yadori-cli -- plugin pack plugins/my_plugin --key dev.key --out my_plugin.yadori
cargo run -p yadori-cli -- plugin inspect my_plugin.yadori
cargo run -p yadori-cli -- plugin run my_plugin.yadori --tool greet --args '{"name":"Yadori"}'
```

サンプル実装は [plugins/hello](../plugins/hello)、[plugins/echo-http](../plugins/echo-http)、[plugins/modile](../plugins/modile) を参照してください。

## 2. `manifest.json`（schema v1）のルール

- `id`: `^[a-z][a-z0-9_]{1,23}$`。公開名 `{id}__{tool}` が 64 文字以内であること。
- `tools[].name`: `^[a-z][a-z0-9_]{0,38}$`。実行時の `list_tools()` と **名前集合が完全一致** すること。
- 説明文は 2,048 バイト以下、入力スキーマは 16,384 バイト以下の JSON オブジェクト。
- `permissions.network[]`: `https` のみ、完全一致または先頭 `*.` のみ（IP リテラル・`localhost`・`*` 単体は禁止）。
- `default_policy`: 書き込み系（`readOnlyHint: false`）は `allow` を書いても警告のうえ `ask` に上書きされます。
- `limits`: 上限 `memory_mb <= 256`、`timeout_ms <= 120000`、`max_output_kb <= 2048`。
- `config_schema`: `string`（`format: uri|email` 可）、`number`、`integer`、`boolean`、`enum`、ネスト 1 段までの `object`。

## 3. 利用可能な能力（WIT v0.1.0）

| インターフェース | 要件 | 備考 |
|---|---|---|
| `wasi:clocks/*`, `wasi:random/*`, `yadori:plugin/{config,log,progress,secrets}` | 標準利用可 | `secrets.get` はマニフェスト宣言キーのみ取得可 |
| `wasi:http/outgoing-handler@0.2.*` | `permissions.network` 非空＋ユーザー承認 | Egress Guard が全通信を検査 |
| `yadori:plugin/kv@0.1.0` | `permissions.storage` 宣言＋ユーザー承認 | 非暗号化 BLOB。**秘密情報は保存禁止** |
| `yadori:plugin/notify@0.1.0` | `permissions.notifications: true`＋ユーザー承認 | 未使用なら宣言せず import しない |
| `wasi:cli/*@0.2.*` | [ADR-0007](adr/0007-wasip2-std-cli-stubs.md) により空スタブ許可 | 環境変数・引数は常に空、stdio は破棄 |
| `wasi:filesystem/*`, `wasi:sockets/*` | **無条件で禁止** | 静的検査で即拒否 |

## 4. Egress Guard の制約

- マニフェストの許可ホスト・スキーム（`https`）・ポートと完全一致した通信のみ許可。
- DNS 解決結果の全 IP がグローバル到達可能であることを検証し、検証済み IP に固定接続。
- 3xx リダイレクトは自動追跡せずそのまま返却。
- 監査ログにはホスト・メソッド・ステータス・バイト数のみ記録（パス・クエリは非記録）。

## 5. ローカル検証とセキュリティチェックリスト

- [ ] `yadori plugin inspect` で意図しない import や警告がないか確認した
- [ ] `cargo test` で単体テストを書き、書き込みツールは `readOnlyHint: false` / `default_policy: "ask"` にした
- [ ] 秘密情報・トークン・個人情報を KV・エラー文・ログ・応答本文へ出力しない
- [ ] 秘密鍵（`*.key`）をリポジトリにコミットしていない
- [ ] `yadori-hostd --data-dir ./.dev/host --http 127.0.0.1:8931` や `crates/yadori-runtime` のテストで動作確認した
