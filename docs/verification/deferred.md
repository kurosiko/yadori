# 保留・スキップした検証項目

ADB 実機・手動操作・外部クライアントなど、現時点で未実行または中断のためスキップした検証項目を一元管理する。項目を完了したら状態と確認日を更新し、根拠の検証記録へリンクする。

> [!NOTE]
> 2026-12-23、所有者の指示により「ADB が必要なテストは一旦スキップして明記し、他の部分の実装を続ける」方針とした。以下の項目は M1 以降の実装と並行して保留し、**完了扱いにしない**。

## 一覧

| ID | 対象 | 内容 | 状態 | 理由・前提 |
|---|---|---|---|---|
| `D-M0-S2-1` | M0 S2 | Pixel 6 Pro 実機（強制 Doze）での高優先度 FCM Wake 50 回計測 | 完了（Pixel 6 Pro・50/50 合格） | 2026-12-23、50/50 成功（タイムアウト 0・降格 0）。`connected_ms`: min `497` / p50 `787` / p95 `1014` / max `1061 ms`、`first_response_ms`: min `588` / p50 `870` / p95 `1127` / max `1177 ms`（[S2.md](../spikes/S2.md)） |
| `D-M0-S2-2` | M0 S2 | 実機で `dataSync` 上限到達（`onTimeout`）後に高優先度 FCM で復帰できるかの確認 | 完了（Pixel 6 Pro・実 FCM 確認済み） | 2026-12-23、本番 `io.github.kurosiko.yadori` × `yadori-relay-staging`（実 FCM HTTP v1）で `onTimeout` 1.09 秒後の実 FCM 受信時に Android 17 が昇格拒否し、`TunnelService` がクラッシュせず安全停止（`device_offline` `16,088 ms`、PID 不変、`data_sync_fgs_timeout_duration=null` 復元済み、[S2.md](../spikes/S2.md)） |
| `D-M0-S2-CLEANUP` | M0 S2 | S2 検証で作成した端末側・GCP/Firebase 側の残存リソースの片付け | 完了（全削除確認済み） | 2026-12-23、`yadori-s2`（`code: 10007`）、staging 一時 Secrets（`[]`）、Firebase Android アプリ 2 件（残存 0）、IAM・SA `yadori-s2`・カスタムロール `yadoriS2Sender`（`billingEnabled=False`）、`gcloud` 一時セッション、ローカル `google-services.json`、端末アプリすべて削除確認済み |
| `D-M0-S3-1` | M0 S3 | ChatGPT 開発者モードおよび Claude Web / Desktop の実画面接続検証 | 一部完了（ChatGPT 実画面 OAuth・24 ツール認識・`hello.greet` 成功） | 2026-12-24、ChatGPT 実画面から `yadori-relay-staging` 経由で Pixel 6 Pro の OAuth 登録・24 ツール認識・`hello.greet` を確認。過程で判明した Cloudflare Workers `redirect: "error"` 不具合・`private_key_jwt` 未検証・Android Wasmtime ファイバースタック上の JNI `SIGSEGV` を修正済み。遅延 30/60/90 秒と Claude Web / Desktop 実画面は引き続き保留 |
| `D-M0-ADR6` | M0 ADR-0006 | FGS 種別（`dataSync`）および Wake 期限（15 秒）の正式確定 | 一部確定（Cranelift / `dataSync` / Wake 15 秒確定） | S1・S2 の実測により実行方式・FGS 種別・Wake 15 秒を確定（[ADR-0006](../adr/0006-runtime-wake.md)）。呼び出しタイムアウトの最終確認のみ `D-M0-S3-1` 完了後 |
| `D-M2-STAGING-1` | M2 staging | staging (`workers.dev`) へ本リレーをデプロイし、ChatGPT / Claude Web / Desktop から `yadori-hostd --relay` 経由でツールを呼び出す実接続確認 | 一部完了（staging デプロイ＋hostd・Pixel 6 Pro 実 HTTPS/WSS 接続確認済み、外部 AI 実画面のみ保留） | 2026-12-23、`yadori-relay-staging`（`https://yadori-relay-staging.kurosiko.workers.dev`、`yadori-s3-1911c7b8` 非変更確認済み）をデプロイし、desktop `yadori-hostd` E2E（接続 `794 ms`、`tools/call` n=5 `p50=182 ms` / 最大 `206 ms`、リフレッシュローテーション・失効 `401`）および Pixel 6 Pro 実機 `AndroidRelayE2eTest`（`adb reverse` なしの公開 HTTPS/WSS、16.36 秒、`tools/call` n=10 `p50=288 ms` / `p95=367 ms`、監査 14 件、センチネル漏洩 0 件）に合格（[m2.md](m2.md)）。外部 AI クライアント実画面接続のみ保留 |
| `D-M3-DEVICE-1` | M3 実機 | Android 14/15/16 実機 2 台以上で画面オフ 30 分後に Claude から `hello__greet` を呼び、初回応答時間（§1.3）を計測 | 一部完了（Pixel 6 Pro 実 FCM 確認済み） | 2026-12-23、Pixel 6 Pro（Android 17）× `yadori-relay-staging`（実 FCM HTTP v1）で `TunnelService` 停止状態から基準 **`1,948 ms`**、30 分 40 秒経過後に **`2,771 ms`**（`wake received priority=1 originalPriority=1`、ただし呼出時はロック解除直後の `mWakefulness=Awake`）を確認（[m3.md](m3.md)）。強制 Doze 下 50/50 は `D-M0-S2-1` で確認済み。Android 14〜16・2 台目および Claude 実画面は保留 |
| `D-M3-FORCESTOP-1` | M3 実機 | アプリ強制停止中に FCM が届かないこと、および手動起動後の復帰を確認 | 完了（Pixel 6 Pro） | 2026-12-23、強制停止中は `pid=empty` のまま `device_offline`（`15,720 ms`）、手動起動 → ホーム後の呼び出しは **`1,306 ms`** で `greeting=true` を確認（[m3.md](m3.md)） |
| `D-M3-CONSENT-1` | M3 実機 | 端末の `ConsentActivity` で拒否したとき、実クライアント側で認可エラーになること・ロック画面上に表示されないことの確認 | 完了（ローカルリレー・Pixel 6 Pro） | 2026-12-23、Pixel 6 Pro（Android 17）× ローカル `wrangler dev` の `AndroidRelayE2eTest` で拒否時 `error=access_denied`・承認時 StrongBox 署名グラント JWS 発行・`exported=false` を確認（外部 AI クライアント実画面は `D-M0-S3-1` / `D-M2-STAGING-1` で継続） |
| `D-M3-ONTIMEOUT-1` | M3 実機 | Android 15+ で 6 時間 `dataSync` 上限を短縮した状態で `TunnelService` がクラッシュせず停止し累計時間が記録されることの確認 | 完了（Pixel 6 Pro） | 2026-12-23、Pixel 6 Pro（Android 17）で `device_config` `data_sync_fgs_timeout_duration=12000` の `AndroidTunnelTimeoutAndNotificationTest` を両フレーバー実行し合格：`github` オンデマンド `elapsed_ms=12004`（残存サービス 0・クラッシュ 0・`FgsQuotaTracker` 記録）、`play` 常駐モード `elapsed_ms=12007`（`permanentTimedOutDayEpoch` 当日 UTC 日次フォールバック記録）。終了後に `data_sync_fgs_timeout_duration=null` 復元を確認済み（[m3.md](m3.md)） |
| `D-M3-KEYSTORE-1` | M3 計測 | Gradle Managed Devices / 実機で `AndroidKeystoreManager`（StrongBox / TEE）、`.so` コア起動の計測テスト | 完了（Pixel 6 Pro） | 2026-12-23、`AndroidCoreAndKeystoreTest` 3/3 合格（EC・AES 鍵とも **StrongBox** 確認、実 `arm64-v8a` `.so` での Cranelift / Pulley 起動＋同梱 `hello.yadori` インストール確認）。複数 API の Managed Devices マトリクスは任意継続 |
| `D-M4-ECHO-CLAUDE-1` | M4 実機 | `echo-http` を実機のファイル選択（SAF）からインストールし、権限確認・設定後に Claude から呼び出す確認 | スキップ | 外部クライアント（Claude）接続が必要 |
| `D-M4-ASK-LIVE-1` | M4 実機 | 書き込み系ツールの実行時に承認通知が表示され、許可・拒否・タイムアウトが AI 側へ正しく伝わる実機確認 | 一部完了（ローカル・staging リレー・Pixel 6 Pro 通知アクション確認済み） | 2026-12-23、`AndroidRelayE2eTest`（ローカル・staging 公開 HTTPS/WSS）で実機 `ask` の許可（`ALLOW_ONCE`）・拒否（`approval_rejected`）・タイムアウト（`approval_timeout`＋`PlatformBridge` 自動取消）を確認。さらに `AndroidTunnelTimeoutAndNotificationTest` で実機 `NotificationManager` の 3 アクション表示・取消・`PendingIntent` → `ApprovalReceiver` 解決を確認（[m4.md](m4.md)）。外部 AI クライアント実画面のみ未確認 |
| `D-M4-COMPOSE-INSTR-1` | M4 計測 | `M4ComposeUiTest`（インストール確認・ポリシー変更・グラント失効）のエミュレーター / 実機実行 | 完了（Pixel 6 Pro） | 2026-12-23、`espresso-core` を `3.7.0` に更新後に実機 Pixel 6 Pro（Android 17）で 3/3 合格（[m4.md](m4.md)） |
| `D-M4-A11Y-1` | M4 実機 | TalkBack 操作性およびフォントサイズ 200% 表示でのレイアウト崩れ確認 | 一部完了（200% 表示＋全 5 タブ意味ツリー 53/53 ラベル確認済み） | 2026-12-23、Pixel 6 Pro で `font_scale=2.0` 全 5 タブ表示確認（`1.0` に復元済み）に加え、`Switch` の `contentDescription` 修正後に全 5 タブの `uiautomator` 意味ツリーで **53/53 要素ラベル付き（`unlabeled=0`）** を確認（Home 10 / Plugins 7 / Connections 11 / Security 4 / Logs 21、[m4.md](m4.md)）。TalkBack 音声・ジェスチャー手動確認は未実施 |
| `D-M5-LIVE-1` | M5 実サイト / 実機 | 実 Moodle サイト（`~/git/modile/docs/live-verification.md` 準拠）および Android 実機の Yadori 経由で ChatGPT / Claude から読み取り 15 ツール・提出系 `ask` / `allow-until` を検証 | 一部完了（ローカル実サイト読み取り確認済み） | 2026-12-23、匿名化済みローカル `YadoriCore`＋`modile.wasm` 検証で 9 ツール合格・データなしスキップ 4・`ERR_UPSTREAM` 2（`get_timeline_courses` / `get_grades`）・`write_guard=PASS`・監査ログ非漏洩（`args_non_null=0`, `token_leaks=0`）を確認。`yadori-plugin-sdk::auth` 自動再ログインフォールバックも実装済み（[m5.md](m5.md)）。Android 実機＋外部 AI 実画面は保留 |
| `D-M6-SOAK-1` | M6 ソーク | 24 時間ソークテスト（15 分ごと 96〜100 回 Wake、成功率 99% 以上、p50 4 秒以下 / p95 8 秒以下） | スキップ（自動計測スクリプト整備済み） | `scripts/soak-test.mjs` を作成・スモークテスト合格済み（[m6.md](m6.md)）。24 時間放置環境が整い次第実行 |
| `D-M6-BATTERY-1` | M6 計測 | Battery Historian による 24 時間バッテリー消費計測（オンデマンド待機中の消費 +1% 以内、Pixel＋省電力強化端末） | スキップ（自動計測スクリプト整備済み） | `scripts/battery-collect.sh` を作成・構文確認済み（[m6.md](m6.md)）。実機 2 台以上・24 時間計測環境が整い次第実行 |
| `D-M6-APK-SIZE-1` | M6 最適化 | リリース APK の `arm64-v8a` ABI split および R8（`isMinifyEnabled` / `isShrinkResources` + JNA/UniFFI keep ルール）有効化で §1.3 の 40 MB 以下を達成・実機起動確認 | 完了（Pixel 6 Pro） | 2026-12-23、R8 + `arm64-v8a` 限定で `github` `25,824,444` バイト（24.6 MiB）・`play` `25,824,252` バイト（24.6 MiB）を達成し、Pixel 6 Pro 実機コールド起動（620 ms・JNA/R8 エラー 0・`hello` 自動インストール）を確認（[m6.md](m6.md)） |
| `D-M6-RELEASE-1` | M6 リリース | `v0.1.0-beta.1` タグ打刻、署名済み APK の GitHub Releases 公開、production リレーのデプロイ | 実施中（`v0.1.0-beta.1` 準備完了・タグ公開手順中） | 2026-12-24、Apache-2.0 公開・`https://yadori.kurosiko.com` 本番リレー稼働・Spark Firebase (`yadori-prod-98b189`, `billingEnabled=False`)・恒久リリース署名鍵 / `GOOGLE_SERVICES_JSON_BASE64` Secrets 登録完了（長期計測 `D-M6-SOAK-1` / `D-M6-BATTERY-1` は v1.0 向けに継続保留、[m6.md](m6.md)） |
| `D-P5-IOS-1` | P5 iOS CI / Simulator | macOS / Xcode 16+ 上で `./scripts/build-ios-libs.sh --debug --sim-only`、`xcodegen generate`、`xcodebuild test`（Simulator）を通す確認 | 完了（MacBook Air・Xcode 27.0 / iOS 27.0 Simulator） | 2026-12-27、Apple Silicon MacBook Air（macOS 27.2.1 / Xcode 27.0 / Rust 1.100.1 / XcodeGen 2.49.1）で `./scripts/build-ios-libs.sh --debug`（`ios-arm64` + `ios-arm64-simulator` XCFramework）、`xcodegen generate`、`xcodebuild build-for-testing`（Simulator）、`xcodebuild build`（`iphoneos` 実機 arm64）、および `iPhone 17`（iOS 27.0 Simulator）上の `xcodebuild test`（17 件実行・16 件合格・1 件想定スキップ [無署名テストホストでの Keychain entitlement]・失敗 0、実 Rust コア + Pulley + 同梱 `hello.yadori` を含む）の通過を確認。過程で判明した macOS Bash 3.2 空配列展開・UniFFI 0.33 C ヘッダバッククォート・`SecureEnclave.isAvailable`・XcodeGen `INFOPLIST_FILE` / `EXCLUDED_ARCHS` を修正済み |
| `D-P5-IOS-2` | P5 iOS 実機 | iPhone 実機で Secure Enclave 鍵生成・署名、Pulley WASM 実行（`hello.yadori` / `echo-http`）、Files/AirDrop からの `.yadori` 取り込み、Face ID / Touch ID 同意、VoiceOver / Dynamic Type 表示を確認 | 未実施（実機・macOS 環境待ち） | [ADR-0012](../adr/0012-ios-port.md) の実機受け入れ確認 |
| `D-P5-IOS-3` | P5 iOS APNs | 有料 Apple Developer Team の `aps-environment` entitlement と Cloudflare Workers リレーの `APNS_*` シークレットを設定し、APNs `wake` / `consent` 実配信・バックグラウンド復帰を確認 | 未実施（Apple Developer 契約・実機待ち） | リレー単体・結合テスト（`relay/test/apns.test.ts`）はローカル検証済み |

