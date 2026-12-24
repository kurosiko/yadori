# Yadori プラグイン開発ガイド

Yadori のプラグインは、WIT（`yadori:plugin@0.1.0`）に準拠した WASM Component（`wasm32-wasip2`）と `manifest.json`、Ed25519 署名をまとめた `.yadori`（zip）パッケージです。

本体リポジトリには最小サンプル（[plugins/hello](../plugins/hello)）、HTTP リファレンス（[plugins/echo-http](../plugins/echo-http)）、セキュリティ CI フィクスチャ（`plugins/testing/*`）を残し、**サービス別プラグインは別リポジトリで管理**します（[ADR-0010](adr/0010-external-plugin-repositories.md)）。

## 1. プラグインの仕組みとセキュリティ不変条件

| 層 | 内容 |
|---|---|
| 実行形式 | `wasm32-wasip2` の WASM Component（`world: yadori:plugin/plugin@0.1.0`） |
| 3 層能力チェック | マニフェスト宣言・ユーザー承認・Linker 登録の 3 つが揃った能力のみプラグインへ公開 |
| Egress Guard | `https` 必須・宣言ホスト/ポート完全一致・DNS 全 IP パブリック検証と固定接続・3xx 自動追跡禁止 |
| Secrets | Android Keystore（AES-256-GCM）で封印された書き込み専用シークレット。宣言キーのみ `secrets.get` 可能 |
| ポリシー | 拒否（`deny`）優先。書き込み系（`readOnlyHint: false`）は既定で `ask` 以上 |
| ホスト実行境界 | ホスト側コールバック（`config` / `secrets` / `kv` / `notify` / `log` / `progress`）と外部 HTTP は Wasmtime の非同期ファイバースタック外（`spawn_blocking` / `tokio::spawn`）で実行 |

## 2. 別リポジトリでプラグインを作る手順

### 推奨ディレクトリ構成

```text
yadori-plugin-example/
├── .cargo/
│   └── config.toml      # プライベート git 依存を gh / SSH 経由で取得する設定
├── .github/workflows/
│   └── ci.yml           # 必要に応じて workflow_dispatch で検査
├── .gitignore           # /target/, *.yadori, *.cwasm, *.key, .dev/
├── Cargo.toml
├── Cargo.lock
├── manifest.json
├── README.md
├── scripts/
│   └── pack.sh          # ビルド・ホスト差し替え・署名・検査スクリプト
└── src/
    └── lib.rs
```

### `Cargo.toml`

`yadori-plugin-sdk` を git 依存として指定します。ネイティブ単体テスト（`cargo test`）と WASM ビルド（`cdylib`）の両方を動かすため `crate-type = ["cdylib", "rlib"]` が便利です。

