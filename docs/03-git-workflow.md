# Git 運用

## 1. ブランチ構成

```mermaid
gitGraph
  commit id: "docs: 計画書"
  branch develop
  checkout develop
  branch feat/m0-foundation
  checkout feat/m0-foundation
  branch task/m0-ci
  commit id: "ci: workflows"
  checkout feat/m0-foundation
  merge task/m0-ci
  commit id: "docs: spike 結果と ADR"
  checkout develop
  merge feat/m0-foundation
  branch feat/m1-core-runtime
  commit id: "feat(policy): ..."
  checkout develop
  merge feat/m1-core-runtime
  checkout main
  merge develop tag: "v0.1.0-beta.1"
```

| ブランチ | 役割 | 分岐元 → マージ先 | マージ方法 |
|---|---|---|---|
| `main` | リリース済みの状態。タグはここに打つ | — | `develop` または `hotfix/*` から merge commit |
| `develop` | 統合ブランチ。常にビルドとテストが通る | `main` | マイルストーンから merge commit (`--no-ff`) |
| `feat/m<N>-<name>` | マイルストーンのブランチ。受け入れ条件を満たしたら `develop` へ | `develop` → `develop` | merge commit (`--no-ff`) |
| `task/m<N>-<topic>` | 1 PR 分の作業(半日〜3 日) | マイルストーン → マイルストーン | squash merge |
| `spike/<topic>` | 技術検証。**マージしない**。結果は文書としてマイルストーンブランチに残す | `develop` | なし |
| `fix/<topic>` | `develop` 上のバグ修正 | `develop` → `develop` | squash merge |
| `release/v<X.Y.Z>` | リリースの準備(バージョン番号、リリースノート) | `develop` → `main` と `develop` | merge commit |
| `hotfix/<topic>` | リリース後の緊急修正 | `main` → `main` と `develop` | merge commit |

> [!NOTE]
> Git では `feat/m1-core-runtime` と `feat/m1-core-runtime/xxx` を同時に作れない(ref 名の衝突)。そのため、作業ブランチは `task/` という別の接頭辞にしている。

## 2. 作成済みのブランチ

リポジトリを作った時点で、計画書の初回コミットから次のブランチを作成してある。

| ブランチ | 対応するマイルストーン |
|---|---|
| `main` | 初回コミット(計画書) |
| `develop` | 統合ブランチ |
| `feat/m0-foundation` | M0 基盤と技術検証 |
| `spike/wasmtime-android` | M0 S1 |
| `spike/relay-wake-latency` | M0 S2 |
| `spike/client-compat` | M0 S3 |
| `feat/m1-core-runtime` | M1 コアとランタイム |
| `feat/m2-relay` | M2 リレーと OAuth |
| `feat/m3-android-shell` | M3 Android 基盤 |
| `feat/m4-permissions-ui` | M4 権限 UI |
| `feat/m5-modile-plugin` | M5 Modile 移植 |
| `feat/m6-hardening` | M6 堅牢化とベータ |

**M1 以降のブランチは、着手する時点で `develop` の最新に追従させてから使う**(作成時点ではコミットがないので fast-forward で済む):

```bash
git switch feat/m1-core-runtime
git merge --ff-only develop
```

## 3. 1 つの作業の流れ

```bash
# 1. マイルストーンブランチから作業ブランチを切る
git switch feat/m1-core-runtime && git pull --ff-only
git switch -c task/m1-policy-engine

# 2. 実装・テスト・コミット(Conventional Commits)
git commit -m "feat(policy): 拒否優先の評価順を実装"

# 3. マイルストーンブランチへ squash merge
#    リモートがある場合は PR を作る: gh pr create --base feat/m1-core-runtime
git switch feat/m1-core-runtime
git merge --squash task/m1-policy-engine && git commit
git branch -d task/m1-policy-engine

# 4. 受け入れ条件をすべて満たしたら develop へ
git switch develop && git merge --no-ff feat/m1-core-runtime
```

## 4. コミットメッセージ