## 各項目の詳細

### `D-M0-S2-1` / `D-M0-S2-2` / `D-M0-S2-CLEANUP`（完了・2026-12-23）

- 50 回強制 Doze 本計測（`connected_ms` min `497` / p50 `787` / p95 `1014` / max `1061 ms`、`first_response_ms` min `588` / p50 `870` / p95 `1127` / max `1177 ms`、50/50 成功・タイムアウト 0）を [S2 検証記録](../spikes/S2.md) に反映済み。
- 本番アプリ × `yadori-relay-staging`（実 FCM HTTP v1）で `onTimeout` 1.09 秒後の実高優先度 FCM 受信時の昇格拒否・安全停止（`D-M0-S2-2`）を確認済み。
- Cloudflare `yadori-s2`・staging 一時 Secrets・Firebase Android アプリ 2 件・IAM / サービスアカウント / カスタムロール・ローカル一時 `gcloud` セッション・端末アプリ・`device_config` をすべて削除・復元確認済み。

### `D-M0-S3-1`: ChatGPT 開発者モード / Claude Web / Desktop の実接続確認

- S3 の公開検証用 Worker（`https://yadori-s3-1911c7b8.kurosiko.workers.dev`）は維持中（2026-12-23 に HTTP 200 を確認）。
- 所有者の手動確認先:
  - `Yadori A`: `https://yadori-s3-1911c7b8.kurosiko.workers.dev/d/a/p/demo/mcp`
  - `Yadori B`: `https://yadori-s3-1911c7b8.kurosiko.workers.dev/d/b/p/demo/mcp`
