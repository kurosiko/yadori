# ADR-0006 Android の実行方式、FGS 種別、Wake 期限

- 状態は一部確定（実行方式 Cranelift・オンデマンド FGS `dataSync`・Wake 期限 15 秒は S1/S2 実測により確定。呼び出しタイムアウトの最終調整のみ `D-M0-S3-1` 待ち）。
- 2026-12-23
- 関連する設計は [計画書](../01-implementation-plan.md) §1.3、§7.3、§7.7、§7.11、§8 と D1、D3。

## 実行方式

既定は Cranelift とし、Pulley を切り替え先に残す。Android 14〜16 の Pixel 9 実機で両方式とも全 30 試行に成功した。初回呼び出しの中央値は全 OS で Cranelift が短く、コンパイル中央値も 3 OS 中 2 OS で短かった。[S1](../spikes/S1.md) の x86_64 エミュレーターでは Android 14〜16 のすべてで両方式が動作し、初回呼び出し時間の中央値は各 OS で Cranelift が短かった。一方、コンパイル時間は OS によって順位が変わった。hello のみでは実用プラグインの初回応答への影響は判断できない。

Android 17 の Pixel 6 Pro 実機では両方式とも 10 回すべて成功し、コンパイル中央値は Pulley、呼び出し中央値は Cranelift が短かった。16 KiB ページでの動作は今回の Pixel 9 の結果からは判断できない。arm64-v8a の検証 APK はネイティブ限定で 11,540,884 バイト、Pulley 向けコード生成を追加すると 13,474,660 バイトで、MVP 全体の 40 MB 目標は引き続き別途評価する。

## フォアグラウンドサービス

既定のオンデマンド接続は `dataSync` に確定する。[S2](../spikes/S2.md) で短縮した上限に達した際の停止を確認し、Android 15・16 エミュレーターおよび Android 17 の Pixel 6 Pro 実機（本番 `TunnelService` の `github` オンデマンド `12,004 ms`・`play` 常駐モード `12,007 ms`）で安全停止・累計記録・日次フォールバックを検証した。さらに `D-M0-S2-2` として上限到達 1.09 秒後に到着した実高優先度 FCM 受信時にも Android 17 の昇格拒否を `foreground promotion denied; stopping cleanly` で処理し、PID を落とさずリレー側へ `device_offline`（`16,088 ms`）が返ることを確認した。起動要求と昇格の両方で拒否を扱い、自動再試行を繰り返さず、利用者にアプリの再表示を案内する設計を採用する。

任意の常駐モードは GitHub 版の `specialUse` と Play 版の `dataSync`（`onTimeout` 時に当日中オンデマンドへフォールバック）を維持する。

## Wake と呼び出しの期限

Wake は計画書の 15 秒を確定値とする。[S2](../spikes/S2.md) の強制 Doze 下 50 回実配信本計測（Pixel 6 Pro、Android 17）では **50/50 成功・タイムアウト 0・降格 0** であり、`connected_ms` は min `497` / p50 `787` / p95 `1014` / max `1061 ms`、`first_response_ms`（固定 `ping`/`pong`）は min `588` / p50 `870` / p95 `1127` / max `1177 ms` だった。本番アプリ × `yadori-relay-staging` の実 FCM Wake（`hello__greet` WASM 実行含む）でも基準 **`1,948 ms`**・30 分待機後 **`2,771 ms`** と §1.3 目標（p50 4 秒 / p95 8 秒以下）を満たした。

[S3](../spikes/S3.md) では Claude Code が 90 秒の遅延に耐え、Inspector が約 60 秒で期限を迎えた。Wake に 15 秒近く、ask の承認待ちに 45 秒を使うと、Inspector では実行と返信の時間がほぼ残らない。承認待ちの上限を、呼び出しの残り時間から実行と返信の予備時間を引いた値と 45 秒の短い方にする案を評価する。ChatGPT と Claude 実画面での最終調整は `D-M0-S3-1` 完了後に行う。
