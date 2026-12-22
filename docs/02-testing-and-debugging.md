# テストとデバッグ計画

- 対象: Yadori の全コンポーネント(Rust コア、WASM プラグイン、リレー、Android アプリ)
- 関連: [01-implementation-plan.md](01-implementation-plan.md)

> [!TIP]
> デバッグの基本方針は**「まず PC で再現する」**。Rust コアは Android と PC (`yadori-hostd`) で共通なので、端末固有の問題(FCM、FGS、Keystore、Doze)以外は、hostd とローカルのリレーだけで再現・修正できる構成にしてある。

---

## 1. テストの全体像

```mermaid
flowchart TB
  U["単体テスト: policy / manifest / package / proto (cargo test, vitest)"]
  C["コンポーネントテスト: runtime + テスト用プラグイン、悪意あるプラグインのスイート"]
  K["契約テスト: Rust と TS が同じフレーム・グラントの fixture を読む"]
  I["結合テスト (e2e/): hostd + wrangler dev + MCP クライアント"]
  A["Android: JVM 単体、Compose UI、計測テスト (Gradle Managed Devices)"]
  M["実機と実クライアント: 互換性の表、ソーク、バッテリー計測"]
  U --> C --> K --> I --> A --> M
```

| 層 | 実行タイミング | 所要時間の目安 |
|---|---|---|
| 単体・コンポーネント・契約 | 毎回のプッシュ (CI) | 5 分以内 |
| 結合 (e2e) | PR ごと (CI) | 10 分以内 |
| Android の UI・計測テスト | PR ごと(android/ に変更があるとき) | 15 分以内 |
| 実機・実クライアント | マイルストーンの完了時、リリース前 | 半日 |
| ソーク・バッテリー | M3 以降、リリース前 | 24 時間 |

---

## 2. 層ごとのテスト内容

### 2.1 Rust の単体テスト

| クレート | 重点 |
|---|---|
| `yadori-policy` | §7.4 の評価順をすべて表駆動で検査する。拒否優先、`allow-until` の期限の境界、スコープの組み合わせ。`proptest` で「どの入力でも `deny` 設定が `allow` にならない」ことを確かめる |
| `yadori-manifest` | 正常な例と異常な例(名前の規則、64 文字の上限、ワイルドカード、IP リテラル、書き込み系の `allow`)。JSON Schema とコードの検証結果が一致すること |
| `yadori-package` | 署名の改ざん、ファイルの追加・削除、zip slip、zip bomb、シンボリックリンク、鍵の変更 (TOFU) |
| `yadori-proto` | 全フレームの serde の往復、未知のフィールドを無視すること、`v` が不一致のとき拒否すること |
| `yadori-store` | マイグレーションの前進、監査ログの保持期間、KV の容量、秘密情報を平文で保存しないこと |
| `yadori-mcp` | 公開名の変換、`isError` への変換、キャンセル、progress の中継 |

### 2.2 ランタイムのコンポーネントテスト

`plugins/testing/` のプラグインを CI でビルドし、`yadori-runtime` のテストから実行する。

**悪意あるプラグインのスイート**(すべて「検知・遮断」が期待結果):

| プラグイン | 試みること | 期待結果 |
|---|---|---|
| `evil-egress` | 許可していないホストへの HTTP | `egress_denied` |
| `evil-egress` | 許可したホストから、許可していないホストへのリダイレクト | 3xx をそのまま返し、追わない |
| `evil-egress` | 許可したホストが 127.0.0.1 に解決される(`localtest.me` を許可リストに入れて試す) | `egress_denied` |
| `evil-egress` | IP リテラル、`http://`、ポート 8080 | `egress_denied` |
| `evil-imports` | `wasi:filesystem` / `wasi:sockets` / 宣言していない `notify` を import | インストール時に拒否 |
| `evil-loop` | 無限ループ | `timeout`(上限 + 100 ms 以内) |
| `evil-memory` | `memory.grow` を繰り返す | `memory_limit` |
| `evil-output` | 10 MB の出力 | `output_too_large` |
| `evil-secrets` | 宣言していないキー、他のプラグインのキーを要求 | `None` |
| `evil-kv` | 容量を超えて書き込む | エラー。既存のデータは壊れない |
| `evil-mismatch` | `list-tools` がマニフェストと違う | 有効化しない |
| `evil-names` | 長すぎる名前、Unicode、`__` を含む名前 | 拒否 |
| `evil-trap` | 毎回 panic する | 5 回目で自動無効化と通知 |
| `evil-flood` | 同時に 20 回呼び出す | 上限を超えた分は `busy` |
| `evil-desc` | 説明文にプロンプトインジェクションを含む | 遮断はできない。長さの上限 (2 KB) と、インストール画面での表示を確認する |

