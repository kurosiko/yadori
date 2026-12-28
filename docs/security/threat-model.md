# Yadori 脅威モデル（STRIDE）とセキュリティ自己レビュー

- 対象バージョン: v0.1.0 準備（M6、2026-12-23）
- 関連: [実装計画書](../01-implementation-plan.md) §1.3、§7、§9、[テスト計画](../02-testing-and-debugging.md) §2.2、[ADR-0001〜0008](../adr/)

## 1. 信頼境界と主要資産

| 境界 | 守る資産 | 信頼レベル |
|---|---|---|
| AI クライアント ↔ リレー (HTTPS / OAuth / MCP) | アクセストークン、ツール呼び出し本文、承認権限 | 非信頼（プロンプトインジェクション・侵害の可能性あり） |
| リレー Worker / DO ↔ 端末トンネル (WSS) | 端末 JWT、グラント JWS、カタログ、保留中要求 | 半信頼（インフラ侵害時でも本文非保存・グラント偽造不可を要求） |
| FCM → Android アプリ | Wake トリガー (`{t: "wake", rid}`) | 低信頼（本文を含めず、起動トリガーのみ） |
| APNs → iOS アプリ | Wake トリガー (`{t: "wake", rid}`、同意通知は `title-loc-key` / `loc-key` のみ) | 低信頼（クライアント名・照合コード・プロファイル・本文を一切含めない） |
| Android ホスト ↔ Keystore / SQLite | 端末 P-256 鍵、AES-256-GCM 封印鍵、プラグイン秘密情報、監査ログ | 信頼基点（StrongBox/TEE 優先、`allowBackup="false"`） |
| iOS ホスト ↔ Secure Enclave / Keychain / SQLite | 端末 P-256 鍵、AES-256-GCM 封印鍵、プラグイン秘密情報、監査ログ | 信頼基点（Secure Enclave 優先、`ThisDeviceOnly` 非同期、`isExcludedFromBackup = true`） |
| Android / iOS / hostd ホスト ↔ WASM プラグイン | ホスト環境変数・FS・ソケット、他プラグインの KV/秘密情報、実行時間・メモリ | 非信頼（二重の能力検査＋サンドボックス隔離。iOS は Pulley 強制で `PROT_EXEC` 不使用） |
| WASM プラグイン → 外部 HTTPS (Egress Guard) | 内部ネットワーク（LAN/loopback/CGNAT/link-local）、許可外ドメイン | 非信頼（厳格な許可リスト＋解決済み IP 検査＋リダイレクト非追跡） |

## 2. STRIDE 脅威マトリクス