- `hello__greet`（`delay=0, fail=false` / `fail=true` / `delay=30, 60, 90`）の呼び分け・エラー表示・遅延耐性を確認し、[互換性表](../compat-matrix.md) と [S3 検証記録](../spikes/S3.md) に追記する。確認完了後に Worker `yadori-s3-1911c7b8` と KV を削除する。
- Claude Web / Desktop は現在利用可能な環境がないため未確認のまま保持する。

### `D-M0-ADR6`: ADR-0006 の確定状況

- 2026-12-23、S1・S2 実測完了により [ADR-0006](../adr/0006-runtime-wake.md) の実行方式（Cranelift 既定・Pulley 切替可能）、オンデマンド FGS 種別（`dataSync`）、Wake 期限（15 秒）を確定した。
- 呼び出しタイムアウト・承認待ち上限の最終確認のみ `D-M0-S3-1` の実クライアント結果待ちとする。

### `D-M2-STAGING-1`: M2 staging での実外部クライアント接続確認

- M2 のローカル結合テスト（`./scripts/e2e.sh`）およびリレー単体テスト（Vitest 6 ファイル / 21 テスト、`FCM_ACCESS_TOKEN` 対応テストを含む）は [M2 検証記録](m2.md) のとおり完了。
- 2026-12-23、別 Worker `yadori-relay-staging`（`https://yadori-relay-staging.kurosiko.workers.dev`）へデプロイし（M0 検証用 `yadori-s3-1911c7b8` は非変更・HTTP 200 維持）、desktop `yadori-hostd` E2E（接続 `794 ms`、`tools/call` n=5 `p50=182 ms` / 最大 `206 ms`、リフレッシュローテーション・失効 `401`）と Pixel 6 Pro 実機 `AndroidRelayE2eTest`（`adb reverse` なしの公開 HTTPS/WSS、`16.36 秒`、`tools/call` n=10 `p50=288 ms` / `p95=367 ms`、監査 14 件、センチネル漏洩 0 件）に合格。
- ChatGPT / Claude Web / Desktop 実画面から `yadori-hostd --relay` 経由で `hello__greet` 等を呼ぶ確認のみ引き続き保留する。

