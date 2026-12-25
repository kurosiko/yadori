# Yadori 実装計画書

正式名称は **Yadori**。2026-12-23 に構想レビューの Q5 を確定した。

- バージョン: 0.1 (2026-12-23)
- 前提資料: [00-concept-review.md](00-concept-review.md)(構想レビューと決定事項 D1〜D9)
- テストとデバッグ: [02-testing-and-debugging.md](02-testing-and-debugging.md)
- ブランチ運用: [03-git-workflow.md](03-git-workflow.md)
- 対象読者: 実装担当者(人と AI エージェント)、レビュー担当者

> [!IMPORTANT]
> 各マイルストーンの「受け入れ条件」を満たすまで次へ進まない。設計を変えるときは、先に `docs/adr/` に ADR を追加してから実装する。

---

## 1. 目的・非目的・成功指標

### 1.1 目的

Android スマートフォンにアプリを 1 つ入れるだけで、**自分専用のリモート MCP サーバー**が手に入るようにする。

- 外部の AI クライアント (ChatGPT / Claude など) から HTTPS + OAuth で接続できる
- 機能は WASM プラグインで追加でき、プラグインごと・ツールごと・接続ごとに権限を制御できる
- 認証情報とユーザーデータは端末に置き、リレーには永続化しない

### 1.2 非目的(MVP の範囲外)

- iOS 対応
- プラグインストアとレジストリ(MVP ではファイルからインストールする)
- スマホの UI 自動操作(アクセシビリティ経由の画面操作)
- クライアントとスマホの E2E 暗号化(現在の MCP クライアントでは実現できない)
- 複数ユーザーでの共有と組織管理

### 1.3 成功指標(MVP 完了時点)

| 指標 | 目標 |
|---|---|
| 端末がスリープ中の `tools/call` の初回応答 | p50 4 秒以下、p95 8 秒以下 |
| 端末が接続済みのときの `tools/call` のオーバーヘッド(リレー往復とポリシー判定) | p95 400 ms 以下(プラグイン自体の処理時間は除く) |
| 待機時(オンデマンドモード)のバッテリー消費 | Yadori なしと比べて 24 時間で +1% 以内 |
| APK サイズ(arm64、1 ABI) | 40 MB 以下 |
| 悪意あるプラグインのテストスイート | すべて検知・遮断 |
| Modile プラグイン | 読み取り系 15 ツールが ChatGPT と Claude から動作 |

---

## 2. 用語

| 用語 | 意味 |
|---|---|
| **Host** | Rust コア (`yadori-core`) を動かす実行環境。Android アプリ、または PC の `yadori-hostd` |
| **Relay** | Cloudflare Workers + Durable Objects で動く中継サーバー。OAuth の認可サーバーと MCP のセッション層を兼ねる |
| **Plugin** | `.yadori` パッケージ(zip)。WASM コンポーネントとマニフェストを含む |
| **Tool** | プラグインが公開する MCP ツール。外部への公開名は `{plugin_id}__{tool_name}` |
| **Profile** | 接続 URL ごとに公開するプラグインとポリシーの組。例: 「大学用」「開発用」 |
| **Client** | 外部の AI クライアント。OAuth の `client_id`(CIMD の URL または DCR で発行された ID)で識別する |
| **Grant** | ユーザーがスマホで承認した `{client, profile, scopes, 期限}`。端末鍵で署名する |
| **Policy** | ツールの実行可否。`allow` / `ask` / `deny` / `allow-until(期限)` |
| **Capability** | ホストがプラグインに渡す能力(HTTP、KV、秘密情報、通知など)。WIT の import で表す |
| **Wake** | リレーが FCM で端末を起こし、トンネルを開かせること |
| **Tunnel** | 端末からリレーへ張る WebSocket 接続 |

---

## 3. 機能一覧

ID の接頭辞: F = 機能、N = 非機能。M 列は実装するマイルストーン。

### 3.1 MVP

| ID | 機能 | M |
|---|---|---|
| F-01 | Rust コアの起動・停止と状態通知 | M1 |
| F-02 | `.yadori` パッケージの読み込み、署名検証、マニフェスト検証 | M1 |
| F-03 | WASM コンポーネントの事前コンパイル、実行、リソース制限 | M1 |
| F-04 | 能力の静的検査(import とマニフェストの突き合わせ) | M1 |
| F-05 | ポリシーエンジン (allow / ask / deny / allow-until、プロファイル、クライアント) | M1 |
| F-06 | 監査ログ(SQLite) | M1 |
| F-07 | ローカル MCP(hostd の stdio と localhost の Streamable HTTP) | M1 |
| F-08 | 開発者 CLI (`yadori plugin new/build/pack/sign/run`) | M1 |
| F-09 | リレー: 端末登録、トンネル (WebSocket Hibernation) | M2 |
| F-10 | リレー: MCP Streamable HTTP のセッション層とカタログキャッシュ | M2 |
| F-11 | リレー: OAuth 2.1 認可サーバー (PKCE、CIMD、DCR、RFC 9728 / 8414) | M2 |
| F-12 | 端末署名グラントと失効 | M2 |
| F-13 | リレー: FCM による Wake | M2/M3 |
| F-14 | Android: UniFFI ブリッジ、コアの常駐 | M3 |
| F-15 | Android: FCM 受信、オンデマンドのトンネル (FGS) | M3 |
| F-16 | Android: Keystore(端末鍵と秘密情報の暗号化) | M3 |
| F-17 | Android: 接続の追加 (URL・QR の共有) と OAuth 同意画面 | M3 |
| F-18 | Android: プラグインのファイルインストール (SAF) と権限の確認画面 | M4 |
| F-19 | Android: ツールごとのポリシー設定、プロファイル編集 | M4 |
| F-20 | Android: `ask` の承認通知(通知のアクションボタン) | M4 |
| F-21 | Android: ログ画面(監査ログと実行ログ) | M4 |
| F-22 | Android: プラグイン設定フォーム(`config_schema` から自動生成)、秘密情報の入力 | M4 |
| F-23 | Modile プラグイン(読み取り 15 ツール。変更・提出系は `ask` と `allow-until`) | M5 |
| F-24 | 常駐モード(任意) | M6 |
| F-25 | 悪意あるプラグインのテストスイート、セキュリティレビュー | M6 |

### 3.2 MVP 後(フェーズ 2 以降)

| ID | 機能 |
|---|---|
| F-30 | プラグインレジストリ(署名と透明性ログ)、アプリ内ストア |
| F-31 | 端末能力の拡充: カレンダー、位置情報、連絡先、ファイル (SAF)、カメラ |
| F-32 | JS (jco) / Python (componentize-py) のプラグイン SDK |
| F-33 | MCP の resources / prompts / elicitation 対応 |
| F-34 | UnifiedPush 対応(GMS なし端末、F-Droid) |
| F-35 | PC ホストへのフェイルオーバー(スマホが応答しないとき hostd で処理) |
| F-36 | `host-auth`: Custom Tabs で OAuth/SSO を行い、トークンをプラグインに渡す |
| F-37 | 外部 MCP プロキシ型プラグイン(既存のリモート MCP をポリシー付きで束ねる) |
| F-38 | iOS(制約を調査してから判断) |

---

## 4. 全体アーキテクチャ

```mermaid
flowchart LR
  subgraph Clients["AI クライアント"]
    C1[ChatGPT]
    C2[Claude]
    C3["Claude Code / Inspector"]
  end
  subgraph CF["Relay (Cloudflare)"]
    W["Worker: ルーティング・OAuth AS・MCP セッション層"]
    DO["DeviceHub DO (端末ごと): トンネル・カタログ・グラント・保留中の要求"]
    W --- DO
  end
  FCM[(FCM)]
  subgraph Phone["Android 端末"]
    APP["Compose UI"]
    SVC["TunnelService (FGS) / MessagingService"]
    CORE["yadori-core (Rust)"]
    RT["Wasmtime ランタイム"]
    P1["Plugin: modile.wasm"]
    P2["Plugin: github.wasm"]
    KS[(Android Keystore)]
    DB[(SQLite)]
    APP --> CORE
    SVC --> CORE
    CORE --> RT --> P1 & P2
    CORE --> DB
    CORE -.callback.-> KS
  end
  C1 & C2 & C3 -- "HTTPS / MCP Streamable HTTP / OAuth" --> W
  DO -- "Wake" --> FCM --> SVC
  CORE -- "WebSocket (端末から発信)" --> DO
  P1 -- "wasi:http (ホストがフィルタ)" --> Moodle[(Moodle)]
```

