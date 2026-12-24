# Yadori

> スマートフォンを、自分専用の拡張可能な AI バックエンド(リモート MCP サーバー)にする。

Android にアプリを 1 つ入れるだけで、ChatGPT や Claude などの AI から HTTPS + OAuth で接続できる、自分専用の MCP 環境が手に入る。機能は WASM プラグインで追加でき、プラグインごと・ツールごと・接続ごとに権限を制御できる。認証情報とデータは端末から出さない。

**状態: M0〜M6 の非 ADB 範囲を実装済み**。実機 / 長期計測 / 外部クライアント実画面の未実施項目は [docs/verification/deferred.md](docs/verification/deferred.md) に明記している。

## ドキュメント

| 文書 | 内容 |
|---|---|
| [docs/user-guide.md](docs/user-guide.md) | ユーザー向けガイド（セットアップ、OAuth 同意、権限、常駐モード、セルフホスト） |
| [docs/plugin-dev-guide.md](docs/plugin-dev-guide.md) | プラグイン開発ガイド（CLI、`manifest.json`、WIT、Egress Guard） |
| [docs/security/threat-model.md](docs/security/threat-model.md) | STRIDE 脅威モデルとセキュリティ自己レビュー |
| [docs/compat-matrix.md](docs/compat-matrix.md) | MCP クライアント互換性表 |
| [docs/verification/](docs/verification/) | マイルストーンごとの検証記録と保留項目 |
| [docs/00-concept-review.md](docs/00-concept-review.md) | 構想のレビュー、修正点、決定事項 |
| [docs/01-implementation-plan.md](docs/01-implementation-plan.md) | 実装計画書(機能、アーキテクチャ、技術スタック、詳細設計、マイルストーン) |
| [docs/02-testing-and-debugging.md](docs/02-testing-and-debugging.md) | テストとデバッグの計画、症状別の手順 |
| [docs/03-git-workflow.md](docs/03-git-workflow.md) | ブランチ運用、コミット規約、Definition of Done |
| [docs/adr/](docs/adr/) | 設計判断の記録 (ADR-0001〜0010) |

## 構成

```
AI クライアント ─HTTPS/MCP/OAuth─ Relay (Cloudflare Workers + DO) ─WebSocket (端末から発信)─ Android / hostd
                                        └─ FCM で端末を起こす ─┘        └ Rust コア + Wasmtime + プラグイン
```

## マイルストーン

| M | 内容 | ブランチ |
|---|---|---|
| M0 | 基盤と技術検証 | `feat/m0-foundation`、`spike/*` |
| M1 | コアとランタイム | `feat/m1-core-runtime` |
| M2 | リレーと OAuth | `feat/m2-relay` |
| M3 | Android 基盤 | `feat/m3-android-shell` |
| M4 | 権限 UI | `feat/m4-permissions-ui` |
| M5 | Modile 移植 | `feat/m5-modile-plugin` |
| M6 | 堅牢化とベータ | `feat/m6-hardening` |

## 動作確認

`mise install` で Rust、Node、Java を用意する。作業ディレクトリはリポジトリのルートとする。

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

セルフホストリレーの構築手順は [relay/README.md](relay/README.md)、プラグイン開発・別リポジトリ構成は [docs/plugin-dev-guide.md](docs/plugin-dev-guide.md)、複数サイト対応 Modile プラグインは別リポジトリ `kurosiko/yadori-plugin-modile`（[ADR-0010](docs/adr/0010-external-plugin-repositories.md)）を参照。

## ライセンス

[Apache License 2.0](LICENSE)