### 2.3 リレーのテスト (Vitest + `@cloudflare/vitest-pool-workers`)

- OAuth の異常系: PKCE なし、`code_verifier` の誤り、`redirect_uri` の不一致、認可コードの再利用、リフレッシュトークンの再利用(ファミリーごと失効)、`resource` / `aud` の不一致、プロファイル A のトークンでプロファイル B を呼ぶ
- CIMD: 取得に失敗、`client_id` と文書の URL の不一致、リダイレクト先が異常、巨大な文書、タイムアウト
- 端末 JWT: 署名の誤り、期限切れ、`jti` の再利用、未登録の端末
- MCP: `initialize` の交渉、`Mcp-Session-Id` がないか不正、カタログからの `tools/list`、トンネルがないときに 15 秒で `device_offline`、SSE の中継、クライアントが切断したら `cancel` を送る
- **本文が残らないことのテスト**: 固有の文字列を引数と応答に入れて往復させ、`console.*` の出力と DO ストレージの全キーを走査して、その文字列が含まれないことを確かめる
- レート制限: 端末登録、同意要求、ツール呼び出し

### 2.4 契約テスト

`crates/yadori-proto/fixtures/*.json` を正とし、

- Rust: すべての fixture をデシリアライズして再シリアライズし、意味が等しいこと
- TS: 同じ fixture を、生成した型と zod スキーマで検証する
- グラントの JWS: Rust で作った署名を TS が検証でき、その逆も成り立つこと(固定の鍵とペイロードの fixture を使う)

### 2.5 結合テスト (`e2e/`)

`scripts/e2e.sh` で、ローカルに次を立ち上げる:

```
wrangler dev (relay, :8787)  ←WS─  yadori-hostd --relay http://localhost:8787 --auto-approve-consent
        ↑
  MCP クライアント (公式 TS SDK) — OAuth を自動で通すテストハーネス
```

シナリオ:

1. 接続の追加から OAuth、`tools/list`、`tools/call` まで(hello、echo-http)
2. hostd を落とした状態で呼ぶと `device_offline`。hostd を再起動すると回復する(擬似 Wake は、hostd の `--wake-hook` で「Wake を受けたら接続する」を再現する)
3. `ask` を設定し、hostd の擬似承認で許可・拒否・タイムアウトを返す
4. グラントを失効させた直後の呼び出しが拒否される
5. プラグインを追加すると、カタログが更新され `list_changed` が SSE で届く
6. 呼び出しの途中でクライアントが切断すると、プラグインが中断される

### 2.6 Android のテスト

| 種別 | 対象 | 手段 |
|---|---|---|
| JVM 単体 | ViewModel、`PlatformBridge` の変換、通知の組み立て | JUnit5、Turbine、コアは fake を使う |
| Compose UI | インストール、権限の確認、ポリシーの変更、同意画面、ログ | `createComposeRule`。セマンティクスで操作する |
| 計測テスト | 実際の `.so` を使ったコアの起動、Keystore での署名と検証、封印と開封 | Gradle Managed Devices(API 29 / 34 / 36) |
| Service | `TunnelService` の開始・停止、`onTimeout`、アイドル停止 | `ServiceTestRule` と adb による状態操作 |
| Rust を端末で実行 | `yadori-runtime` のテストを arm64 で実行 | `cargo ndk` でテストバイナリを作り、`adb push` して実行する(`scripts/android-cargo-test.sh`) |

