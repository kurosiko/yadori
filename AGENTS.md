# AGENTS.md — 実装担当エージェント向けの指示

このリポジトリで作業する AI エージェントと人は、次に従うこと。

## 最初に読むもの

1. [docs/01-implementation-plan.md](docs/01-implementation-plan.md): 実装の正。設計・受け入れ条件・用語はここに従う
2. [docs/03-git-workflow.md](docs/03-git-workflow.md): ブランチとコミットの規約
3. [docs/02-testing-and-debugging.md](docs/02-testing-and-debugging.md): テストの書き方とデバッグ手順
4. [docs/00-concept-review.md](docs/00-concept-review.md): なぜこの設計なのか(決定事項 D1〜D9)

## 守ること

- **今どのマイルストーンか確認してから**作業する。担当のマイルストーンブランチから `task/m<N>-<topic>` を切り、`main` や `develop` に直接コミットしない
- 計画書と違う設計にしたいときは、実装する前に `docs/adr/` に ADR を書いて提案する。黙って変えない
- 次のものを変えるときは、破壊的変更として扱う: WIT (`wit/`)、リレープロトコル (`yadori-proto`)、マニフェストのスキーマ、DB スキーマ、UniFFI の公開 API
- **セキュリティの不変条件**(どれか 1 つでも破る変更は入れない):
  - ポリシーは拒否が優先される。書き込み系のツールの既定は `ask` 以上
  - プラグインに渡す能力は、マニフェストの宣言・ユーザーの承認・Linker への登録の 3 つが揃ったものだけ
  - リレーは要求と応答の本文を保存せず、ログにも出さない
  - 端末は転送されたすべての要求で、グラントの署名と失効を検証する
  - 秘密情報を平文で保存しない。ログにも出さない
- テストを先に、または同時に書く。バグ修正では、まず再現テストを書く
- コミットは Conventional Commits。本文に、計画書の該当する節 (`Refs: §7.4`) を書く

## よく使うコマンド(M0 で整備する予定)

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
(cd relay && npm test)
./scripts/e2e.sh
./scripts/build-android-libs.sh --debug && (cd android && ./gradlew testGithubDebugUnitTest)
```