[Conventional Commits](https://www.conventionalcommits.org/ja/) に従う。

```
<type>(<scope>): <要約>

<本文: 何を・なぜ>

Refs: docs/01-implementation-plan.md §7.4
```

- type: `feat` / `fix` / `refactor` / `test` / `docs` / `ci` / `build` / `chore` / `perf`
- scope: `core` / `runtime` / `policy` / `manifest` / `package` / `store` / `mcp` / `tunnel` / `proto` / `ffi` / `hostd` / `cli` / `sdk` / `wit` / `relay` / `android` / `plugin-<id>` / `docs` / `ci`
- 破壊的変更(WIT、リレープロトコル、マニフェストのスキーマ、DB スキーマ)は `!` と `BREAKING CHANGE:` を付け、ADR へのリンクを書く

## 5. マージの条件(Definition of Done)

- [ ] CI がすべて通る
- [ ] 変更したロジックにテストがある(バグ修正なら、再現テストを先に書く)
- [ ] 公開 API・プロトコル・スキーマを変えた場合は、計画書・ADR・fixture を更新した
- [ ] 秘密情報やユーザーデータをログに出していない
- [ ] マイルストーンブランチを `develop` にマージするときは、計画書のチェック欄を更新し、受け入れ条件の検証記録(コマンド・結果・日付)を `docs/verification/m<N>.md` に残した

## 6. タグとバージョン

| 対象 | 形式 | 例 |
|---|---|---|
| アプリとホスト | SemVer、`main` のタグ | `v0.1.0-beta.1` |
| WIT | パッケージのバージョン | `yadori:plugin@0.1.0` |
| リレープロトコル | フレームの `v` | `1` |
| マニフェスト | `schema_version` | `1` |
| DB | マイグレーション番号 | `0001_init.sql` |

## 7. リモート

2026-12-23 に非公開の [kurosiko/yadori](https://github.com/kurosiko/yadori) を作成した。初回に送信したのは `main`、`develop`、`feat/m0-foundation`、`task/m0-foundation`。spike はローカルで管理し、結果を基盤ブランチの文書に記録する。

`main` と `develop` は管理者にも PR と最新のベースに対する 4 件のチェック成功を必須とし、強制プッシュと削除を禁止した。必須チェック名は `m0-rust`、`m0-plugins`、`m0-relay`、`m0-android`。名前を変更するときは保護設定も更新する。

## 8. GitHub Actions と高速化運用

- **実行ランナーの切り替え**: リポジトリ変数 `M0_RUNNER` が `yadori-m0` のときは Linux x86_64 の `bwrap` 隔離・使い捨てセルフホストランナーを使用し、未設定または `ubuntu-latest` のときは GitHub ホスト型（`ubuntu-latest`）を使用する。
- **外部フォーク PR の安全性**: 公開リポジトリでは、外部フォークからの `pull_request` を常に `ubuntu-latest` に固定し、セルフホストランナーでは絶対に実行しない。
- **高速化**:
  - セルフホスト（`.dev/ci/isolate`）: `sccache`（`CARGO_INCREMENTAL=0`・UDS 分離）、`clang` + `ld.lld`（ホスト向けリンク）、Cargo / Gradle / npm の永続キャッシュ（`CARGO_BUILD_JOBS=12`）。
  - `ubuntu-latest`: `Swatinem/rust-cache@v2`、`taiki-e/install-action@v2`（`cargo-deny` / `cargo-ndk` プリビルド取得）、`gradle/actions/setup-gradle@v4`、`actions/setup-node@v4` の npm キャッシュ。
  - 共通: `Cargo.toml` の `[profile.dev] debug = "line-tables-only"`、`android/gradle.properties` の `org.gradle.caching=true` / `org.gradle.parallel=true`、`push` は `main`・`develop` のみに限定、`concurrency` による古い PR 実行のキャンセル、`develop` 向け PR では無関係な必須チェック（`m0-*`）内の重い処理を高速スキップ（`push` と `main` 向け PR は常に全実行）。

セルフホストの場合は [README の動作確認](../README.md#m0-の動作確認) にある Rust ツールチェーンとターゲット、`cargo-ndk 4.1.2`、`cargo-deny 0.22.3`、`sccache`、`clang`、`lld`、Node 24、Java 21、Android SDK と NDK、`gh` を事前に用意する。ジョブに個人のホームや認証情報を渡さない。信頼できるコミットだけを確認してから隔離した使い捨てランナーをジョブごとに用意し、実行後は登録が残っていないことを確認する。
