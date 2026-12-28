# Yadori

> スマートフォンを、自分専用の拡張可能な AI バックエンド（リモート MCP サーバー）にする。

[![Latest Release](https://img.shields.io/github/v/release/kurosiko/yadori?include_prereleases&label=release)](https://github.com/kurosiko/yadori/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Android-10%2B%20(API%2029%2B)-3DDC84.svg)](#クイックスタートandroid)

Android スマートフォンにアプリを 1 つ入れるだけで、ChatGPT や Claude などの AI クライアントから HTTPS + OAuth 2.1 で接続できる、自分専用の MCP（Model Context Protocol）環境が手に入ります。機能は署名付き WASM プラグイン（`.yadori`）で追加でき、プラグインごと・ツールごと・接続ごとに細かく権限を制御できます。認証情報とデータは端末の外に出しません。

> [!NOTE]
> **現在の公開状態**: 署名済みベータ版（`v0.1.0-beta.2`）を [GitHub Releases](https://github.com/kurosiko/yadori/releases) で公開中です（`arm64-v8a` APK + `yadori-ffi-symbols.tar.gz` + `SHA256SUMS.txt`）。既定の本番リレーは `https://yadori.kurosiko.com` で稼働しており、セルフホストにも対応しています。v1.0 に向けた長期計測や一部外部クライアント実画面の未確認項目は [docs/verification/deferred.md](docs/verification/deferred.md) で管理しています。

## 主な特徴

- **端末完結のプライバシー設計**: プラグインの認証情報・秘密鍵は Android Keystore（AES-256-GCM / StrongBox・TEE）で封印し、リレーは要求・応答の本文を保存もログ出力もしません。
- **サンドボックス化された WASM プラグイン**: `wasm32-wasip2` の WASM Component を Wasmtime で実行します。`.yadori` パッケージは Ed25519 署名と TOFU（Trust On First Use）で検証し、同一発行者からの更新では設定・秘密情報・プロファイル割り当てを保持します。
- **きめ細かい権限とポリシー制御**: すべてのスコープで拒否（`deny`）が最優先され、書き込み系ツールは既定で `ask`（通知アクション承認 / `allow-until` / 利用者の明示操作によるツール別・一括・クライアント単位の許可に対応）です。能力は「マニフェスト宣言・ユーザー承認・Linker 登録」の 3 層が揃ったもののみ付与し、外部通信は `Egress Guard` で `https`・許可ホスト・パブリック IP のみに制限します。
- **OAuth 2.1 + 2 桁照合コード**: プロファイル単位の MCP エンドポイントを発行し、端末の同意画面（ロック画面上には非表示）で 2 桁の照合コードを確認してから認可します。接続の失効は端末側で即時反映されます。
- **オンデマンド起床と任意の常駐モード**: 既定では待機中の通信ゼロ（FCM 高優先度 Push で起床し、120 秒アイドルで自動停止）です。必要に応じてホーム画面から常駐モード（GitHub 版は `specialUse`、充電中のみオプションあり）へ切り替えられます。Android の端末再起動時の自動接続（既定 ON・設定で切替可）にも対応しています。

## クイックスタート（Android）

### 動作要件

- Android 10（API 29）以上
- `arm64-v8a` 端末

### セットアップ手順

1. **APK をダウンロードしてインストール**
   - [GitHub Releases](https://github.com/kurosiko/yadori/releases) から署名済み APK を取得します。
     - `app-github-release.apk`（推奨）: 常駐モードで `specialUse` フォアグラウンドサービスを利用できる通常版
     - `app-play-release.apk`: Google Play 配布制約に合わせた版（常駐モードは `dataSync`＋日次フォールバック）
   - 必要に応じて同梱の `SHA256SUMS.txt` でハッシュを検証してください。
2. **起動してリレーへ接続**
   - アプリを開くと動作確認用の `hello` プラグインが自動で登録されます。
   - 既定リレーは `https://yadori.kurosiko.com` です。セルフホストする場合は **Home → リレー設定** から任意の `https://` URL へ変更できます。
   - **Connect** をタップして端末登録と WebSocket 接続を確認します。
3. **プラグインを導入（`.yadori`）**
   - 配布元または手元でビルド・署名した `.yadori` を端末に配置し、**Plugins** タブの **Install / Update (.yadori)** から選択します。
   - 権限確認ダイアログで **発行者鍵の指紋・TOFU 状態・要求ネットワークホスト・ツール一覧** を確認して承認します。
4. **AI クライアントから接続**
   - **Connections** タブでプロファイルの MCP URL（`https://<relay>/d/<device>/p/<profile>/mcp`）をコピーし、ChatGPT 開発者モードや Claude Code、MCP Inspector などへ OAuth 登録します。
   - 認可時にブラウザーへ表示される **2 桁の番号** と端末の同意画面（通知または **Connections** タブ）の番号が一致することを確認し、**Approve** をタップします。

> [!IMPORTANT]
> Android のアプリ設定で Yadori を**強制停止**すると、次にアプリを手動で開くまで FCM の起床メッセージを受信できません。詳しい操作手順やトラブルシューティングは [docs/user-guide.md](docs/user-guide.md) を参照してください。

## プラグイン

本体リポジトリには最小サンプルとセキュリティ検証用フィクスチャを収め、サービス別プラグインは別リポジトリで管理する方針です（[ADR-0010](docs/adr/0010-external-plugin-repositories.md)）。

| プラグイン | 場所 | 説明 |
|---|---|---|
| `hello` | [plugins/hello](plugins/hello) | 初回起動時に自動導入される最小サンプル（動作確認用） |
| `echo-http` | [plugins/echo-http](plugins/echo-http) | Egress Guard・外部 HTTPS 通信のリファレンス実装 |
| `yadori-plugin-modile` | [kurosiko/yadori-plugin-modile](https://github.com/kurosiko/yadori-plugin-modile) | 複数サイト対応 Moodle プラグイン（公式・別リポジトリ、Apache-2.0） |

独自プラグインの作成・署名・配布手順は [docs/plugin-dev-guide.md](docs/plugin-dev-guide.md) を参照してください。

## アーキテクチャとセキュリティ設計

```text
AI クライアント ──HTTPS / MCP / OAuth 2.1──▶ Relay (Cloudflare Workers + Durable Objects)
                                                  │
                                 WebSocket (端末から発信) / Push Wake (FCM / APNs)
                                                  ▼
                                  Android / yadori-hostd / iOS (preview)
                                  └ Rust コア + Wasmtime + 署名済み WASM プラグイン
```

主なセキュリティ不変条件:

- **拒否優先・書き込み既定 `ask`**: ポリシーは `deny` が常に優先され、書き込み系ツールの既定は `ask` 以上です。
- **3 層能力チェック**: マニフェスト宣言・ユーザー承認・Linker 登録の 3 つが揃った能力のみプラグインへ渡します。
- **本文非保持リレー**: リレーは要求・応答の本文を保存せず、ログにも出しません。
- **端末側のグラント検証**: 転送されたすべての要求で、端末が ES256 署名・有効期限・失効状態を検証します。
- **秘密情報の封印**: 認証情報・秘密鍵を平文で保存せず、ログにも出力しません。

脅威モデルと自己レビューの詳細は [docs/security/threat-model.md](docs/security/threat-model.md) を参照してください。

## 対応プラットフォーム・互換性

| プラットフォーム | 状態 | 概要 |
|---|---|---|
| Android | ベータ公開中（`v0.1.0-beta.2`） | GitHub 版・Play 版の署名済み `arm64-v8a` APK を公開中 |
| Desktop / CLI | 利用可能 | `yadori-hostd`（ローカル / リレー接続）および `yadori` CLI（プラグイン作成・署名・検査） |
| iOS（iPhone） | 開発中プレビュー | SwiftUI ホスト＋Pulley（非 JIT）＋APNs Wake（macOS / Xcode での Simulator ビルド・XCTest を確認済み、実機・APNs 検証は保留。[ios/README.md](ios/README.md) / [ADR-0012](docs/adr/0012-ios-port.md)） |

ChatGPT 開発者モード、Claude Code、MCP Inspector、TypeScript SDK などの検証結果は [docs/compat-matrix.md](docs/compat-matrix.md) を参照してください。

## セルフホスト・開発者向けビルド

リレーを自前の Cloudflare アカウントで運用する手順（環境変数、シークレット、Workers Git Integration による自動デプロイ）は [relay/README.md](relay/README.md) を参照してください。

### リポジトリ構成

| ディレクトリ | 内容 |
|---|---|
| `crates/` | Rust コア、Wasmtime ランタイム、リレープロトコル、MCP、ポリシー、SQLite ストア、FFI、CLI、`hostd` |
| `plugins/` | サンプルプラグイン（`hello`, `echo-http`）とセキュリティ検証用フィクスチャ（`testing/`） |
| `sdk/` | Rust 向けプラグイン SDK（`yadori-plugin-sdk`） |
| `wit/` | プラグイン境界の WIT 定義 |
| `relay/` | Cloudflare Workers + Durable Objects リレー |
| `android/` | Android アプリ（Kotlin / Jetpack Compose / UniFFI） |
| `ios/` | iOS アプリ（SwiftUI / XcodeGen、開発中プレビュー） |
| `scripts/` | Android / iOS ネイティブビルド・E2E・ソーク/バッテリー計測スクリプト |
| `docs/` | ユーザーガイド、開発ガイド、設計文書、ADR、検証記録 |

### ローカル検証・ビルド

`mise install` で Rust・Node・Java を用意し、リポジトリルートで実行します。

```bash
cargo fmt --all --check
cargo deny check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo build --locked --release --target wasm32-wasip2 -p hello -p echo-http
cargo test --locked --workspace
(cd relay && npm ci && npm run typecheck && npm test && npm audit --audit-level=high)
./scripts/e2e.sh
```

Android ビルド・検査（SDK ルートを `ANDROID_HOME`、NDK を `ANDROID_NDK_HOME` に設定）:

```bash
./scripts/build-android-libs.sh --debug
(cd android && ./gradlew assembleDebug lint testGithubDebugUnitTest testPlayDebugUnitTest :core-bridge:testDebugUnitTest compileGithubDebugAndroidTestKotlin)
./scripts/check-debug-apks.sh
```

iOS（macOS / Xcode 16+）のビルド手順は [ios/README.md](ios/README.md) を参照してください。

コントリビューションの手順・規約は [CONTRIBUTING.md](CONTRIBUTING.md) を参照してください。

## ドキュメント

### ユーザー・運用向け

| 文書 | 内容 |
|---|---|
| [docs/user-guide.md](docs/user-guide.md) | セットアップ、プラグイン導入、OAuth 同意、権限・一括許可、常駐モード |
| [relay/README.md](relay/README.md) | セルフホストリレーの構築・デプロイ・環境変数 |
| [docs/compat-matrix.md](docs/compat-matrix.md) | MCP クライアント互換性表 |
| [docs/security/threat-model.md](docs/security/threat-model.md) | STRIDE 脅威モデルとセキュリティ自己レビュー |
| [ios/README.md](ios/README.md) | iPhone（iOS）プレビュー版のビルド・署名・APNs 設定 |

### 開発者・設計資料

| 文書 | 内容 |
|---|---|
| [docs/plugin-dev-guide.md](docs/plugin-dev-guide.md) | プラグイン開発ガイド（別リポジトリ構成、CLI、`manifest.json`、WIT、Egress Guard） |
| [docs/00-concept-review.md](docs/00-concept-review.md) | 構想のレビューと決定事項 |
| [docs/01-implementation-plan.md](docs/01-implementation-plan.md) | 実装計画書（機能、アーキテクチャ、詳細設計） |
| [docs/02-testing-and-debugging.md](docs/02-testing-and-debugging.md) | テストとデバッグ手順 |
| [docs/03-git-workflow.md](docs/03-git-workflow.md) | ブランチ運用、コミット規約、Definition of Done |
| [CONTRIBUTING.md](CONTRIBUTING.md) | コントリビューションガイド |
| [docs/adr/](docs/adr/) | 設計判断の記録（ADR-0001〜0012） |
| [docs/verification/](docs/verification/) | 検証記録および保留項目一覧 |

## ライセンス

[Apache License 2.0](LICENSE)