### 4.1 端末スリープ中の `tools/call`

```mermaid
sequenceDiagram
  participant C as AI クライアント
  participant W as Worker
  participant D as DeviceHub DO
  participant F as FCM
  participant A as Android (Service)
  participant K as yadori-core
  C->>W: POST /d/{dev}/p/{prof}/mcp (tools/call, Bearer)
  W->>W: アクセストークン検証
  W->>D: forward(grant_id, JSON-RPC)
  D->>D: トンネルなし → 要求を保留(期限 15 秒)
  D->>F: 高優先度データメッセージ {wake, rid}
  F->>A: onMessageReceived
  A->>A: FGS 開始・「実行中」通知
  A->>K: connect_tunnel(reason=wake)
  K->>D: WebSocket (端末 JWT)
  D->>K: req {id, grant(端末署名), body}
  K->>K: グラント検証 → ポリシー判定 → WASM 実行
  K->>D: res {id, body}
  D->>W: JSON-RPC 応答
  W->>C: 200 application/json(または SSE)
  K-->>D: 待機時間 (120 秒) 経過後に切断
```

### 4.2 接続の追加 (OAuth と端末での同意)

```mermaid
sequenceDiagram
  participant U as ユーザー
  participant App as Yadori アプリ
  participant C as AI クライアント
  participant B as ブラウザー
  participant R as Relay
  U->>App: 接続を追加(プロファイル選択)→ URL をコピー
  U->>C: URL を登録
  C->>R: POST /d/{dev}/p/{prof}/mcp
  R-->>C: 401 WWW-Authenticate: resource_metadata=...
  C->>R: RFC 9728 / RFC 8414 メタデータの取得、CIMD または DCR
  C->>B: /authorize?client_id&code_challenge&resource
  B->>R: 認可ページ「スマホで承認してください 照合コード: 47」
  R->>App: consent_req(トンネルまたは FCM 経由)
  App->>U: 同意画面(クライアント名・プロファイル・ツール・照合コード)
  U->>App: 承認(必要に応じて生体認証)
  App->>R: consent_res {grant(端末署名)}
  R->>B: redirect_uri?code=...
  C->>R: POST /token (code_verifier)
  R-->>C: access_token (1 時間) と refresh_token (ローテーション)
```

---

## 5. 技術スタック

バージョン方針: **M0 で最新の安定版を確認し、lock ファイルで固定する**。以下は 2026-12 時点の想定。

| 領域 | 採用 | 理由・備考 |
|---|---|---|
| Android UI | Kotlin 2.x / Jetpack Compose / Material 3 | |
| Android 構成 | minSdk 29 / targetSdk は最新安定版 (36 以上) / AGP と Gradle は最新安定版、Version Catalog | FGS の型宣言が必須なのは 34 以上。target は最新に追従する |
| DI | 手動 DI (`AppContainer`) | MVP では依存が少ない。必要になったら Hilt |
| 非同期 (Kotlin) | Coroutines / Flow | UniFFI の async は suspend 関数になる |
| Push | Firebase Cloud Messaging (データメッセージ、高優先度) | フェーズ 2 で UnifiedPush |
| 鍵 | Android Keystore (EC P-256 署名鍵、AES-256-GCM 封印鍵。StrongBox が使えれば使う) | 端末 JWT とグラントの署名、秘密情報の封印 |
| コア | Rust (edition 2024)、tokio | |
| FFI | UniFFI (proc-macro、library mode)、cargo-ndk | Kotlin バインディングを生成。callback interface で Keystore や通知を呼ぶ |
| MCP | `rmcp`(公式 Rust SDK)のモデル型 + 自前のディスパッチ | Modile で実績あり。ツールは動的に集約するので Handler は自前で実装する |
| WASM | Wasmtime (component model、Cranelift。Pulley に切り替え可能)、`wasmtime-wasi`、`wasmtime-wasi-http` | 型付き境界、epoch による中断、`StoreLimits` |
| プラグイン SDK | Rust: `wit-bindgen`、target `wasm32-wasip2`、HTTP は `wstd` 系 | 言語の追加はフェーズ 2 |
| パッケージ | zip、`manifest.json`、Ed25519 署名 (`ed25519-dalek`) | |
| ストレージ | SQLite (`rusqlite`、bundled) + `rusqlite_migration` | Rust 側で一元管理 (D6) |
| HTTP クライアント(ホスト) | `reqwest` + rustls (webpki-roots)、`hickory-resolver` | 名前解決後の IP 検査のため、自前のリゾルバを使う |
| トンネル | `tokio-tungstenite` + rustls | |
| 暗号 | `p256` / `ecdsa`(検証)、`sha2`、`zeroize` | |
| ログ | `tracing`、Android は logcat 出力層、アプリ内表示用のリングバッファ層 | |
| リレー | TypeScript、Cloudflare Workers、Durable Objects (SQLite ストレージ、WebSocket Hibernation)、Hono、`jose` | Modile Relay の資産を移植する |
| リレーのテスト | Vitest + `@cloudflare/vitest-plugin`、`wrangler dev` | |
| 互換性検証 | MCP Inspector、公式 TS SDK のクライアント、Claude Code | |
| ツール管理 | mise (Rust、Node、Java)、Android SDK/NDK | Modile と同じ |
| CI | GitHub Actions | §8 の M0 を参照 |
| 配布 | GitHub Releases(署名済み APK)、Cloudflare(staging / production) | D7 |

---

## 6. リポジトリ構成(モノレポ)

```
yadori/
├─ Cargo.toml                  # Rust workspace
├─ mise.toml
├─ crates/
│  ├─ yadori-proto/            # リレープロトコルのフレーム型、エラーコード (serde)。TS 型を生成
│  ├─ yadori-manifest/         # マニフェストの型と検証、JSON Schema
│  ├─ yadori-package/          # .yadori の読み込み、署名と検証、zip 安全性
│  ├─ yadori-policy/           # ポリシーエンジン(純粋ロジック、I/O なし)
│  ├─ yadori-store/            # SQLite、マイグレーション、KV、監査ログ、封印済み秘密情報
│  ├─ yadori-runtime/          # Wasmtime ホスト、WIT バインディング、能力の実装
│  ├─ yadori-mcp/              # MCP ディスパッチ(ツールの集約、tools/call)、ローカル transport
│  ├─ yadori-tunnel/           # リレーへの WebSocket クライアント、再接続、多重化
│  ├─ yadori-core/             # 上記を束ねるファサード。Platform trait
│  ├─ yadori-ffi/              # UniFFI のエクスポート (Android)
│  ├─ yadori-hostd/            # PC 用の常駐ホスト(開発・デバッグ・将来の PC ホスト)
│  └─ yadori-cli/              # 開発者 CLI `yadori`
├─ wit/
│  └─ yadori-plugin/           # WIT パッケージ yadori:plugin@0.1.0
├─ sdk/
│  └─ rust/yadori-plugin-sdk/  # プラグイン作者向けのマクロとヘルパー
├─ plugins/
│  ├─ hello/                   # 最小サンプル
│  ├─ echo-http/               # HTTP 能力のサンプル
│  ├─ modile/                  # Modile 移植 (M5)
│  └─ testing/evil-*/          # 悪意あるプラグインのテストスイート
├─ relay/                      # Cloudflare Worker (TypeScript)
│  ├─ src/{index.ts, oauth/, mcp/, hub/, fcm/}
│  ├─ test/
│  └─ wrangler.toml
├─ android/
│  ├─ app/                     # Compose UI、Service
│  ├─ core-bridge/             # UniFFI で生成した Kotlin と jniLibs
│  └─ gradle/libs.versions.toml
├─ e2e/                        # hostd とローカルのリレーを使う結合テスト
├─ scripts/                    # build-android-libs.sh, dev-relay.sh など
├─ docs/
│  ├─ adr/
│  └─ ...
└─ .github/workflows/
```

