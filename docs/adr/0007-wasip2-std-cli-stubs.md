# ADR-0007: Rust `wasm32-wasip2` プラグイン向け `wasi:cli/*` 空スタブの許可

- 状態: 承認（2026-12-23）
- 日付: 2026-12-23
- 関連: [計画書](../01-implementation-plan.md) §7.2、§7.3、[ADR-0001](0001-wasm.md)

## 背景

[計画書 §7.2](../01-implementation-plan.md#72-wit-インターフェース草案-v010) は「WASI のファイルシステム・ソケット・環境変数・CLI はリンクしない。import していれば拒否する」としている。

一方、M1 Wave 2 で最小プラグイン `plugins/hello` を Rust (`wasm32-wasip2`, `std`) でビルドし、Wasmtime の `Component::component_type().imports()` で実際の import を検査したところ、コード内で環境変数や CLI を一切参照していないにもかかわらず、Rust 標準ライブラリの panic ハンドラー（`RUST_BACKTRACE` の確認、stderr 出力、終了処理）から以下が必ず生成されることを確認した。

- `wasi:cli/environment@0.2.12`
- `wasi:cli/stdin@0.2.12`, `wasi:cli/stdout@0.2.12`, `wasi:cli/stderr@0.2.12`
- `wasi:cli/exit@0.2.12`
- `wasi:cli/terminal-{input,output,stdin,stdout,stderr}@0.2.12`

また `wasmtime-wasi` 52.0.1 / `wasmtime-wasi-http` 52.0.1 の WASI 0.2.x WIT は `@0.2.12` を採用している。`wasi:filesystem/*` と `wasi:sockets/*` は生成されなかった。また `world plugin` 上の未使用 import（`wasi:http/outgoing-handler`, `yadori:plugin/{notify,kv,secrets,config,log,progress}`, `wasi:random/random`）はリンク時に除去された。

## 決定

1. `wasi:cli/{environment,stdin,stdout,stderr,exit,terminal-input,terminal-output,terminal-stdin,terminal-stdout,terminal-stderr}@0.2.*` に限り、静的検査で許可し、Linker には **ホスト資源を一切継承しない空・無害の `WasiCtx`** を登録する。
   - 環境変数・引数は空（`inherit_env` / `inherit_args` を呼ばない）
   - 標準入力は空（EOF）、標準出力・標準エラーは破棄（`sink`）
   - `terminal-*` は常に `None`
   - `exit` はゲスト呼び出しのみをトラップ/エラー終了させ、ホストプロセスを終了させない
2. `wasi:filesystem/*` および `wasi:sockets/*` は引き続き **静的検査で無条件に拒否し、Linker にも登録しない**。
3. 任意能力（`wasi:http/*`, `yadori:plugin/notify`, `yadori:plugin/kv`）は、マニフェスト宣言・ユーザー承認・Linker 登録の 3 点すべてが揃ったときのみ許可する。
4. `wit/yadori-plugin/plugin.wit` の WASI 0.2.x import は `wasmtime-wasi` 52.0.1 に合わせて `@0.2.12` とし、静的検査は `@0.2.*` のパッチ互換範囲を受け入れる。

## 検討した選択肢

| 選択肢 | 利点 | 欠点 |
|---|---|---|
| A: `wasi:cli/*` のみ空・非継承スタブで許可（採用） | 通常の Rust (`std` + `serde` + `modile`) でそのままプラグイン開発できる。ホストの環境変数・標準入出力は一切漏れない | 計画書 §7.2 の文言を本 ADR で部分的に上書きする必要がある |
| B: `no_std` または `wasm32-unknown-unknown` + 手動コンポーネント化を必須化 | `wasi:cli/*` import をゼロにできる | プラグイン作者の負担が大きく、`serde` や既存クレート（`modile` の `moodle-api` 等）の移植性が著しく低下する |

## 結果

- 通常の Rust プラグインを `wasm32-wasip2` でそのままビルド・実行できる。
- `crates/yadori-runtime` のテストで、ゲストから `std::env::vars()` を呼んでもホストの環境変数が 0 件であること、および `wasi:filesystem/*` / `wasi:sockets/*` が静的検査で拒否されることを継続的に検証する。
