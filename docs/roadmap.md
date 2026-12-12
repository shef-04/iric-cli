# ロードマップと OSS コントリビューション計画

本プロジェクトは、個人用 CLI の整備にとどまらず、本家 `i-RIC` コミュニティへの還元（OSS 貢献）も見据えて段階的に進めます。

---

## 全体ロードマップ

### Phase 1: Rust 単一バイナリ CLI 基盤と E2E 検証（達成）
- [x] `iriclib_v4` / `prepost-gui` / ローカル SDK 構造の調査
- [x] Rust による `iriclib.dll` / `hdf5.dll` 直接 FFI 実装（Python 依存ゼロの単一 `iric-cli.exe`）
- [x] 全サブコマンド実装 (`doctor`, `solvers`, `inspect`, `init-case`, `cond-get`, `cond-set`, `run`, `estimate`, `result`)
- [x] Python ソルバー実行時のインタープリタ自動検出・`--python` / `IRIC_PYTHON` 指定対応
- [x] `Nays2DH`（ネイティブ）および `NaysMini`（Python）の E2E 実機検証完了
- [x] GitHub Actions による `v0.1.0` ポータブル版 ZIP・スキル ZIP 自動リリースワークフロー構築

### Phase 2: 本家 `i-RIC/iriclib_v4` へのバグ修正・wheel 化・ドキュメント貢献検討
- [ ] `iriclib_solution.cpp` の `cg_iRIC_Read_Sol_*` における `biterData()` ヌルポインタチェック漏れ修正（`IRIC_MODE_READ` で解が無い CGNS を読むとアクセス違反が起きるバグを調査中に確認）
- [ ] `iriclib_v4/python_binding` を `pyproject.toml`（`scikit-build-core` 等）で標準 wheel 化する提案・PoC 検証
- [ ] 本家リポジトリへ事前相談の Issue を起票し、方針合意の上で PR を作成

### Phase 3: `iric-cli` の実務機能拡充
- [ ] `.ipro` プロジェクトファイルの展開・再梱包サポート
- [ ] 計算条件・境界条件・格子属性（河床高など）の一括 JSON/CSV インポート・エクスポート
- [ ] 複数ケースのパラメータスイープ・並列バッチ実行機能
- [ ] `run` 実行中のリアルタイム進捗・残時間 (ETA) 表示
- [ ] Rust ユニットテスト／統合テスト（`cargo test`）と CI 整備

### Phase 4: `iric-skills`（AI エージェント連携・初期構築済み）
- [x] `iric-cli` の `--json` 出力とコマンド体系をベースにしたエージェント向けスキル定義（[skills/iric-cli/SKILL.md](../skills/iric-cli/SKILL.md)）の作成
- [ ] 条件変更 → 時間見積もり → ヘッドレス実行 → 結果検証を自律ループで回す本格ワークフローの確立

---

## 本家 iRIC OSS へコントリビュートする際の作法メモ

調査時に確認した `i-RIC` リポジトリ群の運用特性を踏まえ、本家へ提案・PR を出す際は以下を徹底します。

1. **アクティブなリポジトリ・ブランチを確認する**
   * `i-RIC/iriclib`（2021年で更新停止）ではなく **`i-RIC/iriclib_v4`** の **`develop_v4`** ブランチが v4 開発の本流。
   * `i-RIC/prepost-gui` も **`develop_v4`** が最新ブランチ。
2. **大きな変更前に Issue で方針確認する**
   * 配布基盤やビルド定義（AppVeyor / GitHub Actions / `iricdev` / `online_update`）に絡む変更は影響範囲が広いため、手元 PoC の結果を添えて先に Issue で相談する。
3. **最小差分の PR とローカル検証**
   * `CONTRIBUTING.md` 等の明文化ファイルはないため、既存コードのスタイルに合わせ、ローカルビルドとテスト結果（可能なら CI 通過）を確認したうえで 1 PR = 1 目的で提出する。