---

## 7. 詳細設計

### 7.1 プラグインパッケージとマニフェスト

#### パッケージ (`.yadori`、zip)

```
manifest.json
plugin.wasm          # WASM コンポーネント (wasm32-wasip2)
icon.png             # 任意。256x256 以下
README.md            # 任意。インストール画面で表示
SIGNATURE            # Ed25519 署名 (JSON: {alg, public_key, files_sha256, signature})
```

- 署名対象: ファイル名の昇順に並べた `(name, sha256)` の一覧を正規化した JSON
- 検証: すべてのファイルのハッシュが一致すること。`SIGNATURE` にないファイルは拒否
- 更新時: **前のバージョンと同じ公開鍵**であることを要求する (TOFU)。鍵が変わった場合は警告し、再インストール扱いにする
- zip の安全性: 展開後の合計 50 MB 以下、ファイル数 64 以下、パストラバーサル禁止、シンボリックリンク禁止、圧縮率の異常(zip bomb)を検知

#### `manifest.json`(schema_version 1)

```json
{
  "schema_version": 1,
  "id": "modile",
  "name": "Modile",
  "version": "1.0.0",
  "description": "Moodle の課題・教材・成績を AI から参照する",
  "author": { "name": "kurosiko", "url": "https://github.com/kurosiko" },
  "min_host_version": "0.1.0",
  "runtime": { "kind": "wasm-component", "world": "yadori:plugin/plugin@0.1.0", "entrypoint": "plugin.wasm" },
  "permissions": {
    "network": [
      { "host": "moodle.example.edu", "schemes": ["https"], "ports": [443] }
    ],
    "storage": { "kind": "private", "quota_mb": 10 },
    "notifications": true,
    "contacts": false,
    "location": false,
    "calendar": false,
    "camera": false
  },
  "secrets": [
    { "key": "moodle_token", "label": "Moodle トークン", "required": true }
  ],
  "config_schema": {
    "type": "object",
    "properties": {
      "base_url": { "type": "string", "format": "uri", "title": "Moodle URL" }
    },
    "required": ["base_url"]
  },
  "tools": [
    {
      "name": "list_assignments",
      "title": "課題一覧の取得",
      "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": true },
      "default_policy": "allow"
    },
    {
      "name": "submit_assignment",
      "title": "課題の提出",
      "annotations": { "readOnlyHint": false, "destructiveHint": true },
      "default_policy": "ask"
    }
  ],
  "limits": { "memory_mb": 64, "timeout_ms": 30000, "max_output_kb": 512 }
}
```

検証ルール:

- `id`: `^[a-z][a-z0-9_]{1,23}$`。公開名 `{id}__{tool}` が 64 文字以内に収まること
- `tools[].name`: `^[a-z][a-z0-9_]{0,38}$`。実行時の `list-tools` と**名前の集合が完全に一致する**こと(一致しなければ有効化しない)。説明文と入力スキーマは実行時の値を正とする。説明文は 2 KB まで、入力スキーマは 16 KB まで
- `permissions.network[].host`: 完全一致か、先頭のみ `*.` を許す。IP リテラル、`localhost`、`*` 単体は禁止
- `default_policy` は提案にすぎない。**書き込み系 (`readOnlyHint: false`) を `allow` にするとインストール画面で警告し**、既定値は `ask` に上書きする
- `limits` の上限: memory 256 MB、timeout 120 秒、output 2 MB。既定値を超える要求は確認画面で明示する
- `config_schema` で使える型: string(`format: uri|email` を許可)/ number / integer / boolean / enum。ネストは 1 段まで

### 7.2 WIT インターフェース(草案 v0.1.0)

```wit
package yadori:plugin@0.1.0;

interface types {
  record tool-annotations {
    read-only: bool, destructive: bool, idempotent: bool, open-world: bool,
  }
  record tool-def {
    name: string,
    title: option<string>,
    description: string,
    input-schema: string,          // JSON Schema (JSON 文字列)
    output-schema: option<string>,
    annotations: tool-annotations,
  }
  variant content {
    text(string),
    json(string),
    image(tuple<string, list<u8>>),       // (mime, bytes)
    resource-link(tuple<string, string>), // (uri, name)
  }
  record call-context {
    request-id: string,
    client-id: string,
    profile: string,
    locale: string,
  }
  record call-result {
    content: list<content>,
    structured: option<string>,   // structuredContent (JSON)
    is-error: bool,
  }
  variant tool-error {
    invalid-input(string),
    not-configured(string),
    upstream(string),
    internal(string),
  }
}

/// プラグイン専用の KV(容量はマニフェストで指定)
interface kv {
  get: func(key: string) -> option<list<u8>>;
  set: func(key: string, value: list<u8>) -> result<_, string>;
  delete: func(key: string);
  list-keys: func(prefix: string) -> list<string>;
}

/// マニフェストで宣言したキーだけ取得できる
interface secrets {
  get: func(key: string) -> option<string>;
}

interface config {
  get: func() -> string;   // config_schema で検証済みの JSON
}

interface log {
  enum level { trace, debug, info, warn, error }
  log: func(level: level, message: string);
}

interface progress {
  report: func(progress: f64, total: option<f64>, message: option<string>);
}

interface notify {
  notify: func(title: string, body: string) -> result<_, string>;
}

interface tools {
  use types.{tool-def, call-context, call-result, tool-error};
  list-tools: func() -> list<tool-def>;
  call-tool: func(name: string, arguments: string, ctx: call-context) -> result<call-result, tool-error>;
}

/// 基本の world。通知などの能力は world を分けず、import の有無で判定する
world plugin {
  import wasi:clocks/wall-clock@0.2.0;
  import wasi:clocks/monotonic-clock@0.2.0;
  import wasi:random/random@0.2.0;
  import wasi:http/outgoing-handler@0.2.0;  // permissions.network が空ならリンクしない
  import kv;
  import secrets;
  import config;
  import log;
  import progress;
  import notify;                            // permissions.notifications=false ならリンクしない
  export tools;
}
```

- **能力の静的検査**: インストール時にコンポーネントの import 一覧を取り出し、マニフェストで許可されていない能力を import していれば**拒否**する。同時に、Linker には許可した能力だけを登録する(二重の防御)
- WASI のファイルシステム・ソケット・環境変数・CLI は**リンクしない**。import していれば拒否する
- WIT の互換性: マイナーバージョンでは追加のみ行う。破壊的な変更はメジャーバージョンを上げ、ホストは 2 世代をサポートする

### 7.3 WASM ランタイム (`yadori-runtime`)

| 項目 | 設計 |
|---|---|
| Engine | アプリ全体で 1 つ。`async_support(true)`、`epoch_interruption(true)`、`wasm_backtrace_details` は debug ビルドだけ有効 |
| コンパイル | インストール時に `Engine::precompile_component` で `.cwasm` を生成し、アプリの専用ディレクトリにキャッシュする。キーは `(sha256(wasm), wasmtime バージョン, target)`。不一致なら再コンパイル |
| 実行モード | `cranelift`(既定)と `pulley`(設定で切り替え。Play 版の候補)。`Config::target("pulley64")` |
| インスタンス化 | プラグインごとに `InstancePre` を保持し、**呼び出しごとに新しい `Store` を作る** |
| メモリ | `StoreLimitsBuilder::memory_size(limits.memory_mb)`、テーブルとインスタンス数も制限する |
| CPU 時間 | epoch を 10 ms ごとに進めるタスク。期限 = `timeout_ms / 10` epoch。超えたらトラップし、`timeout` エラーにする |
| 同時実行 | 全体で 4、プラグインごとに 2(セマフォ)。超えた分は待たせ、5 秒待っても空かなければ `busy` |
| 出力 | `call-result` を合計して `max_output_kb` を超えたら切り詰めず、`output_too_large` エラーにする |
| HTTP | `WasiHttpView::send_request` を上書きし、§7.3.1 の検査をすべて通ったものだけ送る |
| トラップ | トラップしたら、その呼び出しを `internal` エラーにする。連続 5 回トラップしたらプラグインを自動で無効にし、通知する |

