# S2 の Firebase 無料構成

2026-12-23 に公式資料と `spike/relay-wake-latency` の `eaa338b` を照合した。プロジェクト作成、IAM 変更、S2 Worker の公開、実配信は未実施。

## 無料で準備できる範囲

- [Firebase の料金プラン](https://firebase.google.com/docs/projects/billing/firebase-pricing-plans) では Cloud Messaging は無料。支払い情報なしで Spark を利用できる。検証専用の新規プロジェクトに Cloud Billing アカウントをリンクすると Blaze に切り替わるため、リンクしない。送信は Worker が担当するため Cloud Functions、Firestore、Storage は使わない。
- [FCM の送信上限](https://firebase.google.com/docs/cloud-messaging/throttling-and-quotas) は Android 端末 1 台につき毎分 240 件、毎時 5,000 件。S2 は各試行の間に 30 秒を置いて計 50 件送る。試験単独ではこの上限を下回る。上限内でも即時配信は保証されない。
- [Cloudflare の Durable Objects 料金](https://developers.cloudflare.com/durable-objects/platform/pricing/) では Workers Free で SQLite バックエンドを使える。S2 の wrangler.toml は new_sqlite_classes を指定済み。日次の無料枠は 100,000 リクエスト、13,000 GB 秒で、他の利用分も含めて実行前に確認する。S3 とは別の Worker を使う。

## 実機なしで準備する手順

1. [Firebase コンソール](https://console.firebase.google.com/) で専用の Spark プロジェクトを作成する。Google Analytics は任意。今回の計測には不要。利用条件への同意や組織の制限があれば所有者が確認する。
2. [Android アプリの登録](https://firebase.google.com/docs/android/setup) でパッケージ名を `io.github.kurosiko.yadori.s2` とする。S2 ブランチの applicationIdSuffix を含む。ダウンロードした `google-services.json` は同ブランチの `android/app/` にだけ置く。Git の除外対象であることを `git check-ignore android/app/google-services.json` で確認する。このファイルはサーバーの送信権限を与えない。
3. [FCM HTTP v1](https://firebase.google.com/docs/cloud-messaging/send/v1-api) を有効にし、専用サービスアカウントを用意する。必要な送信権限は [cloudmessaging.messages.create](https://cloud.google.com/iam/docs/roles-permissions/firebasecloudmessaging)。定義済みの roles/cloudmessaging.editor にはトピック管理権限も含まれる。可能なら送信権限だけのカスタムロールに限定する。プロジェクト全体の Owner や Editor は付与しない。
4. サービスアカウントの秘密鍵はダウンロードしない。[短期認証情報の作成手順](https://cloud.google.com/iam/docs/create-short-lived-credentials-direct) に従い IAM と IAM Service Account Credentials API を確認し、検証担当者に対象サービスアカウントだけの [トークン作成権限](https://cloud.google.com/iam/docs/service-account-permissions) を付与する。必要な権限は iam.serviceAccounts.getAccessToken。[IAM API は無料](https://cloud.google.com/iam/pricing)。
5. 実行時に [gcloud auth print-access-token](https://cloud.google.com/sdk/gcloud/reference/auth/print-access-token) のサービスアカウント借用機能を使う。既定の有効期間は 1 時間。S2 は全試行で応答を待ち切ると ADB の処理時間を除いて約 39 分 30 秒かかるため、測定直前に発行する。専用 Worker の公開先を確認し、短期トークンを標準入力から Worker Secret に渡す。シェルのトレースを無効化し、値を履歴、ログ、設定ファイルに残さない。

```bash
# S2 ブランチの relay/ で、公開済みの検証専用 Worker に対してのみ実行
set -euo pipefail
set +x
gcloud auth print-access-token --impersonate-service-account="$S2_SERVICE_ACCOUNT" |
  npx --no-install wrangler secret put FCM_ACCESS --name yadori-s2
```

## 端末を使う段階

[Android 版 FCM の動作条件](https://firebase.google.com/docs/cloud-messaging/android/client) を満たす Google APIs エミュレーターで接続を予備確認できる。実配信にはアプリ固有の登録トークンが要る。S2 の relay/S2.md に従い FCM_PROJECT、S2_KEY、FCM_DEVICE を設定する。FCM_PROJECT はプロジェクト ID を使う。HTTP v1 の [validate_only](https://firebase.google.com/docs/reference/fcm/rest/v1/projects.messages/send) は非配信のリクエスト検証であり、Doze の起動時間には数えない。

専用実機で通知許可と通知の表示を確認する。[高優先度の運用条件](https://firebase.google.com/docs/cloud-messaging/android/message-priority) では利用者に見える通知が伴わない配信が続くと優先度が下がり得る。検証アプリの短時間の FGS 通知が実際に表示されたか、優先度低下や昇格拒否があったかも記録する。終了後は検証用 Worker とシークレットを削除し、一時付与した IAM 権限を解除する。
