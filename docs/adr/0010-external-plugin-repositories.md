# ADR-0010: サービス別プラグインの外部リポジトリ分離

- 状態: 承認（2026-12-24）
- 日付: 2026-12-24
- 関連: [計画書](../01-implementation-plan.md) §7.1、§7.2、§7.13、[ADR-0008](0008-modile-plugin-self-contained.md)、[プラグイン開発ガイド](../plugin-dev-guide.md)

## 背景

[ADR-0008](0008-modile-plugin-self-contained.md) では、`cargo deny` およびオフライン/非特権 CI の制約を満たすため `plugins/modile` を `yadori` ワークスペース内に自己完結型プラグインとして配置した。

しかし実運用・複数 Moodle サイト対応・今後のプラグイン拡充を考えると、次の課題がある。

1. 特定サービス向けプラグイン（Moodle など）のリリースサイクル・Issue・複数サイト拡張は、Yadori 本体（Android / リレー / ランタイム）とは独立している。
2. 今後プラグインが増えるたびに本体ワークスペースと CI ビルド時間・保守負荷が膨らむ。
3. 本体リポジトリに残すべきなのは、同梱スモークテスト（`plugins/hello`）、HTTP リファレンス（`plugins/echo-http`）、およびセキュリティ CI フィクスチャ（`plugins/testing/*`）である。

## 決定

1. サービス別プラグインは**別リポジトリ**で管理し、`yadori-plugin-sdk` を git 依存として参照する。
   - 最初の外部化対象として `plugins/modile` および `crates/yadori-core/tests/modile_plugin.rs` を本体ワークスペースから分離し、`kurosiko/yadori-plugin-modile` へ移管する。
   - 本体の `plugins/hello`、`plugins/echo-http`、`plugins/testing/*` は引き続きワークスペースに維持し、CI（`m0-plugins` / `m0-rust` / `m6-e2e`）で検証する。
   - `yadori-runtime` のオフロード回帰テスト（`host_callbacks_and_egress_offload_off_wasm_fiber_stack`）における `config::get` 検証は、`plugins/echo-http` を使って本体内で完結させる。
2. 複数サイト対応は既存コントラクトの**非破壊範囲**（マニフェスト schema v1 の 1 段ネスト `config_schema`・スロット別 Write-only `secrets`・`list_sites` ツール・各ツールの任意 `site` 引数）でプラグイン側が実装する。
   - WIT (`wit/`)、リレープロトコル (`yadori-proto`)、マニフェストスキーマ、DB スキーマ、UniFFI 公開 API は変更しない。
3. プラグイン開発者向けの外部リポジトリ構成手順（`Cargo.toml` の git 依存、`.cargo/config.toml` の `git-fetch-with-cli = true`、署名・パック・導入手順）を [docs/plugin-dev-guide.md](../plugin-dev-guide.md) と [docs/user-guide.md](../user-guide.md) に整備する。

## 結果

- Yadori 本体はランタイム・プロトコル・リレー・Android アプリおよび最小リファレンスプラグインに集中できる。
- `kurosiko/yadori-plugin-modile` は複数 Moodle サイト（最大 4 サイト）対応の `v0.2.0` として独立にリリース・署名更新できる。
- 同じ署名鍵（`*.key`、git 管理外）で `.yadori` を再パッケージすることで、端末側は TOFU `SamePublisher` のまま設定・秘密情報を保持して安全に更新できる。