#### 7.3.1 ネットワーク検査 (Egress Guard)

1. スキーム・ホスト・ポートがマニフェストの許可リストに合うか
2. `hickory-resolver` で名前解決し、**解決した全 IP** がプライベート / ループバック / リンクローカル / CGNAT / マルチキャストでないか
3. 検査した IP に固定して接続する(`reqwest` の `resolve` で上書き)
4. リダイレクトは自動で追わない(3xx をそのままプラグインに返す)
5. リクエストボディは 10 MB まで、レスポンスは 20 MB まで、1 呼び出しあたり 50 リクエストまで、タイムアウトは 20 秒
6. 監査ログには「ホスト・メソッド・ステータス・バイト数」だけを残す(パスやクエリは残さない)

### 7.4 ポリシーエンジン (`yadori-policy`)

純粋関数として実装し、I/O を持たない。表駆動テストで網羅する。

```rust
pub fn decide(input: &DecisionInput, state: &PolicyState, now: Timestamp) -> Decision;

pub struct DecisionInput { client_id, grant_id, profile_id, plugin_id, tool, annotations }
pub enum Decision {
    Allow { reason: Reason },
    Ask { reason: Reason, timeout: Duration },
    Deny { reason: Reason },
}
```

評価順(先に当たったものが優先。**拒否が常に勝つ**):

1. グラントが無効・期限切れ・失効済み → `Deny(grant_invalid)`
2. プラグインが無効、またはプロファイルに含まれていない → `Deny(not_in_profile)`
3. グラントの scope にツールの種類が含まれていない(`tools:read` / `tools:write`)→ `Deny(scope)`
4. クライアントごとのツール上書き(`deny` > `ask` > `allow-until` > `allow`)
5. プロファイルごとのツール上書き
6. ユーザーが設定したツールのポリシー
7. マニフェストの `default_policy`(書き込み系は最低でも `ask`)
8. どれにも当たらない → `Ask`

- `allow-until`: Modile の「一時的な変更許可・提出許可」を一般化したもの。最大 24 時間、期限が過ぎると元のポリシーに戻る
- `ask` の待ち時間は既定 45 秒(クライアントのタイムアウトより短くする。M0 で実測して調整)
- 承認通知の選択肢: 「今回だけ許可」「このクライアントに 1 時間許可」「拒否」
- レート制限: クライアントとツールの組ごとに毎分 30 回(設定で変更可)

### 7.5 MCP 層 (`yadori-mcp`)

端末側が扱うメソッド(リレー経由・ローカル共通):

| メソッド | 端末 | リレー |
|---|---|---|
| `initialize` / `notifications/initialized` / `ping` | ローカル接続のときだけ | 処理する |
| `tools/list` | カタログを生成してリレーに送る | キャッシュから返す |
| `tools/call` | 処理する | 転送する |
| `notifications/cancelled` | 処理する(実行中の Store の epoch を即時に期限切れにする) | 転送する |
| `notifications/progress` | プラグインの `progress.report` から生成する | SSE で中継する |
| `notifications/tools/list_changed` | カタログ更新時に送る | 開いている GET の SSE に流す |

- **対応するプロトコルバージョン**: `2025-06-18` と `2025-11-25`(M0 で、その時点の最新を確認して追加)。リレーが交渉し、決まったバージョンを `req` フレームで端末に伝える
- ツールの公開名 `modile__list_assignments` を内部の `(plugin_id, tool)` に戻す
- エラーの扱い: ポリシーで拒否されたとき・プラグインのエラー・タイムアウトは **`CallToolResult { isError: true }`** で返し、AI が状況を理解できるようにする。JSON-RPC エラーにするのは、プロトコル違反と、存在しないツールのときだけ
- **カタログ**: プロファイル単位で `{tools: [...], etag}` を生成する。ポリシーが `deny` のツールはカタログから除く

ローカル transport(hostd 用):

- stdio(Claude Desktop / Claude Code のローカル接続用)
- `127.0.0.1` の Streamable HTTP(認証は起動ごとに生成するトークン。デバッグ用)

### 7.6 トンネルとリレープロトコル (v1)

- 接続先: `wss://{relay}/v1/devices/{device_id}/tunnel`
- 認証: `Authorization: Bearer <端末 JWT>`。ES256 で Keystore 鍵を使って署名し、`{sub: device_id, aud: relay, iat, exp: +60s, jti}`。リレーは登録済みの公開鍵で検証し、`jti` で再利用を防ぐ
- フレームは JSON テキスト。すべてに `v: 1` と `t`(種別)を持つ。1 フレームの上限は 1 MiB。超える場合は `chunk` で分割する(MVP では出力上限 512 KB なので不要)

| 方向 | `t` | 内容 |
|---|---|---|
| R→D | `req` | `{id, sid, proto, client: {id, name}, grant: <JWS>, body: <JSON-RPC>}` |
| D→R | `evt` | `{id, body: <JSON-RPC notification>}`(progress など) |
| D→R | `res` | `{id, body: <JSON-RPC response>}`。最終応答 |
| R→D | `cancel` | `{id, reason}`(クライアントが切断したとき) |
| D→R | `catalog` | `{profile, etag, tools: [...]}` |
| D→R | `notify` | `{profile, body}`(list_changed など) |
| R→D | `consent_req` | `{cid, client: {id, name, redirect_host}, profile, scopes, match_code, expires_at}` |
| D→R | `consent_res` | `{cid, approved, grant?: <JWS>}` |
| D→R | `revoke` | `{grant_id}` |
| 双方向 | `ping` / `pong` | アプリ層の生存確認。リレーは `setWebSocketAutoResponse` で応答し、DO を起こさない |
| 双方向 | `bye` | `{reason, retry_after_ms?}` |

再接続: 指数バックオフ(初期 1 秒、上限 60 秒、±20% のジッター)。ネットワーク変化 (`ConnectivityManager` のコールバック) で即座に再試行する。

### 7.7 リレー(Cloudflare Workers)

#### ルート

| メソッドとパス | 内容 |
|---|---|
| `POST /v1/devices` | 端末登録 `{public_key (JWK), fcm_token, app_version}` → `{device_id}`。IP ごとにレート制限 |
| `PUT /v1/devices/{id}/push` | FCM トークンの更新(端末 JWT が必要) |
| `GET /v1/devices/{id}/tunnel` | WebSocket へのアップグレード → `DeviceHub` |
| `POST/GET/DELETE /d/{id}/p/{profile}/mcp` | MCP Streamable HTTP |
| `GET /.well-known/oauth-protected-resource/d/{id}/p/{profile}/mcp` | RFC 9728 |
| `GET /.well-known/oauth-authorization-server` | RFC 8414。`client_id_metadata_document_supported: true` |
| `GET /authorize`、`GET /authorize/wait` | 認可ページ。照合コードを表示し、端末の承認を待つ(long poll) |
| `POST /token` | `authorization_code`(PKCE S256 必須)/ `refresh_token`(ローテーション) |
| `POST /register` | DCR (RFC 7591)。redirect_uri の許可リストを適用する |
| `GET /healthz` | |

#### Durable Object `DeviceHub`(`device_id` ごとに 1 つ、SQLite ストレージ)