```toml
[package]
name = "my_plugin"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
yadori-plugin-sdk = { git = "https://github.com/kurosiko/yadori.git", branch = "develop" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

### `.cargo/config.toml`

`kurosiko/yadori` が非公開リポジトリの間は、`git-fetch-with-cli = true` を設定すると `gh auth` や SSH 鍵をそのまま使えます。

```toml
[net]
git-fetch-with-cli = true
```

> [!TIP]
> SDK の手元変更を試すときだけ、一時的に `[patch."https://github.com/kurosiko/yadori.git"]` でローカルパスを差し込めます（コミットはしない）。

### `.gitignore`

```gitignore
/target/
*.yadori
*.cwasm
*.key
.dev/
```

## 3. `manifest.json`（schema v1）の詳細

```json
{
  "schema_version": 1,
  "id": "my_plugin",
  "name": "My Plugin",
  "version": "0.1.0",
  "description": "Access example service from AI clients",
  "min_host_version": "0.1.0",
  "runtime": {
    "kind": "wasm-component",
    "world": "yadori:plugin/plugin@0.1.0",
    "entrypoint": "plugin.wasm"
  },
  "permissions": {
    "network": [
      { "host": "api.example.edu", "schemes": ["https"], "ports": [443] },
      { "host": "*.example.edu", "schemes": ["https"], "ports": [443] }
    ],
    "storage": { "kind": "private", "quota_mb": 10 },
    "notifications": false
  },
  "secrets": [
    { "key": "api_token", "label": "API Token", "required": true }
  ],
  "config_schema": {
    "type": "object",
    "properties": {
      "base_url": { "type": "string", "format": "uri", "title": "Service URL" }
    },
    "required": ["base_url"]
  },
  "tools": [
    {
      "name": "get_status",
      "title": "Get status",
      "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true },
      "default_policy": "allow"
    }
  ],
  "limits": {
    "memory_mb": 64,
    "timeout_ms": 30000,
    "max_output_kb": 512
  }
}
```

主な制約:

- `id`: `^[a-z][a-z0-9_]{1,23}$`（`__` 禁止）。AI クライアントへの公開名 `{id}__{tool}` が 64 文字以内であること。
- `tools[].name`: `^[a-z][a-z0-9_]{0,38}$`（`__` 禁止）。実行時 `list_tools()` と**名前集合が完全一致**すること。
- 説明文は 2,048 バイト以下、入力スキーマは 16,384 バイト以下の JSON オブジェクト。
- `permissions.network[]`: `https` のみ。完全一致ホストまたは先頭単一ラベル `*.` ワイルドカード（IP リテラル・`localhost`・`*` 単体は禁止）。複数サイトを扱う場合は配列に複数列挙する。
- `secrets[].key`: `^[a-z][a-z0-9_]{0,63}$`（重複不可）。
- `default_policy`: 書き込み系（`readOnlyHint: false`）は `allow` を書いても警告のうえ `ask` に上書きされる。
- `limits`: `memory_mb <= 256`、`timeout_ms <= 120000`、`max_output_kb <= 2048`。
- `config_schema`: `string`（`format: uri|email` 可）、`number`、`integer`、`boolean`、`enum`、および**深さ 1 段までのネスト `object`** をサポート。Android アプリはここから設定フォームを自動生成する。

### 複数サイトを 1 プラグインで扱う設計パターン（schema v1 非破壊）

1 つのプラグインで複数サーバー（例: 複数大学の Moodle）を扱いたい場合は、スキーマ v1 の 1 段ネスト `object` をそのまま使えます。

- トップレベルに共通項目（例: `default_site`, `site_label`, `base_url`）と、2 つ目以降の任意グループ（例: `site_2`, `site_3`, `site_4`）を定義する。
- `secrets` もスロットごとにプレフィックスを分けて宣言し（例: `moodle_token` と `site_2_moodle_token`）、すべて `required: false` にする。
- 読み取りツール `list_sites` を用意して、秘密情報を含まない `{ default_site, sites: [{ slot, alias, host, service, is_default, auth_mode }] }` を返す。
- 各ツールの `input_schema` に任意の `site` 文字列引数を追加し、`site` 指定がないときは `default_site`（未指定なら先頭の設定済みサイト）を使う。
- 秘密情報は**解決されたスロットのキーだけ**を `secrets.get` で読み出す。
- `.yadori` 作成時に `permissions.network` へ対象全ホスト（または `*.example.edu`）を登録する。

実例は別リポジトリ `kurosiko/yadori-plugin-modile` を参照してください。

## 4. `yadori-plugin-sdk` 実装パターン

最小構成:

```rust
use yadori_plugin_sdk::{
    CallContext, CallResult, ToolAnnotations, ToolDef, ToolError, ToolHandler,
    export_plugin, text_result,
};

struct MyPlugin;

impl ToolHandler for MyPlugin {
    fn list_tools() -> Vec<ToolDef> {
        vec![ToolDef {
            name: "get_status".into(),
            title: Some("Get status".into()),
            description: "Returns service status.".into(),
            input_schema: r#"{"type":"object","properties":{}}"#.into(),
            output_schema: None,
            annotations: ToolAnnotations {
                read_only: true,
                destructive: false,
                idempotent: true,
                open_world: true,
            },
        }]
    }

    fn call_tool(name: String, _args: String, _ctx: CallContext) -> Result<CallResult, ToolError> {
        if name != "get_status" {
            return Err(ToolError::InvalidInput("unknown tool".into()));
        }
        Ok(text_result("ok"))
    }
}

