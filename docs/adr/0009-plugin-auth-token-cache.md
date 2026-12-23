# ADR-0009: プラグインの暗号化トークン書き戻しと汎用認証フォールバック

- 状態: 提案（Draft・所有者の承認待ち）
- 日付: 2026-12-23
- 関連: [計画書](../01-implementation-plan.md) §7.1、§7.2、§7.13、[ADR-0008](0008-modile-plugin-self-contained.md)、`F-36`（`host-auth`）

## 背景

Yadori のホスト側 `secrets` ストアはすでに `Platform::seal` / `open`（Android では Keystore の AES-256-GCM / StrongBox バック鍵）で暗号化して保存されており、平文では保存されない。

一方、現在の WIT（`wit/yadori-plugin/plugin.wit`）ではプラグインに対する `secrets` インターフェースは読み取り専用（`get(key)` のみ）であり、以下の制約がある。

1. `moodle_token` 等のアクセストークンが失効した際、プラグインが `username` / `password` で再取得した新しいトークンをホストの暗号化領域へ書き戻せない（プラグイン KV は非暗号化 BLOB であるためトークン保存を禁止している）。
2. その結果、呼び出しごとに `login/token.php` 等を叩く必要が生じる。

## 決定・提案（2 段階）

### フェーズ 1（今回実装済み・破壊的変更なし）

- `yadori-plugin-sdk::auth` モジュール（`AuthFailureKind`、`TokenCredentials`、`call_with_token_recovery`、`redact_secrets`）を追加する。
- どのプラグインも `manifest.secrets` に宣言済みの暗号化シークレット（トークン＋再ログイン用資格情報）を使い、次のルールで安全にフォールバック＆ 1 回リトライできる。
  - 読み取り系ツール（`read_only == true`）: `TokenRejected` / `PreDispatchTokenRejected` 時に 1 回だけ再ログイン・リトライ
  - 変更・提出系ツール（`read_only == false`）: `PreDispatchTokenRejected`（実行前の認証層拒否）時のみ 1 回だけ再ログイン・リトライし、業務エラーでの二重送信を防止
  - 再取得トークンが空または旧トークンと同一なら再呼び出ししない
  - 再取得したトークンは WASM 線形メモリ内でのみ保持し、プラグイン KV には保存しない
- `plugins/modile` を `yadori_plugin_sdk::auth` 経由に統一する。

### フェーズ 2（提案・破壊的変更のため未実装・承認待ち）

WIT およびマニフェストスキーマを拡張し、プラグインから「更新可能なトークン用キー」だけに限ってホストの暗号化領域へ書き戻せるようにする。

- **案 A（最小拡張）**: `manifest.secrets[]` に任意の `"writable": true`（既定 `false`）を追加し、WIT `secrets` に `set: func(key: string, value: string) -> result<_, string>` を追加する。
  - ホストは `manifest.secrets` で宣言かつ `writable: true` のキーへの書き込みのみ許可する（パスワード等のユーザー入力シークレットの上書き・他プラグインのキーへのアクセス・サイズ超過を拒否）。
  - 保存時は既存の `Platform::seal` で暗号化し、UI・監査ログには値を出さない。
- **案 B（専用インターフェース）**: `wit/yadori-plugin` に `auth-cache` インターフェースを新設し、将来の `F-36`（`host-auth` Custom Tabs SSO）と統合してアクセストークン・有効期限・リフレッシュをホスト側が一元管理する。

## セキュリティ不変条件との整合

- 秘密情報を平文で保存しない・ログに出さない（フェーズ 1・2 とも維持）
- プラグインに渡す能力は、マニフェストの宣言・ユーザーの承認・Linker への登録の 3 つが揃ったものだけ（フェーズ 2 でも `writable: true` 宣言とホスト検査を必須化）
- 書き込み系ツールでの二重送信防止（`PreDispatchTokenRejected` のみリトライ）

## 影響範囲（フェーズ 2 採用時）

- `wit/yadori-plugin/plugin.wit`（破壊的変更）
- `yadori-manifest` スキーマ（`writable` 属性追加）
- `yadori-runtime`（ホストコールバック追加）
- `yadori-core` / `yadori-store`（任意でキャッシュ有効期限管理）
- 既存の `docs/01-implementation-plan.md` §7.2・§7.13 の更新

所有者の承認後に、案 A または案 B で別ブランチ・別 PR として実装する。