| テーブル・状態 | 内容 |
|---|---|
| `device` | 公開鍵、FCM トークン、作成日時 |
| `catalogs` | `profile → {etag, tools_json}` |
| `grants` | `grant_id, client_id, profile, scopes, exp, jws, revoked` |
| `refresh_tokens` | ハッシュで保存。ファミリー ID を持たせ、再利用を検知したらファミリーごと失効させる |
| `consents` | 保留中の同意(5 分で失効) |
| メモリ | WebSocket(Hibernation)、保留中の要求 `Map<rid, resolver>`、SSE ストリーム |

- **ペイロードを保存しない**: `req` / `res` の `body` はメモリ上でのみ扱い、ストレージにもログにも書かない。テストで、ログ出力にペイロードの断片が含まれないことを検査する
- Wake: トンネルがなければ FCM HTTP v1 API に `{data: {t: "wake", rid}, android: {priority: "high", ttl: "15s"}}` を送る。サービスアカウント JWT は `jose` で署名し、アクセストークンを 50 分キャッシュする
- 期限: `WAKE_TIMEOUT_MS = 15000`、`CALL_TIMEOUT_MS = 90000`。超えたら `isError` の結果「端末が応答しません(スマホがオフラインかもしれません)」を返す
- 環境: `dev`(ローカル)/ `staging`(`*.workers.dev`)/ `production`(独自ドメイン)。セルフホスト手順を `relay/README.md` に書く

### 7.8 OAuth と端末署名グラント

- アクセストークン: リレーが署名する JWT (ES256、1 時間)。`{sub: grant_id, aud: <resource URL>, client_id, scope}`。`aud` は `/d/{id}/p/{profile}/mcp` に一致させる(RFC 8707 の `resource` パラメータ)
- リフレッシュトークン: 不透明な値で 30 日。使うたびにローテーションする
- **グラント**: 端末の Keystore 鍵で署名した JWS

```json
{ "iss": "dev_7f3k...", "gid": "g_01J...", "cid": "https://chatgpt.com/.../client.json",
  "prof": "university", "scp": ["tools:read", "tools:write"], "iat": 1766400000, "exp": 1774176000 }
```

- 端末は転送された要求ごとに、①署名 ②`exp` ③ローカルの失効リスト ④`cid` と `prof` がアクセストークンの内容と一致するか(リレーが要求に添えて送る)を検証する
- 失効は端末が正とする。端末でグラントを削除したらすぐに `revoke` フレームを送り、リレーは対応するリフレッシュトークンを失効させる。オフライン中に削除した場合も、次に接続した時点で端末側が拒否する
- 照合コード: 認可ページとスマホに同じ 2 桁の数字を表示し、ユーザーが自分で始めた接続か確認する。同意要求は端末ごとに毎時 10 件まで
- クライアント登録: CIMD を優先し、DCR も受け付ける。Modile で得た ChatGPT と Gemini の違いの知見を `relay/src/oauth/providers.ts` に移植する

### 7.9 データストア(端末側 SQLite)

```sql
CREATE TABLE plugins (
  id TEXT PRIMARY KEY, version TEXT NOT NULL, name TEXT NOT NULL,
  publisher_key TEXT NOT NULL, wasm_sha256 TEXT NOT NULL,
  manifest_json TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0,
  installed_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE TABLE plugin_permissions (       -- ユーザーが承認した能力
  plugin_id TEXT NOT NULL, capability TEXT NOT NULL, granted INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, capability)
);
CREATE TABLE profiles (id TEXT PRIMARY KEY, slug TEXT UNIQUE NOT NULL, name TEXT NOT NULL);
CREATE TABLE profile_plugins (profile_id TEXT, plugin_id TEXT, PRIMARY KEY (profile_id, plugin_id));
CREATE TABLE tool_policies (            -- scope: global | profile:<id> | client:<id>
  scope TEXT NOT NULL, plugin_id TEXT NOT NULL, tool TEXT NOT NULL,
  policy TEXT NOT NULL, until_ts INTEGER,
  PRIMARY KEY (scope, plugin_id, tool)
);
CREATE TABLE grants (
  id TEXT PRIMARY KEY, client_id TEXT NOT NULL, client_name TEXT, profile_id TEXT NOT NULL,
  scopes TEXT NOT NULL, created_at INTEGER NOT NULL, expires_at INTEGER NOT NULL, revoked_at INTEGER
);
CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, request_id TEXT NOT NULL,
  client_id TEXT, profile_id TEXT, plugin_id TEXT, tool TEXT,
  decision TEXT NOT NULL, reason TEXT, duration_ms INTEGER, status TEXT,
  args_preview TEXT,                    -- 既定では NULL。設定で有効にした場合だけ、伏せ字にして保存
  output_bytes INTEGER, egress_json TEXT
);
CREATE INDEX audit_ts ON audit_log(ts);
CREATE TABLE kv (plugin_id TEXT, key TEXT, value BLOB, PRIMARY KEY (plugin_id, key));
CREATE TABLE secrets (plugin_id TEXT, key TEXT, sealed BLOB NOT NULL, PRIMARY KEY (plugin_id, key));
CREATE TABLE plugin_config (plugin_id TEXT PRIMARY KEY, config_json TEXT NOT NULL);
```

- 監査ログは 30 日で削除する(設定で変更可)。エクスポートは JSONL
- 秘密情報は `Platform::seal` / `open`(Keystore の AES-GCM)で封印したものだけを保存する。平文はメモリ上で `Zeroizing` に包む

### 7.10 Rust コアと Platform 抽象

```rust
// yadori-core: Android と hostd の違いを Platform trait に閉じ込める
pub trait Platform: Send + Sync {
    fn device_public_key(&self) -> Vec<u8>;                      // SEC1 / JWK
    fn sign(&self, data: &[u8]) -> Result<Vec<u8>>;               // ES256(端末鍵)
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>>;
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>>;
    fn notify(&self, n: UserNotification) -> Result<()>;          // プラグイン通知、実行中通知
    fn request_approval(&self, req: ApprovalRequest);             // ask。結果は resolve_approval で返す
    fn request_consent(&self, req: ConsentRequest);               // OAuth 同意
    fn on_event(&self, ev: CoreEvent);                            // 状態変化、ログ
}
```

- Android: Kotlin の callback interface として実装する (UniFFI)
- hostd: ファイルに保存した鍵と、ターミナルでのプロンプト(または `--auto-approve` のデバッグ専用フラグ)で実装する

UniFFI で公開する API(抜粋):

```rust
#[uniffi::export]
impl YadoriCore {
    #[uniffi::constructor] fn new(config: CoreConfig, platform: Arc<dyn Platform>) -> Result<Arc<Self>>;
    async fn start(&self) -> Result<()>;
    async fn stop(&self);
    fn status(&self) -> CoreStatus;
    async fn on_push(&self, data: HashMap<String, String>) -> Result<()>;  // FCM
    async fn connect_tunnel(&self, reason: ConnectReason) -> Result<()>;
    async fn disconnect_tunnel(&self);
    async fn inspect_package(&self, bytes: Vec<u8>) -> Result<InstallPreview>;
    async fn install_package(&self, preview_id: String, decisions: PermissionDecisions) -> Result<()>;
    fn list_plugins(&self) -> Vec<PluginInfo>;
    fn set_plugin_enabled(&self, id: String, enabled: bool) -> Result<()>;
    fn set_tool_policy(&self, scope: PolicyScope, plugin: String, tool: String, policy: Policy) -> Result<()>;
    fn set_plugin_config(&self, id: String, config_json: String) -> Result<()>;
    fn set_plugin_secret(&self, id: String, key: String, value: String) -> Result<()>;
    fn list_profiles(&self) -> Vec<ProfileInfo>;
    fn upsert_profile(&self, p: ProfileInput) -> Result<ProfileInfo>;
    fn endpoint_url(&self, profile_slug: String) -> Result<String>;
    fn list_grants(&self) -> Vec<GrantInfo>;
    async fn revoke_grant(&self, id: String) -> Result<()>;
    fn resolve_approval(&self, id: String, decision: ApprovalDecision);
    fn resolve_consent(&self, id: String, approved: bool);
    fn query_audit(&self, q: AuditQuery) -> Vec<AuditEntry>;
}
```