### `D-M3-*`: M3 Android 実機 / 計測検証

- 2026-12-23、Pixel 6 Pro（Android 17）で `D-M3-KEYSTORE-1`、`D-M3-CONSENT-1`、`D-M3-ONTIMEOUT-1`、`D-M3-FORCESTOP-1` を完了し、`D-M3-DEVICE-1` も実 FCM Wake（基準 `1,948 ms`、30 分 40 秒経過後 `2,771 ms`）まで確認した（詳細は [m3.md](m3.md)）。Android 14〜16 実機・2 台目および外部 AI クライアント経由のみ継続保留。

### `D-M4-*`: M4 権限 UI / 実機 / アクセシビリティ検証

- 2026-12-23、Pixel 6 Pro（Android 17）で `D-M4-COMPOSE-INSTR-1`（3/3）、`D-M4-ASK-LIVE-1` のローカル・staging 公開リレー経由確認＋実機 `NotificationManager` 3 アクション解決、および `D-M4-A11Y-1` のフォントサイズ 200%・全 5 タブ意味ツリー検査（53/53 ラベル付き・`unlabeled=0`）を確認済み（詳細は [m4.md](m4.md)）。`D-M4-ECHO-CLAUDE-1`、TalkBack 音声・ジェスチャー手動確認、外部クライアント経由の `ask` 確認は継続保留。

