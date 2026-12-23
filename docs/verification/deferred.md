# 保留・スキップした検証項目

ADB 実機・手動操作・外部クライアントなど、現時点で未実行または中断のためスキップした検証項目を一元管理する。項目を完了したら状態と確認日を更新し、根拠の検証記録へリンクする。

> [!NOTE]
> 2026-12-23、所有者の指示により「ADB が必要なテストは一旦スキップして明記し、他の部分の実装を続ける」方針とした。以下の項目は M1 以降の実装と並行して保留し、**完了扱いにしない**。

## 一覧

| ID | 対象 | 内容 | 状態 | 理由・前提 |
|---|---|---|---|---|
| `D-M0-S2-1` | M0 S2 | Pixel 6 Pro 実機（強制 Doze）での高優先度 FCM Wake 50 回計測 | 未完了（11/50 中断） | 前回実行が利用上限で 11 回目までで中断。再開時に Pixel 6 Pro が USB/ADB 未接続のためスキップ |
| `D-M0-S2-2` | M0 S2 | 実機で `dataSync` 上限到達（`onTimeout`）後に高優先度 FCM で復帰できるかの確認 | スキップ | ADB 実機が必要。エミュレーターでの上限到達・昇格拒否・画面再表示復帰、および Pixel 6 Pro での非 FCM 上限到達・昇格拒否は確認済み |
| `D-M0-S2-CLEANUP` | M0 S2 | S2 検証で作成した端末側・GCP/Firebase 側の残存リソースの片付け | 一部完了（端末側完了） | Cloudflare Worker `yadori-s2`（と Secrets）および Pixel 6 Pro 端末側（`deviceidle unforce`・`battery reset`・`io.github.kurosiko.yadori.s2` 削除）は完了済み（2026-12-23 確認）。GCP/Firebase 側の片付けのみ未完了 |
| `D-M0-S3-1` | M0 S3 | ChatGPT 開発者モードおよび Claude Web / Desktop の実画面接続検証 | 保留 | 公開クライアント情報による認可応答 8 件、Claude Code、Inspector、TS SDK は確認済み。ChatGPT 実画面は所有者の手動操作待ち、Claude Web / Desktop は環境上未利用 |
| `D-M0-ADR6` | M0 ADR-0006 | FGS 種別（`dataSync`）および Wake 期限（15 秒）の正式確定 | 暫定運用 | Cranelift 既定（S1 Pixel 9 実測済み）は確定。FGS 種別・Wake 期限は `D-M0-S2-1` / `D-M0-S2-2` / `D-M0-S3-1` の完了後に確定する |
| `D-M2-STAGING-1` | M2 staging | staging (`workers.dev`) へ本リレーをデプロイし、ChatGPT / Claude Web / Desktop から `yadori-hostd --relay` 経由でツールを呼び出す実接続確認 | 一部完了（staging デプロイ＋hostd・Pixel 6 Pro 実 HTTPS/WSS 接続確認済み、外部 AI 実画面のみ保留） | 2026-12-23、`yadori-relay-staging`（`https://yadori-relay-staging.kurosiko.workers.dev`、`yadori-s3-1911c7b8` 非変更確認済み）をデプロイし、desktop `yadori-hostd` E2E（接続 `794 ms`、`tools/call` n=5 `p50=182 ms` / 最大 `206 ms`、リフレッシュローテーション・失効 `401`）および Pixel 6 Pro 実機 `AndroidRelayE2eTest`（`adb reverse` なしの公開 HTTPS/WSS、16.36 秒、`tools/call` n=10 `p50=288 ms` / `p95=367 ms`、監査 14 件、センチネル漏洩 0 件）に合格（[m2.md](m2.md)）。外部 AI クライアント実画面接続のみ保留 |
| `D-M3-DEVICE-1` | M3 実機 | Android 14/15/16 実機 2 台以上で画面オフ 30 分後に Claude から `hello__greet` を呼び、初回応答時間（§1.3）を計測 | スキップ | ADB 実機・FCM 設定・外部クライアントが必要。APK ビルド・lint・JVM テストは [m3.md](m3.md) で合格済み |
| `D-M3-FORCESTOP-1` | M3 実機 | アプリ強制停止中に FCM が届かないこと、および手動起動後の復帰を確認 | スキップ | ADB 実機・FCM 設定が必要（UI の注意書きカードは実装済み） |
| `D-M3-CONSENT-1` | M3 実機 | 端末の `ConsentActivity` で拒否したとき、実クライアント側で認可エラーになること・ロック画面上に表示されないことの確認 | 完了（ローカルリレー・Pixel 6 Pro） | 2026-12-23、Pixel 6 Pro（Android 17）× ローカル `wrangler dev` の `AndroidRelayE2eTest` で拒否時 `error=access_denied`・承認時 StrongBox 署名グラント JWS 発行・`exported=false` を確認（外部 AI クライアント実画面は `D-M0-S3-1` / `D-M2-STAGING-1` で継続） |
| `D-M3-ONTIMEOUT-1` | M3 実機 | Android 15+ で 6 時間 `dataSync` 上限を短縮した状態で `TunnelService` がクラッシュせず停止し累計時間が記録されることの確認 | 完了（Pixel 6 Pro） | 2026-12-23、Pixel 6 Pro（Android 17）で `device_config` `data_sync_fgs_timeout_duration=12000` の `AndroidTunnelTimeoutAndNotificationTest` を両フレーバー実行し合格：`github` オンデマンド `elapsed_ms=12004`（残存サービス 0・クラッシュ 0・`FgsQuotaTracker` 記録）、`play` 常駐モード `elapsed_ms=12007`（`permanentTimedOutDayEpoch` 当日 UTC 日次フォールバック記録）。終了後に `data_sync_fgs_timeout_duration=null` 復元を確認済み（[m3.md](m3.md)） |
| `D-M3-KEYSTORE-1` | M3 計測 | Gradle Managed Devices / 実機で `AndroidKeystoreManager`（StrongBox / TEE）、`.so` コア起動の計測テスト | 完了（Pixel 6 Pro） | 2026-12-23、`AndroidCoreAndKeystoreTest` 3/3 合格（EC・AES 鍵とも **StrongBox** 確認、実 `arm64-v8a` `.so` での Cranelift / Pulley 起動＋同梱 `hello.yadori` インストール確認）。複数 API の Managed Devices マトリクスは任意継続 |
| `D-M4-ECHO-CLAUDE-1` | M4 実機 | `echo-http` を実機のファイル選択（SAF）からインストールし、権限確認・設定後に Claude から呼び出す確認 | スキップ | 外部クライアント（Claude）接続が必要 |
| `D-M4-ASK-LIVE-1` | M4 実機 | 書き込み系ツールの実行時に承認通知が表示され、許可・拒否・タイムアウトが AI 側へ正しく伝わる実機確認 | 一部完了（ローカル・staging リレー・Pixel 6 Pro 通知アクション確認済み） | 2026-12-23、`AndroidRelayE2eTest`（ローカル・staging 公開 HTTPS/WSS）で実機 `ask` の許可（`ALLOW_ONCE`）・拒否（`approval_rejected`）・タイムアウト（`approval_timeout`＋`PlatformBridge` 自動取消）を確認。さらに `AndroidTunnelTimeoutAndNotificationTest` で実機 `NotificationManager` の 3 アクション表示・取消・`PendingIntent` → `ApprovalReceiver` 解決を確認（[m4.md](m4.md)）。外部 AI クライアント実画面のみ未確認 |
| `D-M4-COMPOSE-INSTR-1` | M4 計測 | `M4ComposeUiTest`（インストール確認・ポリシー変更・グラント失効）のエミュレーター / 実機実行 | 完了（Pixel 6 Pro） | 2026-12-23、`espresso-core` を `3.7.0` に更新後に実機 Pixel 6 Pro（Android 17）で 3/3 合格（[m4.md](m4.md)） |
| `D-M4-A11Y-1` | M4 実機 | TalkBack 操作性およびフォントサイズ 200% 表示でのレイアウト崩れ確認 | 一部完了（200% 表示確認） | 2026-12-23、Pixel 6 Pro で `font_scale=2.0` 時に全 5 タブ（Home / Plugins / Connections / Security / Logs）がクラッシュ 0 件・ボタン折り返しで操作可能であることを `uiautomator` 確認（設定は `1.0` に復元済み）。キーガード解除後の全 5 タブ意味ツリー検査（前回実行時は `showing=true` のためスキップ）および TalkBack 音声・ジェスチャー手動確認は未実施 |
| `D-M5-LIVE-1` | M5 実サイト / 実機 | 実 Moodle サイト（`~/git/modile/docs/live-verification.md` 準拠）および Android 実機の Yadori 経由で ChatGPT / Claude から読み取り 15 ツール・提出系 `ask` / `allow-until` を検証 | スキップ | 実機・実 Moodle 資格情報・外部クライアントが必要（fixture 統合テスト `crates/yadori-core/tests/modile_plugin.rs` は [m5.md](m5.md) で合格済み） |
| `D-M6-SOAK-1` | M6 ソーク | 24 時間ソークテスト（15 分ごと 96〜100 回 Wake、成功率 99% 以上、p50 4 秒以下 / p95 8 秒以下） | スキップ | ADB 実機・FCM 設定・24 時間放置環境が必要 |
| `D-M6-BATTERY-1` | M6 計測 | Battery Historian による 24 時間バッテリー消費計測（オンデマンド待機中の消費 +1% 以内、Pixel＋省電力強化端末） | スキップ | ADB 実機 2 台以上・24 時間計測環境が必要 |
| `D-M6-APK-SIZE-1` | M6 最適化 | リリース APK の `arm64-v8a` ABI split および R8（`isMinifyEnabled` / `isShrinkResources` + JNA/UniFFI keep ルール）有効化で §1.3 の 40 MB 以下を達成・実機起動確認 | 完了（Pixel 6 Pro） | 2026-12-23、R8 + `arm64-v8a` 限定で `github` `25,824,444` バイト（24.6 MiB）・`play` `25,824,252` バイト（24.6 MiB）を達成し、Pixel 6 Pro 実機コールド起動（620 ms・JNA/R8 エラー 0・`hello` 自動インストール）を確認（[m6.md](m6.md)） |
| `D-M6-RELEASE-1` | M6 リリース | `v0.1.0-beta.1` タグ打刻、署名済み APK の GitHub Releases 公開、production リレーのデプロイ | 保留 | 上記の保留実機・実クライアント検証およびリリース署名鍵設定の完了後に実施する（`release.yml` ワークフロー自体は整備済み） |

