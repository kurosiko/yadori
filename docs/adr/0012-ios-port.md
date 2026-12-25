# ADR-0012 iPhone（iOS）移植版アーキテクチャ（F-38）

- 状態: 採用（2026-12-25）
- 関連する設計: [計画書](../01-implementation-plan.md) §1.2、§3.2（F-38）、§7.3、§7.6〜§7.10、§11（P5）、[ADR-0001](0001-wasm.md)、[ADR-0002](0002-wake.md)、[ADR-0004](0004-grants.md)、[ADR-0005](0005-store.md)

## 背景

Yadori の MVP は Android を対象としてきたが、iPhone（iOS 17 以降）でも同じ Rust コア（`yadori-core`）・WASM プラグイン形式（`.yadori` / `yadori:plugin@0.1.0`）・リレープロトコル（v1）・セキュリティ不変条件のまま自分専用のリモート MCP サーバーを動かせるようにする。

iOS には Android と比べて次のプラットフォーム制約がある。

1. **JIT / 動的実行可能メモリの禁止（W^X）と厳しい仮想アドレス空間上限（Jetsam）**: App Store 配布および通常プロビジョニングでは `PROT_EXEC` ページの動的マッピングができない。
2. **バックグラウンド実行の制約**: Android のような任意のフォアグラウンドサービス（`dataSync` / `specialUse`）は利用できない。サイレントプッシュ（`background`）は OS の予算制御により間引き・遅延されることがあり、ユーザーがアプリをスワイプ終了した後は配信されない。
3. **DNS サンドボックス**: iOS サンドボックスでは `/etc/resolv.conf` を直接参照できず、携帯回線・VPN・iCloud Private Relay を通じて解決するには Darwin システムリゾルバを使う必要がある。
4. **プッシュ基盤**: iOS に Firebase SDK を持ち込まず、リレーから APNs HTTP/2 API へ直接送信する方が依存・サプライチェーン・バイナリサイズ・プライバシー面で簡潔である。

## 決定

### 1. WASM 実行方式: Pulley インタプリタを強制（`pulley64`）

`target_os = "ios"`（およびテスト用の `RuntimeConfig::ios_sandbox_mode`）では Cranelift ネイティブコード生成ではなく **Wasmtime Pulley（`pulley64`）インタプリタ** を強制し、次のエンジン設定を適用する。

- `signals_based_traps(false)`
- `macos_use_mach_ports(false)`
- `memory_reservation(0)`
- `memory_guard_size(0)`
- `memory_reservation_for_growth(16 * 1024 * 1024)`（16 MiB）
- `memory_init_cow(false)`

Pulley は実行可能メモリ（`PROT_EXEC`）を一切マップしないため iOS の W^X 制約と整合し、仮想アドレス空間の予約も最小限に抑える。`signals_based_traps(false)` 付きの事前コンパイルキャッシュは通常キャッシュと衝突しないようファイル名に `-nosig` タグを付与する。

### 2. DNS 名前解決: システムリゾルバ（`tokio::net::lookup_host`）

Android と同様に、`target_os = "ios"` では `HickoryDnsResolver` 内部で `tokio::net::lookup_host`（Darwin `getaddrinfo` / mDNSResponder）を使用する。`EgressGuard` による「許可リスト検査 → 解決済み全 IP のグローバル到達可能性検査 → IP 固定接続 → 3xx リダイレクト非追跡」はそのまま維持する。

### 3. 暗号鍵と秘密情報の保護: Secure Enclave / Keychain（`ThisDeviceOnly`）

- **端末署名鍵（`yadori_device_key`）**: 実機では `CryptoKit.SecureEnclave.P256.Signing.PrivateKey` を使用し、不透明な `dataRepresentation` を Keychain に `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`（`kSecAttrSynchronizable = false`）で保存する。Simulator 等 Secure Enclave 非対応環境のみ通常の `P256.Signing.PrivateKey` へフォールバックする。
  - 公開鍵形式は `publicKey.x963Representation`（65 バイト非圧縮 SEC1: `0x04 || X(32) || Y(32)`）。
  - 署名形式は `signature(for:).rawRepresentation`（64 バイト `r || s`、ES256）。
