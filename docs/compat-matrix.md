# MCP クライアント互換性

2026-12-23 時点（M6 更新）。上段は S3 固定ツールおよび M2〜M5 の自動 E2E 検証結果に基づく。内蔵 OAuth 欄はクライアントが認可を開始してコードを交換できたかを示す。エラー・遅延の試験では別途発行したトークンも使用した。詳細は [S3 検証記録](spikes/S3.md)、[M2 検証記録](verification/m2.md)、[保留項目](verification/deferred.md) を参照。

| クライアント | 接続 | 内蔵 OAuth | tools/list | tools/call | isError の表示 | list_changed | 30 秒遅延 | 確認日 |
|---|---|---|---|---|---|---|---|---|
| ChatGPT 開発者モード | 一部確認（`yadori-relay-staging`＋Pixel 6 Pro 成功。S3 遅延・全体は `D-M0-S3-1`） | CIMD＋`private_key_jwt` 成功 | 成功（24 ツール認識） | 成功（`hello__greet`、`modile` 実呼び出し・`ask` 承認） | 未確認（`D-M0-S3-1`） | 未確認 | 未確認（`D-M0-S3-1`） | 2026-12-24 |
| Claude Web / Desktop | 未確認（`D-M0-S3-1` / `D-M2-STAGING-1`） | — | — | — | — | — | — | — |
| Claude Code 2.1.355 | 両 URL 成功 | CIMD 許可成功 | 成功 | 成功 | tool_result の is_error を確認 | 未確認 | 成功 | 2026-12-23 |
| Gemini CLI | 未確認 | — | — | — | — | — | — | — |
| VS Code / Cursor | 未確認 | — | — | — | — | — | — | — |
| MCP Inspector CLI 2.20.0 | 両 URL 成功 | DCR 許可・拒否成功 | 成功 | 成功 | JSON 表示、失敗終了 | 未確認 | 成功 | 2026-12-23 |
| TypeScript SDK 2.6.0 | 両 URL 成功 | M2 `e2e/run.mjs` で自動 OAuth・PKCE・失効検証成功 | 成功 | 成功 | true を受信 | M2 E2E で SSE `list_changed` 成功 | 成功 | 2026-12-23 |

Claude Code はローカルでモデルの指示を模擬し、実際の CLI で MCP を実行した。60・90 秒の遅延も成功。Inspector は同じ遅延で約 60 秒後に期限超過。実クライアント画面での未確認項目は完了扱いとせず [deferred.md](verification/deferred.md) に保持する。