- tokio ランタイムはコア内部で 1 つだけ作る(worker 2 スレッド)
- panic は FFI の境界で捕まえ、例外として Kotlin に返す。panic hook で logcat に出力する

### 7.11 Android アプリ

#### コンポーネント

| クラス | 役割 |
|---|---|
| `YadoriApp` | `AppContainer` を初期化し、`YadoriCore` を生成する(プロセスごとに 1 つ) |
| `YadoriMessagingService` (FCM) | `onNewToken` → リレーに登録。`onMessageReceived` → 高優先度か確認 → `TunnelService` を開始 → `core.onPush` |
| `TunnelService` (FGS) | トンネルの生存期間を管理する。「待機中」または「◯◯ が実行中」の通知を表示する。アイドル 120 秒で停止。`onTimeout` で即座に停止する |
| `ApprovalReceiver` | 通知のアクション(許可・拒否)→ `core.resolveApproval` |
| `ConsentActivity` | OAuth 同意画面(通知から開く。ロック画面の上には表示しない) |
| `PlatformBridge` | `Platform` の実装(Keystore、通知、イベントを Flow に変換) |
| `KeystoreManager` | 端末鍵 (`yadori_device_key`、P-256) と封印鍵 (`yadori_seal_key`、AES-256-GCM) |

#### FGS の種類(M0 の結果で確定)

| モード | 候補 | 備考 |
|---|---|---|
| オンデマンド(既定) | `dataSync` | 1 回は数分なので 6 時間の枠を使い切らない。累計を記録し、5 時間を超えたら警告 |
| 常駐(任意) | `specialUse`(GitHub 版)/ `dataSync` + `onTimeout` でオンデマンドに戻す(Play 版) | 充電中のみ、などの条件を付けられるようにする |

#### 画面(5 タブ)

| タブ | 内容 |
|---|---|
| Home | 稼働状態、リレーの接続状態、プラグインとツールの数、直近の実行、接続を追加するボタン |
| Plugins | インストール済み一覧、ファイルからインストール、詳細(ツール一覧とポリシー、権限、設定、秘密情報) |
| Connections | プロファイル(含めるプラグイン、URL の共有と QR)、接続中のクライアント(グラント)と失効 |
| Security | 能力ごとの一覧(どのプラグインがネットワーク・通知などを使うか)、既定ポリシー、`allow-until` の残り時間 |
| Logs | 監査ログ(絞り込み、詳細、JSONL エクスポート)、デバッグログ(debug ビルドのみ) |

debug ビルドだけの**開発者メニュー**: リレー URL の上書き、Wake の疑似発火、トンネルの強制切断・再接続、コア状態のダンプ、フレームの記録 ON/OFF、Pulley への切り替え。

#### Android の権限

`INTERNET`、`POST_NOTIFICATIONS`、`FOREGROUND_SERVICE`、`FOREGROUND_SERVICE_DATA_SYNC`(と `..._SPECIAL_USE`。GitHub 版のみ)、`RECEIVE_BOOT_COMPLETED`(常駐モード)。端末能力の権限(カレンダーなど)は、プラグインを有効にするときに必要な分だけ要求する(フェーズ 2)。

### 7.12 hostd と開発者 CLI

```
yadori-hostd --data-dir ./.yadori --stdio                    # Claude Code などのローカル接続
yadori-hostd --data-dir ./.yadori --http 127.0.0.1:8931      # Inspector 用
yadori-hostd --data-dir ./.yadori --relay http://localhost:8787 # リレー経由(Android と同じ経路)
yadori-hostd ... --trace --record-frames ./frames.jsonl

yadori plugin new hello            # Rust テンプレート
yadori plugin build                # cargo build --target wasm32-wasip2 --release
yadori plugin pack --key dev.key   # .yadori を生成して署名
yadori plugin inspect x.yadori     # マニフェスト、import、署名を表示
yadori plugin run x.yadori --tool hello --args '{"name":"a"}' [--allow-net] [--secret k=v]
yadori keygen dev.key
```

### 7.13 Modile プラグインの移植 (M5)

1. **Modile リポジトリ側**: `moodle-api` の HTTP 層を `trait HttpClient` に抽象化し、`reqwest` 実装を feature で分ける(Modile 側のブランチ `refactor/http-abstraction`)
2. **Yadori 側**: `plugins/modile` で `moodle-api` を git 依存として取り込み、`wasi:http` 版の `HttpClient` を実装する
3. 認証: MVP ではユーザーがトークンを入力する(`secrets.moodle_token`)。パスワードでログインしてトークンを取る処理は、`login/token.php` が使えるサイトならプラグイン内で行う。SSO が必要なサイトは F-36 (`host-auth`) で対応する
4. ツール: Modile の読み取り 15 ツールを移植する。変更・提出系は `default_policy: ask` で用意し、`allow-until` で Modile の「一時モード」を再現する
5. 受け入れ: Modile の既存テストと fixture を流用する。実サイトでの検証手順は Modile の `docs/live-verification.md` に従う

---

## 8. マイルストーン

期間は 1 人のパートタイム開発を想定した目安。各マイルストーンに作業ブランチを用意してある([03-git-workflow.md](03-git-workflow.md))。

```mermaid
flowchart LR
  M0["M0 基盤と技術検証\n2 週"] --> M1["M1 コアとランタイム\n3 週"] --> M2["M2 リレーと OAuth\n3 週"] --> M3["M3 Android 基盤\n3 週"] --> M4["M4 権限 UI\n2 週"] --> M5["M5 Modile 移植\n2 週"] --> M6["M6 堅牢化とベータ\n2 週"]
  M0 -.spike.-> S1["spike/wasmtime-android"]
  M0 -.spike.-> S2["spike/relay-wake-latency"]
  M0 -.spike.-> S3["spike/client-compat"]
```

### M0: 基盤と技術検証 — `feat/m0-foundation`(+ spike ブランチ 3 本)

作業:

- [x] モノレポの骨組み(§6 のディレクトリ、空のクレート、`mise.toml`、`rust-toolchain.toml`、`.editorconfig`)
- [x] CI: `rust.yml`(fmt / clippy `-D warnings` / test / cargo-deny)、`relay.yml`(tsc / vitest)、`android.yml`(assembleDebug / lint / unit test)、`plugins.yml`(wasm32-wasip2 のビルド)
- [x] `scripts/build-android-libs.sh`(cargo-ndk → `android/core-bridge/src/main/jniLibs`、UniFFI のバインディング生成)
- [x] **S1 `spike/wasmtime-android`**: 最小の Android アプリから Rust を呼び、`hello` コンポーネントを Cranelift と Pulley の両方で実行する。計測項目: コンパイル時間、実行時間、APK サイズの増分、Android 14/15/16 実機での動作
- [x] **S2 `spike/relay-wake-latency`**: DO の WebSocket Hibernation と FCM の高優先度メッセージで、スリープ中の端末(`dumpsys deviceidle force-idle`)を起こし、WebSocket 接続までの遅延を 50 回測る。6 時間の FGS 上限を短縮した状態で `onTimeout` の挙動も確認する
- [ ] **S3 `spike/client-compat`**: 固定ツール 1 個を返す最小の MCP サーバーを workers.dev に置き、端末ごとの URL・OAuth (CIMD/DCR)・`isError`・SSE・タイムアウト(30/60/90 秒の遅延応答)を ChatGPT / Claude / Claude Code / Inspector で確認する
- [ ] 検証結果を `docs/spikes/S1..S3.md` と ADR に記録し、[レビュー §6](00-concept-review.md) の Q1〜Q5 を確定させる

受け入れ条件:

