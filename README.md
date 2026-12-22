# Yadori(仮称)

> スマートフォンを、自分専用の拡張可能な AI バックエンド(リモート MCP サーバー)にする。

Android にアプリを 1 つ入れるだけで、ChatGPT や Claude などの AI から HTTPS + OAuth で接続できる、自分専用の MCP 環境が手に入る。機能は WASM プラグインで追加でき、プラグインごと・ツールごと・接続ごとに権限を制御できる。認証情報とデータは端末から出さない。

**状態: M0 基盤と技術検証を実施中**。名称は仮。

## ドキュメント

| 文書 | 内容 |
|---|---|
| [docs/00-concept-review.md](docs/00-concept-review.md) | 構想のレビュー、修正点、決定事項 |
| [docs/01-implementation-plan.md](docs/01-implementation-plan.md) | 実装計画書(機能、アーキテクチャ、技術スタック、詳細設計、マイルストーン) |
| [docs/02-testing-and-debugging.md](docs/02-testing-and-debugging.md) | テストとデバッグの計画、症状別の手順 |
| [docs/03-git-workflow.md](docs/03-git-workflow.md) | ブランチ運用、コミット規約、Definition of Done |
| [docs/adr/](docs/adr/) | 設計判断の記録 |

## 構成(予定)

```
AI クライアント ─HTTPS/MCP/OAuth─ Relay (Cloudflare Workers + DO) ─WebSocket (端末から発信)─ Android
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

## M0 の動作確認

`mise install` で Rust、Node、Java を用意する。作業ディレクトリはリポジトリのルートとする。

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace
cargo install cargo-deny --locked
cargo deny check
cargo build --locked --release --target wasm32-wasip2 -p hello
(cd relay && npm ci && npm run typecheck && npm test)
```

Android は SDK のルートを `ANDROID_HOME` に設定し、Command-line Tools の `sdkmanager` を PATH に追加する。

```bash
sdkmanager 'platforms;android-37.0' 'build-tools;37.0.0' 'ndk;30.0.16248370'
cargo install cargo-ndk --version 4.1.2 --locked
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/30.0.16248370"
./scripts/build-android-libs.sh --debug
(cd android && ./gradlew assembleDebug lint testGithubDebugUnitTest testPlayDebugUnitTest :core-bridge:testDebugUnitTest)
./scripts/check-debug-apks.sh
```

Rust 側を変更したら Gradle の前にライブラリ生成を再実行する。起動時に Kotlin から UniFFI の初期化が通ると「Yadori · UniFFI OK」と表示する。リレーは未定義の経路に 404 を返す段階で、MCP 接続とプラグイン実行は未実装。