| 領域 | 脅威 (STRIDE) | 対策（実装済み） | 検証手段 |
|---|---|---|---|
| **リレー / OAuth** | S: 偽クライアントによる認可乗っ取り | PKCE S256 必須、CIMD 検証、`redirect_uri` 許可リスト、`resource`/`aud` 照合、認可画面と端末の 2 桁照合コード、`ConsentActivity` の `showWhenLocked="false"` | `relay/test/oauth.test.ts` |
| **リレー / OAuth** | S/T: 端末 JWT / リフレッシュトークン再利用 | 端末 JWT `exp` 60 秒・`jti` リプレイ防止、リフレッシュトークンハッシュ保存・ローテーション・再利用検知でファミリーごと失効 | `relay/test/device-auth.test.ts`, `relay/test/oauth.test.ts` |
| **リレー / グラント** | S/E: リレー侵害による未承認・失効済みツール実行 | 端末 Keystore 鍵で署名した ES256 グラント JWS。端末が全要求で署名・`exp`・失効状態・`cid`・`prof` を独自検証（リレー検証を切っても拒否） | `crates/yadori-core/tests/tunnel_grant.rs`, `e2e/run.mjs` |
| **リレー** | I: 要求・応答本文のリレー滞留・ログ漏洩 | 本文はメモリ通過のみ。DO SQLite・`console.*` に書かない。`device_id` もログ時はハッシュ化 | `relay/test/mcp.test.ts`（ストレージ・ログ全走査） |
| **リレー** | D: 端末登録・同意要求・ツール呼び出しの洪水 | 端末登録 10/分/IP、同意要求 10/時/端末、ツール呼び出し 60/分、フレーム上限 1 MiB、Wake 15 秒 / 呼び出し 90 秒タイムアウト | `relay/test/mcp.test.ts`, `crates/yadori-proto` |
| **ポリシー** | E: プロンプトインジェクション等による不正書き込み | 拒否（`deny`）優先、書き込み系ツール既定 `ask`（マニフェストの `allow` 提案を警告＋上書き）、`allow-until` 最大 24 時間、クライアント/プロファイル分離、レート制限 30/分 | `crates/yadori-policy`（表駆動 49 件 + 境界 11 件 + proptest 3 件） |
| **パッケージ** | T: 悪意ある `.yadori`（改ざん、zip bomb、zip slip、鍵差し替え） | Ed25519 署名検証、`SIGNATURE` 外ファイル拒否、50 MB/64 ファイル/シンボリックリンク禁止/圧縮率検査、TOFU 鍵変更警告＋UI 明示確認チェックボックス必須 | `crates/yadori-package`, `M4ComposeUiTest.kt` |
| **WASM 能力** | E: 未宣言能力・FS・ソケットの不正利用 | マニフェスト宣言・ユーザー承認・Linker 登録の 3 点一致。`wasi:filesystem/*`・`wasi:sockets/*` は静的拒否。`wasi:cli/*` は ADR-0007 の空・非継承スタブのみ | `evil-import-fs`, `evil-import-notify`, `inspect.rs` 単体テスト, `evil-secrets` (`env` 0 件) |
| **WASM 資源** | D: 無限ループ、メモリ爆弾、巨大出力、連続クラッシュ、同時洪水 | epoch 10 ms 刻み中断、`StoreLimits`、出力上限超過で `output_too_large`、連続 5 回トラップで自動無効化、同時実行セマフォ（全体 4 / 個別 2） | `evil-loop`, `evil-memory`, `evil-output`, `evil-trap`, `evil-flood` |
| **WASM 入力** | T/I: ツール名衝突・Unicode 混入・巨大説明文・プロンプト注入 | `^[a-z][a-z0-9_]*$`・公開名 64 文字制限、説明文 2 KB / 入力スキーマ 16 KB 上限、2 KB 以内の注入文は権限確認画面でそのまま表示 | `evil-names`, `evil-desc`, `evil-desc-inject`, `evil-mismatch` |
| **Egress Guard** | I/E: SSRF、DNS リバインディング、リダイレクト悪用 | 許可リスト（完全一致 or 先頭 `*.`、IP/localhost 禁止）、`hickory-resolver` で全 IP がグローバル到達可能か検査し IP 固定接続、3xx 非追跡、監査ログはホスト・メソッド・ステータス・バイト数のみ | `evil-egress`, `crates/yadori-runtime/src/egress.rs`, `modile_plugin.rs` |
| **秘密情報 / ログ** | I: 秘密情報の平文保存・ログ露出 | Android Keystore AES-256-GCM 封印のみ SQLite 保存、UI 書き込み専用・状態非保持、`DebugLogBuffer` 引数/秘密非記録、`audit_log.args_preview` 既定 `NULL`、`FrameRecorder` 既定本文ハッシュ化 | `crates/yadori-store`, `M4WorkflowTest.kt`, `modile_plugin.rs`, `e2e/run.mjs` |
| **否認** | R: 不正・異常呼び出しの追跡不能 | クライアント → リレー (`X-Yadori-Request-Id`) → 端末 → 監査ログ → プラグイン `call-context.request-id` まで `request_id` で一貫追跡 | `crates/yadori-core`, `relay/test/mcp.test.ts` |

## 3. 既知の残余リスクと緩和策

- **2 KB 以内のツール説明文によるプロンプトインジェクション**: 完全な自動遮断は困難なため、長さ上限（2 KB）＋インストール画面・詳細画面での表示＋書き込み系 `ask` 必須＋プロファイル分離で被害半径を限定する。
- **リレーによるメタデータ観測**: 本文は保存しないが、接続元 IP・時刻・`device_id` ハッシュ・ツール件数等のメタデータは Cloudflare Workers 上を通過する。懸念がある利用者はセルフホスト（[relay/README.md](../../relay/README.md)）を利用できる。
- **強制停止・OEM 省電力**: 強制停止中は FCM が届かない（Android の仕様）。UI 上の案内カードで明示し、任意で常駐モード（F-24）を選択可能。
- **実機・長期運用未確認項目**: 24 時間ソークテスト、Battery Historian、実機 TalkBack / Keystore StrongBox、外部クライアント実画面接続は [deferred.md](../verification/deferred.md) で管理している。

## 4. 依存関係・静的解析スキャン（2026-12-23）

- **Rust (`cargo deny check`)**: `advisories ok, bans ok, licenses ok, sources ok`（`cargo-audit` バイナリは本環境に未導入のため、`cargo deny check advisories` の RustSec アドバイザリ検査で代替）。
- **Relay (`cd relay && npm audit --audit-level=high`)**: `found 0 vulnerabilities`。
- **Android Lint**: `githubDebug` / `core-bridge` ともエラー 0。`android:allowBackup="false"`、`ConsentActivity` の `showWhenLocked="false"`、`BootReceiver` の action 検証、`specialUse` の `PROPERTY_SPECIAL_USE_FGS_SUBTYPE` 宣言を確認済み。
- **iOS（ADR-0012）**: `ios/` の SwiftUI 実装はサードパーティ依存ゼロ、Wasmtime Pulley（`pulley64`、`signals_based_traps(false)`）強制、Secure Enclave / Keychain（`ThisDeviceOnly`・iCloud 非同期）、`yadori-core/` の `isExcludedFromBackup = true`、APNs ペイロード非機微化（ローカライズキーのみ）を実装。Linux 上で `ios_sandbox_pulley_mode_runs_plugins_and_enforces_limits` および Relay `apns.test.ts` を検証し、macOS / Xcode / 実機確認は [deferred.md](../verification/deferred.md) で管理する。