- CI がすべて通る(空のプロジェクトでも)
- S1〜S3 の結果が文書化され、FGS の種類、Wake のタイムアウト、Cranelift と Pulley のどちらを既定にするかが ADR で決まっている
- 計測結果が §1.3 の目標を満たさない場合、計画の修正案が書かれている

> [!NOTE]
> 2026-12-23、S2 の強制 Doze 下 50 回実配信本計測（50/50 成功・`connected_ms` p50 `787 ms` / p95 `1014 ms`）、`onTimeout` 後の実高優先度 FCM 拒否ハンドリング（`D-M0-S2-2`）、および全一時リソースのクリーンアップ（`D-M0-S2-CLEANUP`）が完了し、ADR-0006 の実行方式（Cranelift）・FGS 種別（`dataSync`）・Wake 期限（15 秒）が確定した。S3 の ChatGPT / Claude Web 実画面接続確認および呼び出しタイムアウトの最終確認のみ [docs/verification/deferred.md](verification/deferred.md) で継続管理する。

### M1: コアとランタイム — `feat/m1-core-runtime`

作業:

- [x] `wit/yadori-plugin` v0.1.0 と `sdk/rust/yadori-plugin-sdk`(`export_plugin!` マクロ、Rust `wasm32-wasip2` 向け `wasi:cli/*` 空スタブ対応は [ADR-0007](adr/0007-wasip2-std-cli-stubs.md))
- [x] `yadori-manifest`(型、JSON Schema、検証ルール §7.1)
- [x] `yadori-package`(zip の安全性、署名と検証、TOFU)
- [x] `yadori-runtime`(Engine、事前コンパイルとキャッシュ、Linker の能力制御、静的な import 検査、制限、Egress Guard)
- [x] `yadori-policy`(§7.4 の全規則。表駆動テスト 49 ケース + 境界検査 11 ケース + proptest 3 件)
- [x] `yadori-store`(マイグレーション、KV、監査ログ、封印済み秘密情報)
- [x] `yadori-mcp`(ツールの集約、`tools/call`、`isError` への変換、キャンセル、progress)、stdio / HTTP transport
- [x] `yadori-core`(ファサード、`Platform` trait)、`yadori-hostd`、`yadori-cli`
- [x] `plugins/hello`、`plugins/echo-http`、`plugins/testing/evil-*`(M6 で完成させるスイートのうち、ランタイムに関わるものを先に作る)

受け入れ条件:

- `claude mcp add yadori -- yadori-hostd --stdio` で接続し、`hello__greet` と `echo_http__fetch`(許可ドメイン)を呼べる
- MCP Inspector から `--http` に接続し、ツール一覧と呼び出しが通る
- 許可していないドメインへの HTTP、`notify` の無断 import、無限ループ、メモリ爆弾が、それぞれ期待どおりのエラーになる(自動テスト)
- 監査ログにすべての呼び出しが記録される
- `cargo test --workspace` のカバレッジ: `yadori-policy` 90% 以上、それ以外 70% 以上(目安)

### M2: リレーと OAuth — `feat/m2-relay`

作業:

- [x] `relay/`(Hono、ルート §7.7、`DeviceHub` DO、SQLite スキーマ)
- [x] MCP のセッション層(`initialize` の交渉、`Mcp-Session-Id`、カタログからの `tools/list`、`tools/call` の転送、SSE、GET ストリーム、DELETE)
- [x] OAuth AS(メタデータ、`/authorize` の照合コード画面、`/token`、PKCE、CIMD の取得と検証、DCR、リフレッシュのローテーション)
- [x] 端末署名グラントの発行・検証・失効(Rust と TS の両方)
- [x] `yadori-proto` から TS の型を生成し、フレームの互換性テスト(Rust と TS で同じ fixture を読む)
- [x] `yadori-tunnel`(接続、端末 JWT、再接続、多重化、`cancel`)
- [x] FCM 送信の実装(M2 ではモックし、実機は M3)
- [x] hostd の `--relay` モード(同意はターミナルで行う)

受け入れ条件:

- `wrangler dev` と `yadori-hostd --relay` で、MCP Inspector が OAuth を通って `hello__greet` を呼べる
- staging(workers.dev)で、Claude と ChatGPT から hostd 経由のツールを呼べる
- 失効したグラントでの呼び出しは、リレーを経由しても端末で拒否される(リレーの検証を切った状態でもテストする)
- 要求と応答の本文がリレーのログとストレージに残らないことを、テストで確認する
- トンネルが切れているときに 15 秒で「端末が応答しません」の `isError` が返る

> [!NOTE]
> 2026-12-23、M2 の全作業と自動検証（[docs/verification/m2.md](verification/m2.md)）を完了。staging (`workers.dev`) での Claude / ChatGPT 実画面接続は外部クライアント操作を伴うため [docs/verification/deferred.md](verification/deferred.md) の `D-M2-STAGING-1` として保留し、完了扱いにはしない。

### M3: Android 基盤 — `feat/m3-android-shell`

作業:

- [x] Gradle の構成(`app`、`core-bridge`)、Version Catalog、ビルドフレーバー(`github` / `play`)
- [x] UniFFI の統合、`YadoriApp` での初期化、`PlatformBridge`
- [x] `KeystoreManager`(端末鍵、封印鍵、StrongBox を優先)
- [x] 端末登録、FCM(`google-services`)、`YadoriMessagingService`
- [x] `TunnelService`(FGS、通知、アイドル停止、`onTimeout`、累計時間の記録)
- [x] 接続を追加する流れ(プロファイル作成 → URL と QR → 同意通知 → `ConsentActivity`)
- [x] Home 画面と最小の Connections 画面。テスト用に `hello` を同梱(assets から初回起動時にインストール)

受け入れ条件:

- 実機(Android 14/15/16 のうち 2 台以上)で、画面をオフにしてから 30 分後に Claude から `hello__greet` を呼べる。初回応答は §1.3 の目標以内
- アプリを強制停止したあと、FCM で復帰する(※ 強制停止中は FCM を受け取れないことを確認し、UI で案内する)
- 同意画面で拒否すると、クライアント側で認可エラーになる
- 6 時間の FGS 上限を短縮した状態で、クラッシュしない

> [!NOTE]
> 2026-12-23、M3 の非 ADB 範囲（実装・同梱 `hello.yadori`・lint・JVM 単体テスト・両フレーバー APK 検査）を [docs/verification/m3.md](verification/m3.md) で完了。上記の実機 / ADB / Firebase 受け入れ確認は [docs/verification/deferred.md](verification/deferred.md) の `D-M3-*` としてスキップ・記録し、完了扱いにはしない。

### M4: 権限 UI とプラグイン管理 — `feat/m4-permissions-ui`

作業:

- [x] SAF でのファイル選択 → `inspect_package` → 権限の確認画面(能力、ネットワーク先、ツール、警告、発行者鍵の指紋)
- [x] Plugins タブ(一覧、有効・無効、更新、削除)と詳細画面(ツールごとのポリシー、`allow-until`)
- [x] `config_schema` からのフォーム自動生成、秘密情報の入力(マスク表示、上書きのみ可)
- [x] `ask` の承認通知(アクションボタン 3 つ、タイムアウト時に通知を消す)
- [x] Security タブ、Logs タブ(監査ログ、絞り込み、エクスポート)
- [x] プロファイルの編集(含めるプラグイン、プロファイルごとのポリシー)、カタログの再送、「AI 側で更新してください」の案内

受け入れ条件:

- `echo-http` をファイルからインストールし、権限を確認・設定して、Claude から使える
- 書き込み系のツールを呼ぶと承認通知が出て、許可・拒否・タイムアウトがそれぞれ AI 側に正しく伝わる
- Compose UI テスト: インストールの流れ、ポリシー変更、失効
- TalkBack で主要な画面を操作できる。フォントサイズ 200% でもレイアウトが崩れない