### `D-M5-LIVE-1`: M5 実 Moodle サイト / 実機 / 外部クライアント検証

- [ADR-0008](../adr/0008-modile-plugin-self-contained.md) により `plugins/modile` を自己完結型 WASM コンポーネント（23 ツール）として実装し、fixture 統合テストと `yadori-plugin-sdk::auth` 自動再ログイン復旧テスト（[m5.md](m5.md)）を完了。
- 2026-12-23、匿名化済みローカル実 Moodle 読み取りチェック（URL・組織・件数・内容は一切非出力）で 9 ツール合格・データなしスキップ 4・`ERR_UPSTREAM` 2（`get_timeline_courses`、`get_grades`）・`write_guard=PASS`・監査ログ非漏洩を確認。Android 実機と ChatGPT / Claude 実画面からの確認は継続保留。

### `D-M6-*`: M6 長期実機計測・正式ベータリリース公開

- `scripts/soak-test.mjs` および `scripts/battery-collect.sh` を整備・スモークテスト済み（[m6.md](m6.md)）。
- `D-M6-SOAK-1`・`D-M6-BATTERY-1` は 24 時間計測環境が整い次第 v1.0 正式版前に実施する。
- `D-M6-RELEASE-1`: 2026-12-24、所有者承認により両リポジトリ（`kurosiko/yadori`・`kurosiko/yadori-plugin-modile`）を Apache-2.0 で `public` 化し、本番リレー（`https://yadori.kurosiko.com`、Cloudflare Workers Git Integration 運用）・Spark 無料プラン Firebase（`yadori-prod-98b189`、`billingEnabled=False`、最小権限カスタムロール `yadoriProdFcmSender`）・恒久リリース署名鍵および GitHub Secrets 5 件を整備して `v0.1.0-beta.1` 公開へ進める（詳細は [m6.md](m6.md)）。