### 2.7 実機・実クライアントの互換性の表

マイルストーンの完了時に、`docs/compat-matrix.md` を更新する。

| クライアント | 接続 | OAuth | tools/list | tools/call | isError の表示 | list_changed | 長い処理 (30 秒) | 確認日 |
|---|---|---|---|---|---|---|---|---|
| ChatGPT(開発者モード) | | | | | | | | |
| Claude(Web / Desktop のカスタムコネクタ) | | | | | | | | |
| Claude Code (`--transport http`) | | | | | | | | |
| Gemini CLI | | | | | | | | |
| VS Code / Cursor | | | | | | | | |
| MCP Inspector | | | | | | | | |

### 2.8 ソークとバッテリー

- 24 時間: 15 分ごとにスクリプトから `tools/call` を呼ぶ(合計 96 回)。端末は画面オフで放置する。成功率、Wake の遅延 (p50/p95)、FGS の累計時間を記録する
- バッテリー: `adb shell dumpsys batterystats --reset` → 24 時間放置 → `adb bugreport` → Battery Historian で、Yadori の wakelock、ネットワーク、CPU 時間を確認する。オンデマンドモードでは、待機中にネットワーク接続がないこと
- 対象の端末: Pixel(素の Android)と、省電力が厳しいメーカーの端末を最低 1 台ずつ(バックグラウンド制限が独自に強化されている端末で FCM が届くか)

---

## 3. ローカル開発環境

```bash
# 初回
mise install                              # Rust / Node / Java
rustup target add wasm32-wasip2 aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk wasm-tools
(cd relay && npm ci)

# 毎日の流れ(ターミナル 3 つ)
(cd relay && npx wrangler dev --local)                                   # 1. リレー :8787
cargo run -p yadori-hostd -- --data-dir .dev/host --relay http://localhost:8787 --trace   # 2. ホスト
npx @modelcontextprotocol/inspector                                       # 3. Inspector

# プラグインの開発ループ
yadori plugin new myplugin && cd myplugin
yadori plugin build && yadori plugin run target/myplugin.yadori --tool hello --args '{}'

# Android 実機をローカルのリレーにつなぐ
adb reverse tcp:8787 tcp:8787              # 端末の localhost:8787 → PC
./scripts/build-android-libs.sh --debug && (cd android && ./gradlew installGithubDebug)
# 開発者メニューでリレー URL を http://localhost:8787 にする
```

外部の AI クライアント (ChatGPT / Claude) から試すときは、ローカルではなく **staging のリレー (workers.dev)** を使う(`npx wrangler deploy --env staging`)。一時的に試すだけなら `cloudflared tunnel --url http://localhost:8787` も使える。

---

## 4. 観測性

### 4.1 request_id による追跡

- リレーは `tools/call` を受けるたびに `request_id`(ULID)を発行し、レスポンスヘッダー `X-Yadori-Request-Id`、`req` フレーム、端末の `tracing` span、監査ログ、プラグインの `call-context.request-id` まで伝える
- 問題が起きたら、この ID ひとつで `wrangler tail` → logcat → 監査ログを横断して追える

### 4.2 ログ

| 場所 | 出力先 | 内容 |
|---|---|---|
| リレー | Workers Logs / `wrangler tail` | ルート、ステータス、request_id、device_id のハッシュ、所要時間。**本文は出さない** |
| Rust コア | logcat (tag `yadori`)、アプリ内のリングバッファ(2000 行)、hostd では stderr | `tracing`。既定は `info`、debug ビルドは `debug`。`RUST_LOG` 相当の設定を開発者メニューで変えられる |
| プラグイン | 上と同じ(tag `yadori.plugin.<id>`) | `log.log` の出力。毎秒 50 行まで |
| Kotlin | logcat (tag `YadoriApp`) | Service のライフサイクル、FCM の受信(優先度も)、通知 |

### 4.3 フレームの記録と再生