export_plugin!(MyPlugin);
```

### 利用可能な能力（WIT v0.1.0）

| インターフェース | SDK モジュール | 要件 / 備考 |
|---|---|---|
| `yadori:plugin/config` | `yadori_plugin_sdk::config::get()` | 常時利用可。JSON 文字列が返る |
| `yadori:plugin/secrets` | `yadori_plugin_sdk::secrets::get(key)` | 常時利用可。マニフェスト宣言キーのみ取得可 |
| `yadori:plugin/log` | `yadori_plugin_sdk::log::emit(level, msg)` | 常時利用可。秘密情報を出さない |
| `yadori:plugin/progress` | `yadori_plugin_sdk::progress::report(...)` | 常時利用可 |
| `wasi:http/outgoing-handler@0.2.*` | `yadori_plugin_sdk::http::request(...)` | `permissions.network` 非空＋ユーザー承認。Egress Guard 経由 |
| `yadori:plugin/kv@0.1.0` | `yadori_plugin_sdk::kv::{get,set,delete,list_keys}` | `permissions.storage` 宣言＋ユーザー承認。**非暗号化 BLOB のため秘密情報は保存禁止** |
| `yadori:plugin/notify@0.1.0` | `yadori_plugin_sdk::notify::send(title, body)` | `permissions.notifications: true`＋ユーザー承認。未使用なら宣言しない |
| `wasi:cli/*@0.2.*` | （std 内部） | [ADR-0007](adr/0007-wasip2-std-cli-stubs.md) により空スタブのみ許可 |
| `wasi:filesystem/*`, `wasi:sockets/*` | — | **無条件で禁止**（静的検査で即拒否） |

### 期限切れトークンの自動再取得（`yadori_plugin_sdk::auth`）

トークンが失効するサービスでは、`yadori_plugin_sdk::auth::call_with_token_recovery` を使うことで、設定済み認証情報（ユーザー名 / パスワード等）によるメモリ上での 1 回限り自動再取得・リトライを統一的に書けます。

- `AuthFailureKind::PreDispatchTokenRejected`: 認証層で処理実行前に拒否されたとき。書き込み系ツールでも二重送信なしで 1 回だけリトライ可。
- `AuthFailureKind::TokenRejected`: 事前拒否と断定できないとき。読み取り系ツールのみリトライ可。
- `redact_secrets(message, &[token, password])`: 通信エラー文字列から秘密情報を必ず除去する。
- 再取得したトークンは**メモリ内でのみ保持**し、プラグイン KV へは保存しない（暗号化キャッシュ書き戻しは [ADR-0009](adr/0009-plugin-auth-token-cache.md) で検討中）。

## 5. ビルド・署名・検査・ローカルテスト

```bash
# 1. WASM ターゲット追加（初回のみ）
rustup target add wasm32-wasip2

# 2. プラグインをリリースビルド
cargo build --locked --release --target wasm32-wasip2

# 3. 署名鍵を生成（初回のみ、0600 権限で保存・git 管理外）
yadori keygen dev.key

# 4. .yadori にパックして Ed25519 署名
yadori plugin pack . \
  --wasm target/wasm32-wasip2/release/my_plugin.wasm \
  --key dev.key \
  --out my_plugin.yadori

# 既存パッケージへ再署名だけする場合
yadori plugin sign unsigned.yadori --key dev.key --out signed.yadori

# 5. マニフェスト・署名・警告・静的 import/export を検査
yadori plugin inspect my_plugin.yadori

# 6. ローカル Wasmtime ランタイムで単発実行（--http-mock でオフライン検証可）
yadori plugin run my_plugin.yadori \
  --tool get_status \
  --args '{}' \
  --config '{"base_url":"https://api.example.edu"}' \
  --secret api_token=dummy \
  --allow-net \
  --http-mock mock.json
```

`yadori` CLI が未インストールの場合は、`yadori` リポジトリのルートで `cargo run -p yadori-cli -- ...` と読み替えて実行できます。スキャフォールド作成は `yadori plugin new my_plugin` が使えます。

> [!IMPORTANT]
> 更新版を配布するときは**同じ署名鍵**を使ってください。鍵が変わると端末の TOFU 検査で警告が立ち、再インストール同意が必要になります。

## 6. 参考実装

| プラグイン | 場所 | 特徴 |
|---|---|---|
| `hello` | [plugins/hello](../plugins/hello) | 権限なしの最小サンプル（Android APK 同梱） |
| `echo-http` | [plugins/echo-http](../plugins/echo-http) | `config::get` + `wasi:http` + Egress Guard の最小例 |
| `modile` | `kurosiko/yadori-plugin-modile`（別リポジトリ） | 複数 Moodle サイト（最大 4 サイト）、24 ツール、`auth` 自動復旧、`scripts/pack.sh` |

## 7. セキュリティチェックリスト & よくある落とし穴

- [ ] `yadori plugin inspect` で意図しない import・警告（`WriteToolRequestedAllow` など）が 0 件か確認した
- [ ] `manifest.json` のツール名集合と `list_tools()` の出力が完全一致している
- [ ] 書き込み・送信系ツールは `readOnlyHint: false` / `default_policy: "ask"` にした
- [ ] 秘密情報・トークン・個人情報を KV・エラー文・ログ・応答本文へ出力していない
- [ ] 秘密鍵（`*.key`）・実サーバー URL・個人用 `.yadori` をリポジトリにコミットしていない
- [ ] `yadori-hostd` または `cargo test` で主要経路とエラー経路を検証した
- **落とし穴 1**: `permissions.network` に URL（`https://...`）を書いてしまう → スキームやパスを除いたホスト名だけを指定する。
- **落とし穴 2**: 任意項目に `base_url` とは別の URL を誤入力してしまう（例: `service` 短縮名欄） → 設定説明に既定値や例を明記する。
- **落とし穴 3**: `notifications: false` のまま `notify::send` を呼ぶ → 静的検査で拒否されるので、未使用なら import 自体をしない。
- **落とし穴 4**: `config_schema` に深さ 2 段以上のネスト `object` や `array` 型を使う → schema v1 では非対応。フラットまたは 1 段ネストに収める。