> [!NOTE]
> 2026-12-23、M4 の非 ADB 範囲（UI 実装・JVM 単体テスト・Compose UI テストのコンパイル・lint・APK 検査）は [docs/verification/m4.md](verification/m4.md) に記録。実機での `echo-http` + Claude 接続、承認通知の実連携、Compose 計測テスト実行、TalkBack / フォントサイズ 200% の実画面確認は [docs/verification/deferred.md](verification/deferred.md) の `D-M4-*` としてスキップ・記録し、完了扱いにはしない。

### M5: Modile の移植 — `feat/m5-modile-plugin`

作業: §7.13 の 1〜5

受け入れ条件:

- 実機の Yadori に Modile プラグインを入れ、ChatGPT と Claude から読み取り 15 ツールが動く
- 提出系のツールは、`ask` で承認したとき、または `allow-until` の期間中だけ実行される
- プラグインのネットワーク先が、マニフェストのドメインに限られていることを監査ログで確認できる

> [!NOTE]
> 2026-12-23、[ADR-0008](adr/0008-modile-plugin-self-contained.md) に基づき `plugins/modile`（読み取り 15 + 変更・提出 8 の計 23 ツール）を自己完結型 WASM コンポーネントとして実装し、fixture ベースの `YadoriCore` 統合テスト（`crates/yadori-core/tests/modile_plugin.rs`）で全 15 読み取りツール・`ask`/`allow-until`・Egress Guard・監査ログ秘密情報非漏洩を [docs/verification/m5.md](verification/m5.md) で検証済み。実 Moodle サイト・Android 実機・ChatGPT / Claude での確認は [docs/verification/deferred.md](verification/deferred.md) の `D-M5-LIVE-1` として保留し、完了扱いにはしない。

### M6: 堅牢化とベータ — `feat/m6-hardening`

作業:

- [x] 悪意あるプラグインのテストスイートを完成させる([02-testing-and-debugging.md](02-testing-and-debugging.md) §2.2 の一覧)
- [x] 脅威モデル(STRIDE)の文書化とセルフレビュー。`cargo-deny` / `cargo-audit` / `npm audit` / Android lint の security ルール
- [x] 常駐モード(F-24)
- [ ] 24 時間のソークテスト(Wake 100 回、成功率 99% 以上)、Battery Historian による計測
- [x] クライアント互換性の表を更新する
- [x] リリースの自動化(タグ → 署名済み APK と SHA256SUMS → GitHub Releases、リレーを production にデプロイ)
- [x] ユーザー向けドキュメント(セットアップ、権限、セルフホスト)とプラグイン開発ガイド

受け入れ条件:

- §1.3 の成功指標をすべて満たす(満たせない項目は理由と対策を記録)
- `v0.1.0-beta.1` のタグを打ち、GitHub Releases に公開する

> [!NOTE]
> 2026-12-23、M6 の非 ADB 範囲（悪意あるプラグインスイート完結、STRIDE 脅威モデルと依存関係/Lint スキャン、常駐モード F-24、`contract.yml`/`e2e.yml`/`release.yml`、ユーザー／プラグイン開発者ドキュメント、互換性表更新）は [docs/verification/m6.md](verification/m6.md) に記録。24 時間ソークテスト、Battery Historian 計測、および `v0.1.0-beta.1` タグ打刻・公開は [docs/verification/deferred.md](verification/deferred.md) の `D-M6-*` として保留し、完了扱いにはしない（`cargo-audit` 未導入のため `cargo deny check advisories` で代替）。

---

## 9. 非機能要件

| ID | 要件 |
|---|---|
| N-01 | 性能: §1.3。ポリシー判定は 1 ms 以下、カタログ生成は 50 ms 以下 |
| N-02 | バッテリー: オンデマンドモードでは、待機中にネットワーク接続を一切持たない |
| N-03 | プライバシー: リレーは本文を保存せず、ログにも出さない。端末の監査ログは引数を既定で保存しない |
| N-04 | セキュリティ: 拒否優先、最小権限、能力の二重検査、署名必須(開発者モードでのみ未署名を許可) |
| N-05 | 可用性: 端末がオフラインのときは、15 秒以内に分かりやすいエラーを返す |
| N-06 | 互換性: MCP 2025-06-18 / 2025-11-25、Android 10〜最新 |
| N-07 | 国際化: 日本語と英語(`strings.xml`)。ツールのエラー文は英語を基本にし、AI 側で翻訳させる |
| N-08 | 観測性: すべての要求に `request_id` を付け、クライアント → リレー → 端末 → プラグインまで追跡できる |

---

## 10. リスク一覧

| リスク | 影響 | 確率 | 対策 |
|---|---|---|---|
| Wasmtime が Android で不安定、または APK が大きくなりすぎる | 高 | 中 | S1 で早めに検証。Pulley に切り替え。それでも駄目なら wasmi(component model なし)と独自 ABI の案に戻る |
| FCM ウェイクの遅延が大きい、または高優先度が格下げされる | 高 | 中 | S2 で実測。実行中通知で、ユーザーに見える処理にする。常駐モードを用意する |
| ChatGPT のカスタム MCP の条件変更 | 中 | 高 | Claude などを主な検証先にする。互換性の表を定期的に更新する |
| Play ポリシーで拒否される | 中 | 中 | GitHub 配布を基本にし、Play 版は Pulley と `specialUse` の申告で別途検討 |
| プロンプトインジェクションによる持ち出し | 高 | 中 | プロファイルの分離、書き込みは `ask`、監査、ユーザーへの説明 |
| リレーの侵害 | 高 | 低 | 端末署名グラント、本文を保存しない、セルフホスト |
| 1 人開発で範囲が膨らむ | 中 | 高 | MVP の非目的を守る。マイルストーンの受け入れ条件で区切る |
| MCP 仕様の変更 | 中 | 中 | `yadori-mcp` とリレーのセッション層にバージョン交渉を閉じ込める |

---

## 11. MVP 後のロードマップ(概要)

| フェーズ | 内容 |
|---|---|
| P2 | F-31 端末能力(カレンダー・位置情報・ファイル)、F-36 `host-auth`、F-33 resources / prompts |
| P3 | F-30 レジストリとアプリ内ストア、F-32 JS/Python SDK、プラグインの自動更新 |
| P4 | F-35 PC ホストへのフェイルオーバー、F-34 UnifiedPush / F-Droid、F-37 外部 MCP プロキシ |
| P5 | F-38 iOS 移植版（[ADR-0012](adr/0012-ios-port.md)、`ios/`）、Play 配布 |

---

## 付録 A: エラーコード

`isError` の結果では `structuredContent.error.code` に、JSON-RPC エラーでは `data.code` に入れる。

| code | 意味 |
|---|---|
| `device_offline` | Wake したが端末が応答しなかった |
| `policy_denied` | ポリシーで拒否された |
| `approval_timeout` | `ask` に時間内の応答がなかった |
| `approval_rejected` | ユーザーが拒否した |
| `grant_invalid` | グラントが無効、期限切れ、または失効済み |
| `plugin_disabled` | プラグインが無効 |
| `plugin_not_configured` | 必須の設定または秘密情報がない |
| `timeout` | プラグインの CPU 時間または実行時間の上限を超えた |
| `memory_limit` | メモリ上限を超えた |
| `output_too_large` | 出力の上限を超えた |
| `egress_denied` | 許可されていないネットワーク先 |
| `busy` | 同時実行の上限 |
| `rate_limited` | レート制限 |
| `internal` | その他 |

## 付録 B: ADR の候補(M0 で作成)

- ADR-0001 WASM Component Model と Wasmtime の採用 (D3)
- ADR-0002 FCM ウェイクとオンデマンド接続 (D1)
- ADR-0003 リレーが MCP セッション層を持つ (D2)
- ADR-0004 端末署名グラント (D4)
- ADR-0005 Rust 側で SQLite を一元管理 (D6)
- ADR-0006 S1〜S3 の結果による FGS の種類・Wake のタイムアウト・既定の実行モード