### `D-P5-IOS-*`: iOS（iPhone）移植版の macOS / 実機 / APNs 検証

- 2026-12-25、[ADR-0012](../adr/0012-ios-port.md) に基づき `ios/`（SwiftUI 5 タブアプリ + XCTest 8 ファイル + XcodeGen）、`scripts/build-ios-libs.sh`、`.github/workflows/ios.yml`、`yadori-runtime` の Pulley + `ios_sandbox_mode`、リレーの直接 APNs HTTP/2 Wake 送信（`relay/src/apns/index.ts`）を実装した。
- 2026-12-27、Apple Silicon MacBook Air（macOS 27.2.1 / Xcode 27.0 / Rust 1.100.1 / XcodeGen 2.49.1 / `iPhone 17` iOS 27.0 Simulator `24A434`）で `D-P5-IOS-1` を完了した（`./scripts/build-ios-libs.sh --debug`、`xcodegen generate`、Simulator `build-for-testing`、`iphoneos` 実機 arm64 `build`、`xcodebuild test` 17 件実行・16 件合格・1 件想定スキップ・失敗 0）。
- `D-P5-IOS-2`（iPhone 実機での Secure Enclave / Pulley / `.yadori` 取り込み / Face ID / VoiceOver）および `D-P5-IOS-3`（有料 Apple Developer Team の APNs 実配信）は引き続き未実施とし、完了扱いにしない。