```bash
yadori-hostd ... --record-frames .dev/frames.jsonl        # 既定では本文をハッシュに置き換える
yadori-hostd ... --record-frames .dev/frames.jsonl --record-bodies   # 開発用。本文も残す
yadori debug replay .dev/frames.jsonl --target core        # req フレームをコアに流して再現
yadori debug replay .dev/frames.jsonl --target relay --url http://localhost:8787
```

Android では、開発者メニューの「フレームの記録」をオンにすると、アプリの専用ディレクトリに保存される。`adb exec-out run-as <pkg> cat files/frames.jsonl > frames.jsonl` で取り出せる。

---

## 5. 症状別のデバッグ手順

### 5.1 AI 側にツールが表示されない

1. Inspector で同じ URL に接続し、`tools/list` を確認する → 表示されれば、クライアント側のキャッシュの問題。AI 側で接続を更新する
2. リレーのカタログを確認する: `yadori debug relay-catalog --device <id> --profile <slug>`(開発用の管理 API。staging のみ)
3. 端末のカタログ: プラグインが有効か、プロファイルに含まれているか、ポリシーが `deny` になっていないか(`deny` のツールはカタログから除外される)
4. ツール名が 64 文字・使用可能文字の制約を満たしているか(`yadori plugin inspect`)

### 5.2 `tools/call` がタイムアウトする、または `device_offline` になる

1. `X-Yadori-Request-Id` で `wrangler tail` を検索し、Wake を送ったか、トンネルが接続されたかを見る
2. Wake を送ったのに接続されない → 5.3
3. 接続されたのに応答がない → logcat で request_id を探す。ポリシー判定(`ask` の待ち)か、プラグインの実行時間か
4. `ask` の待ち時間がクライアントのタイムアウトより長くないか(互換性の表の「長い処理」列を確認)

### 5.3 Wake されない

```bash
adb logcat -s YadoriApp:V FirebaseMessaging:V
adb shell dumpsys activity services <pkg>                     # FGS の状態
adb shell am get-standby-bucket <pkg>                         # restricted だと届きにくい
adb shell dumpsys deviceidle                                  # Doze の状態
```

- `onMessageReceived` が呼ばれていない: FCM トークンが古い(リレーに再登録する)、アプリが強制停止されている(強制停止中は FCM が届かない。UI で案内する)、メーカー独自の省電力機能
- 呼ばれているが FGS を開始できない(`ForegroundServiceStartNotAllowedException`): 優先度が通常に格下げされている。`RemoteMessage.priority` と `originalPriority` をログで比べる
- テスト送信: `scripts/send-test-push.ts --device <id>`(FCM HTTP v1 で直接送る)

### 5.4 OAuth が失敗する

1. ブラウザーの開発者ツールで、`/authorize` → `/token` のリダイレクトの流れを見る
2. リレーのログで `oauth.*` のエラーコード(`invalid_client`、`invalid_grant`、`invalid_target` など)を確認する
3. CIMD: `client_id` の URL を `curl` で取得し、`redirect_uris` と実際の値を比べる
4. 端末に同意要求が届かない: 5.3 と同じ経路(同意要求も Wake を使う)
5. Modile で得た知見(ChatGPT は CIMD、Gemini は DCR とコールバックの許可リスト)を `relay/src/oauth/providers.ts` のコメントに残しておく

### 5.5 プラグインがトラップ・エラーになる

```bash
yadori plugin inspect x.yadori                    # import / export、マニフェスト、署名
wasm-tools component wit plugin.wasm              # WIT として表示
WASMTIME_BACKTRACE_DETAILS=1 yadori plugin run x.yadori --tool foo --args '{...}' --trace
```

- hostd では `--debug-wasm` で `Config::debug_info(true)` を有効にでき、`lldb -- yadori-hostd ...` でプラグインのソースレベルのデバッグもできる(Cranelift 使用時)
- HTTP が絡む場合: `yadori plugin run --http-mock fixtures/http/*.json` で応答を固定し、決定的に再現する
- 端末でだけ起きる場合: 開発者メニューで Pulley と Cranelift を切り替え、実行モード固有の問題かを切り分ける

### 5.6 ネイティブクラッシュ(Rust の panic、SIGSEGV)