- **封印鍵（`yadori_seal_key`）**: 256-bit `SymmetricKey` を同じ `ThisDeviceOnly` 属性・非同期で Keychain に保存し、`AES.GCM`（`12B nonce || ciphertext || 16B tag` の `combined` 形式）で封印・開封する。
- **バックアップ除外**: SQLite（`yadori.db`）と `device.json` を置く `Application Support/yadori-core` ディレクトリに `URLResourceValues.isExcludedFromBackup = true` を設定し、Android の `android:allowBackup="false"` と同等の保護を保つ。

### 4. バックグラウンド実行とリレーからの直接 APNs Wake（3 層モデル）

iOS の制約をユーザーに正直に案内したうえで、次の 3 層で接続を提供する。

1. **フォアグラウンド接続（主経路・100% 確実）**: アプリ表示中にリレーへ WebSocket トンネルを張る。無料の Personal Team 署名でも Push entitlement なしで利用できる。必要に応じて接続中のみ画面スリープを抑止する「画面をオンのまま維持」トグル（既定 OFF）を提供する。
2. **短時間のバックグラウンド継続**: アプリがバックグラウンドへ移行した際、`UIApplication.beginBackgroundTask`（約 25〜30 秒）で処理中の `tools/call` を完了し、その後トンネルをクリーン切断して待機中通信ゼロ（`N-02`）を守る。
3. **リレーからの直接 APNs HTTP/2 Wake（Firebase 不使用）**: Cloudflare Workers リレーが `jose` で ES256 プロバイダー JWT（`.p8` 鍵、50 分キャッシュ）を署名し、`api.push.apple.com` または `api.sandbox.push.apple.com` へ直接送信する。
   - `tools/call` オフライン Wake: `apns-push-type: background`、`apns-priority: 5`、`apns-expiration: +15s`、本文 `{ aps: { "content-available": 1 }, t: "wake", rid }`。
   - `consent_req` オフライン Wake: `apns-push-type: alert`、`apns-priority: 10`、`apns-expiration: +300s`、ローカライズキーのみ（`title-loc-key` / `loc-key`）を含め、**クライアント名・照合コード・プロファイル・引数・秘密情報を一切プッシュ本文へ含めない**。
- `ask` 承認通知は `UNUserNotificationCenter` のカテゴリ・アクション（「今回だけ許可」「1 時間許可」「拒否」）でバックグラウンド解決に対応する。

### 5. API 互換性と追加変更

- **破壊的変更なし**: WIT `yadori:plugin@0.1.0`、`yadori-proto` WebSocket フレーム v1、マニフェストスキーマ v1、端末 SQLite スキーマは一切変更しない。
- **`yadori-ffi`**: `crate-type` に `staticlib` を追加し、`YadoriCoreHandle::update_apns_token(apns_token: String, sandbox: bool)` を追加する（Android の `update_fcm_token` は変更しない）。
- **リレー HTTP / DO SQLite**: `POST /v1/devices` と `PUT /v1/devices/:id/push` に任意の `apns_token`・`apns_environment`（`production` / `sandbox`）を追加し、既存 `device` テーブルは `PRAGMA table_info(device)` を用いて冪等に `ALTER TABLE` マイグレーションする。`fcm_token` 経路は維持する。

### 6. ビルド・構成・CI

- **UI**: SwiftUI（iOS 17+、Swift 5.9、サードパーティ Swift パッケージ依存ゼロ）。
- **プロジェクト生成**: XcodeGen（`ios/project.yml`）と `scripts/build-ios-libs.sh`（static XCFramework 生成 + UniFFI Swift バインディング生成）。
- **Apple `ld64` 対策**: Wasmtime 52 の `helpers.c` が `#ifndef CFG_TARGET_OS_macos` 下で弱参照する libunwind シンボルについて、`OTHER_LDFLAGS` に `-Wl,-U,___unw_add_dynamic_eh_frame_section`・`-Wl,-U,___unw_remove_dynamic_eh_frame_section`・`-Wl,-U,___unw_add_dynamic_fde` を設定する。
- **CI**: `.github/workflows/ios.yml`（`macos-15`）。本作業環境は Linux のため、Xcode / Simulator ビルド・実機検証・APNs 実配信は [保留項目一覧](../verification/deferred.md) で管理する。

## 影響

- iOS 実機・Simulator・App Store 審査向けの制約を回避しつつ、Android・PC (`hostd`) と同一のセキュリティ不変条件とプラグイン資産を共有できる。
- 無料 Apple ID 開発ではフォアグラウンドモードがそのまま動作し、有料 Apple Developer Program 環境では `aps-environment` entitlement とリレー側 `APNS_*` シークレット設定で APNs Wake を有効化できる。
