# ADR-0011 端末起動時の自動起動・リレー接続

- 状態: 採用（2026-12-25）
- 関連する設計: [計画書](../01-implementation-plan.md) §7.11、`N-02`、`F-24`、[ADR-0006](0006-runtime-wake.md)

## 背景

これまで `BootReceiver`（`ACTION_BOOT_COMPLETED`）は、利用者が常駐モード（`F-24`）を有効にした場合のみ `TunnelService` を起動していた。一方、通常のオンデマンド運用でも「スマホの再起動後にアプリを開かなくても自動起動してリレーへ接続を試みたい」という利用ニーズがある。

ただし `targetSdk = 37`（Android 15 以降、API 35+）では、`BOOT_COMPLETED` ブロードキャストレシーバーから `dataSync` タイプのフォアグラウンドサービス（FGS）を直接起動することが OS によって禁止されており、`ForegroundServiceStartNotAllowedException` が発生する。

## 決定

1. **既定 ON のオプトアウト設定（`autoConnectOnBoot`）**
   - `AppPreferences.autoConnectOnBoot` の既定値を `true` とし、ホーム画面の「接続モード」カードからいつでも無効化できる。
   - リレー URL が未設定の場合は起動をスキップする。
   - `autoConnectOnBoot == false` でも常駐モード（`F-24`）が有効な場合は従来どおり起動を試みる。

2. **フレーバー・OS バージョン別の起動戦略（`BootStartPolicy`）**
   - **`github` フレーバー（API 34+）**: `TunnelService` を `ACTION_BOOT_CONNECT` と `FOREGROUND_SERVICE_TYPE_SPECIAL_USE` で起動する。常駐モードが OFF なら 120 秒アイドルタイムアウト後に自動停止し、ON なら `START_STICKY` で継続する。
   - **`github` フレーバー（API 33 以下） / `play` フレーバー（API 34 以下）**: `ACTION_BOOT_CONNECT` を `dataSync` で起動する。
   - **`play` フレーバー（API 35+）**: `FOREGROUND_SERVICE_SPECIAL_USE` を宣言しないため、`BOOT_COMPLETED` から直接 FGS を起動せず `BootConnectJobService`（`JobScheduler`、`NETWORK_TYPE_ANY`、指数バックオフ）へフォールバックする。
   - **実行時の拒否フォールバック**: `startForegroundService()` または `startForeground()` が `ForegroundServiceStartNotAllowedException` / `SecurityException` 等で拒否された場合は、クラッシュさせず `BootConnectJobService` をスケジュールする。

3. **ネットワーク準備待ち・リトライ**
   - `ACTION_BOOT_CONNECT` では `TunnelCoordinator.connectWithRetry()` を用い、起動直後のネットワーク未接続に備えて指数バックオフ（3 秒 / 6 秒 / 12 秒）で再試行する。`ConnectivityManager.NetworkCallback.onAvailable` が発火した際は待機を打ち切って即座に再試行する。
   - `BootConnectJobService` は接続・初期カタログ送信・FCM トークン同期を完了後、`TunnelService` が稼働していなければ `disconnectAsync(appScope)` で切断して終了し、ゾンビソケットを残さない（以後の要求は FCM Wake で即時復帰する）。

## 影響・`N-02` との関係

- オンデマンドモード時は起動直後の接続試行・初期同期のあと、120 秒アイドル（`TunnelService` 経由）またはジョブ完了時（`BootConnectJobService` 経由）に切断されるため、待機中に常時ネットワーク接続を持たない `N-02` の方針を維持する。
- 利用者が完全に自動起動を望まない場合は、ホーム画面の「端末起動時に自動で接続」を OFF にできる。
- `play` フレーバーおよび `main` マニフェストには `FOREGROUND_SERVICE_SPECIAL_USE` を追加しない。
- Android の強制停止状態では `BOOT_COMPLETED` も FCM も届かない仕様は変わらない。