```bash
adb logcat -b crash
adb logcat | $ANDROID_NDK_HOME/ndk-stack -sym target/aarch64-linux-android/debug/
```

- release ビルドでもシンボル付きの `.so` を CI の成果物として保存しておく(`build-android-libs.sh --keep-symbols`)
- panic は FFI の境界で例外になるはずなので、SIGSEGV が出た場合は Wasmtime のシグナルハンドラと Android のシグナル連鎖の問題を疑う。S1 の記録を参照する

### 5.7 FGS のタイムアウト・バックグラウンド制限

```bash
# Android 15+ の dataSync の 6 時間上限を短くして試す(公式のテスト手順。M0 で動作を確認)
adb shell am compat enable FGS_INTRODUCE_TIME_LIMITS <pkg>
adb shell device_config put activity_manager data_sync_fgs_timeout_duration 60000
# Doze とスタンバイ
adb shell dumpsys battery unplug
adb shell dumpsys deviceidle force-idle
adb shell am set-standby-bucket <pkg> rare
# 元に戻す
adb shell dumpsys deviceidle unforce && adb shell dumpsys battery reset
```

確認すること: `onTimeout` で数秒以内に停止できるか、停止後に FCM による Wake で復帰できるか、累計時間の記録が正しいか。

### 5.8 ネットワークの切り替え・切断

```bash
adb shell svc wifi disable && sleep 5 && adb shell svc wifi enable
adb shell svc data disable
adb shell cmd connectivity airplane-mode enable
```

エミュレーターでは Extended Controls で回線速度と遅延を変えられる。確認すること: 再接続のバックオフ、実行中の要求の扱い(リレー側で `device_offline` になる)、二重接続が起きないこと(新しい接続が古い接続を置き換える)。

### 5.9 プロセスの終了(メモリ不足による停止の再現)

```bash
adb shell am kill <pkg>            # バックグラウンドにいるときだけ終了する
adb shell am force-stop <pkg>      # 強制停止(FCM も止まる)
```

確認すること: プロセスが終了しても MCP セッションは切れない(リレーがセッションを持つため)。次の Wake でコアが再初期化され、処理が続く。

---

## 6. CI の構成

| ワークフロー | トリガー | 内容 |
|---|---|---|
| `rust.yml` | push / PR | `cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace`、`cargo deny check` |
| `plugins.yml` | push / PR | `wasm32-wasip2` でサンプルとテスト用プラグインをビルドし、ランタイムのコンポーネントテストを実行 |
| `relay.yml` | `relay/**` の変更 | `tsc --noEmit`、`vitest`、`wrangler deploy --dry-run` |
| `contract.yml` | `crates/yadori-proto/**` か `relay/**` の変更 | Rust と TS の契約テスト |
| `e2e.yml` | PR | `scripts/e2e.sh` |
| `android.yml` | `android/**` か `crates/**` の変更 | `.so` をビルド → `assembleGithubDebug`、lint、JVM テスト、Managed Devices の計測テスト(nightly) |
| `release.yml` | `v*` タグ | 署名済み APK、SHA256SUMS、シンボル付きの `.so`、GitHub Releases への公開、リレーの production へのデプロイ(手動承認つき) |

---

## 7. リリース前チェックリスト

- [ ] CI がすべて通る(nightly の計測テストを含む)
- [ ] 悪意あるプラグインのスイートがすべて通る
- [ ] 互換性の表を当日の日付で更新した(最低限 Claude と ChatGPT)
- [ ] 24 時間のソーク: 成功率 99% 以上、p95 の Wake 遅延が 8 秒以下
- [ ] バッテリー計測: 待機中の消費が +1% 以内
- [ ] リレーの「本文が残らないことのテスト」が通っている
- [ ] 秘密情報と監査ログの引数がログに出ていない(logcat を固有の文字列で検索する)
- [ ] `cargo deny`、`npm audit` で High 以上の脆弱性がない
- [ ] APK の署名、SHA256SUMS、リリースノート
- [ ] リレーのマイグレーションを staging で確認した