## 各項目の詳細

### `D-M0-S2-1`: S2 実配信 50 回計測（Pixel 6 Pro・強制 Doze）

- 前回セッションで 11 回目まで成功した参考値を [S2 検証記録](../spikes/S2.md#実配信の中断記録参考値未完了) に記録した（`connected_ms` 569〜914 ms / 中央値 799 ms、`first_response_ms` 646〜989 ms / 中央値 867 ms、欠落 0）。
- **50 回完了の合格結果ではない**。再開時は Pixel 6 Pro を USB 接続し、強制 Doze・バッテリー設定を先に解除したうえで、`spike/relay-wake-latency`（`970b38b`）の手順で 50 回を新規に計測する。
- 併せて `connected_ms`・`first_response_ms` の p50 / p95 / タイムアウト件数、優先度降格や FGS 昇格拒否の有無、DO 休止の実測可否を記録する。

### `D-M0-S2-2`: 実機での `dataSync` 上限到達後の FCM 復帰確認

- Android 15・16 エミュレーターでの `onTimeout` 後の昇格拒否と画面再表示復帰、および Android 17（Pixel 6 Pro）での非 FCM 昇格拒否は [S2 検証記録](../spikes/S2.md) で確認済み。
- 実機で高優先度 FCM を受信した際の `onTimeout` 後の挙動は未確認。

### `D-M0-S2-CLEANUP`: S2 一時リソースの残存分

- **完了済み**: Cloudflare Worker `yadori-s2` およびその Secrets は削除済み（`wrangler deployments list` で `code: 10007` を確認）。一時的なローカル設定（`.dev/wake/android/app/google-services.json` シンボリックリンク、`.dev/wake/relay/s2.toml`、`.dev/wake/android/app/build`）も削除済み。Pixel 6 Pro 端末側も 2026-12-23 に `deviceidle unforce`・`battery reset`・`io.github.kurosiko.yadori.s2` アンインストールを実行し、`deep=ACTIVE`・`AC powered: true`・パッケージ不在を確認済み。
- **未完了（GCP / Firebase 側）**: 一時的な `gocryptfs` セッションが閉じて `.dev/cloud/private` が未マウントのため、`gcloud` の認証情報にアクセスできず削除スクリプト（`.dev/cloud/cleanup`）を実行できなかった。対象は Spark プロジェクト `yadori-m0-932d3a1b`（**課金無効のまま**）の以下リソース:
  - IAM バインディング（`yadori-s2@yadori-m0-932d3a1b.iam.gserviceaccount.com` へのカスタムロール付与、`roles/iam.serviceAccountTokenCreator` 付与）
  - サービスアカウント `yadori-s2@yadori-m0-932d3a1b.iam.gserviceaccount.com`
  - カスタムロール `yadoriS2Sender`
  - Firebase Android アプリ登録 `io.github.kurosiko.yadori.s2`
  - 再認証後に `.dev/cloud/cleanup` を実行するか、GCP / Firebase コンソールから手動削除する。

### `D-M0-S3-1`: ChatGPT 開発者モード / Claude Web / Desktop の実接続確認

- S3 の公開検証用 Worker（`https://yadori-s3-1911c7b8.kurosiko.workers.dev`）は維持中（2026-12-23 に HTTP 200 を確認）。
- 所有者の手動確認先:
  - `Yadori A`: `https://yadori-s3-1911c7b8.kurosiko.workers.dev/d/a/p/demo/mcp`
  - `Yadori B`: `https://yadori-s3-1911c7b8.kurosiko.workers.dev/d/b/p/demo/mcp`
- `hello__greet`（`delay=0, fail=false` / `fail=true` / `delay=30, 60, 90`）の呼び分け・エラー表示・遅延耐性を確認し、[互換性表](../compat-matrix.md) と [S3 検証記録](../spikes/S3.md) に追記する。確認完了後に Worker `yadori-s3-1911c7b8` と KV を削除する。
- Claude Web / Desktop は現在利用可能な環境がないため未確認のまま保持する。

### `D-M0-ADR6`: ADR-0006 の正式確定

- M1 / M2 の実装では [ADR-0006](../adr/0006-runtime-wake.md) の暫定値（Cranelift 既定・Pulley 切替可能、オンデマンド FGS は `dataSync`、Wake 期限は 15 秒）を使用する。
- 上記 `D-M0-S2-1`・`D-M0-S2-2`・`D-M0-S3-1` の実測結果が揃った時点で正式確定または修正する。

### `D-M2-STAGING-1`: M2 staging での実外部クライアント接続確認

- M2 のローカル結合テスト（`./scripts/e2e.sh`）およびリレー単体テスト（Vitest 6 ファイル / 21 テスト、`FCM_ACCESS_TOKEN` 対応テストを含む）は [M2 検証記録](m2.md) のとおり完了。
- 2026-12-23、別 Worker `yadori-relay-staging`（`https://yadori-relay-staging.kurosiko.workers.dev`）へデプロイし（M0 検証用 `yadori-s3-1911c7b8` は非変更・HTTP 200 維持）、desktop `yadori-hostd` E2E（接続 `794 ms`、`tools/call` n=5 `p50=182 ms` / 最大 `206 ms`、リフレッシュローテーション・失効 `401`）と Pixel 6 Pro 実機 `AndroidRelayE2eTest`（`adb reverse` なしの公開 HTTPS/WSS、`16.36 秒`、`tools/call` n=10 `p50=288 ms` / `p95=367 ms`、監査 14 件、センチネル漏洩 0 件）に合格。
- ChatGPT / Claude Web / Desktop 実画面から `yadori-hostd --relay` 経由で `hello__greet` 等を呼ぶ確認のみ引き続き保留する。

### `D-M3-*`: M3 Android 実機 / 計測検証のスキップ

- 非 ADB 範囲（UniFFI 公開 API、Android アプリ実装、同梱 `hello.yadori`、JVM 単体テスト、lint、両フレーバー APK 検査）は [M3 検証記録](m3.md) で完了。
- 2026-12-23、Pixel 6 Pro（Android 17）で `D-M3-KEYSTORE-1`（StrongBox 鍵＋実 `arm64-v8a` `.so` Cranelift / Pulley 起動）、`D-M3-CONSENT-1`（ローカル・staging リレー経由の同意拒否/承認＋`exported=false`）、および `D-M3-ONTIMEOUT-1`（`github` オンデマンド `elapsed_ms=12004`、`play` 常駐モード `elapsed_ms=12007`・当日 UTC 日次フォールバック）を確認済み。`D-M3-DEVICE-1`・`D-M3-FORCESTOP-1` は引き続き未実施。

### `D-M4-*`: M4 権限 UI / 実機 / アクセシビリティ検証のスキップ

- 非 ADB 範囲（SAF `.yadori` 取り込み、権限確認ダイアログ、Plugins / Security / Logs 画面、動的 `config_schema` フォーム、マスク付き秘密情報入力、プロファイル編集、デバッグログリングバッファ、JVM 単体テスト、lint）は [M4 検証記録](m4.md) で管理する。
- 2026-12-23、Pixel 6 Pro（Android 17）で `D-M4-COMPOSE-INSTR-1`（`M4ComposeUiTest` 3/3 合格）、`D-M4-ASK-LIVE-1` のローカル・staging 公開リレー経由確認（許可/拒否/タイムアウト自動取消）と実機 `NotificationManager` 3 アクション表示・取消・`PendingIntent` → `ApprovalReceiver` 解決、`D-M4-A11Y-1` のフォントサイズ 200% 全 5 タブ確認を実施済み。`D-M4-ECHO-CLAUDE-1`、キーガード解除後の全 5 タブ意味ツリー検査、TalkBack 手動確認、外部クライアント経由の `ask` 確認は引き続き未実施。

### `D-M5-LIVE-1`: M5 実 Moodle サイト / 実機 / 外部クライアント検証

- [ADR-0008](../adr/0008-modile-plugin-self-contained.md) により `plugins/modile` を自己完結型 WASM コンポーネント（23 ツール: 読み取り 15 + 変更・提出 8）として実装し、`crates/yadori-core/tests/modile_plugin.rs` で fixture ベースの全件検証を完了（[m5.md](m5.md)）。
- 実 Moodle サイトへの接続（`moodle.example.edu` 差し替え・実トークン設定・SSO 不要サイトでの確認）、および Android 実機と ChatGPT / Claude での動作・監査ログ確認は未実施のまま保留する。

### `D-M6-*`: M6 長期実機計測・正式ベータリリース公開の保留

- 非 ADB 範囲（悪意あるプラグインスイート完結、STRIDE 脅威モデルと監査スキャン、常駐モード F-24、CI/リリースワークフロー整備、ユーザー／プラグイン開発者ドキュメント、互換性表更新）は [M6 検証記録](m6.md) で管理する。
- `D-M6-SOAK-1`・`D-M6-BATTERY-1`・`D-M6-RELEASE-1` は実機・外部クライアント・署名鍵が揃い次第実施し、それまで `v0.1.0-beta.1` タグ打刻は行わない。
