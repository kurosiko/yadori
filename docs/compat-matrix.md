# MCP クライアント互換性

2026-12-23 時点。ローカルと workers.dev の S3 固定ツールに対する結果。内蔵 OAuth 欄はクライアントが認可を開始してコードを交換できたかを示す。エラー・遅延の試験では別途発行したトークンも使用した。詳細は [S3 検証記録](spikes/S3.md) を参照。

| クライアント | 接続 | 内蔵 OAuth | tools/list | tools/call | isError の表示 | list_changed | 30 秒遅延 | 確認日 |
|---|---|---|---|---|---|---|---|---|
| ChatGPT 開発者モード | 未確認 | — | — | — | — | — | — | — |
| Claude Web / Desktop | 未確認 | — | — | — | — | — | — | — |
| Claude Code 2.1.355 | 両 URL 成功 | CIMD 許可成功 | 成功 | 成功 | tool_result の is_error を確認 | 未確認 | 成功 | 2026-12-23 |
| Gemini CLI | 未確認 | — | — | — | — | — | — | — |
| VS Code / Cursor | 未確認 | — | — | — | — | — | — | — |
| MCP Inspector CLI 2.20.0 | 両 URL 成功 | DCR 許可・拒否成功 | 成功 | 成功 | JSON 表示、失敗終了 | 未確認 | 成功 | 2026-12-23 |
| TypeScript SDK 2.6.0 | 両 URL 成功 | 未確認 | 成功 | 成功 | true を受信 | 未確認 | 成功 | 2026-12-23 |

Claude Code はローカルでモデルの指示を模擬し、実際の CLI で MCP を実行した。60・90 秒の遅延も成功。Inspector は同じ遅延で約 60 秒後に期限超過。
