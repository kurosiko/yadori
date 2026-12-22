# Yadori(仮称)

> スマートフォンを、自分専用の拡張可能な AI バックエンド(リモート MCP サーバー)にする。

Android にアプリを 1 つ入れるだけで、ChatGPT や Claude などの AI から HTTPS + OAuth で接続できる、自分専用の MCP 環境が手に入る。機能は WASM プラグインで追加でき、プラグインごと・ツールごと・接続ごとに権限を制御できる。認証情報とデータは端末から出さない。

**状態: 計画段階(M0 着手前)**。名称は仮。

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
