# ロードマップと OSS コントリビューション計画

本プロジェクトは、個人用 CLI の整備にとどまらず、本家 `i-RIC` コミュニティへの還元（OSS 貢献）も見据えて段階的に進めます。

---

## 全体ロードマップ

### Phase 1: `uv` 接続基盤と CLI 最小構成（達成）
- [x] `iriclib_v4` / `prepost-gui` / ローカル SDK 構造の調査
- [x] `uv` ベースのプロジェクト初期化（Python 3.12）
- [x] DLL / SDK 動的ブリッジ (`doctor`, `solvers`, `inspect`, `run`) の実装
- [x] サンプル CGNS (`examples/naysmini/Case1.cgn`) 生成と `NaysMini` 実計算の E2E 検証

### Phase 2: 本家 `i-RIC/iriclib_v4` への wheel 化・バグ修正・ドキュメント貢献検討
- [ ] `iriclib_solution.cpp` の `cg_iRIC_Read_Sol_*` における `biterData()` ヌルポインタチェック漏れ修正（`IRIC_MODE_READ` で解が無い CGNS を読むとアクセス違反が起きるバグを調査中に確認）
- [ ] `iriclib_v4/python_binding` を `pyproject.toml`（`scikit-build-core` 等）で標準 wheel 化する PoC 検証
- [x] 既存 Python ソルバー群の依存棚卸し（導入済み公式 3 ソルバーは `gdal` 非依存・`numpy` + `numba` で `uv` 完結動作を確認）
- [ ] 本家リポジトリへ事前相談の Issue を起票し、方針合意の上で PR を作成

### Phase 3: `iric-cli` の実務機能拡充（進行中）
- [ ] `.ipro` プロジェクトファイルの展開・再梱包サポート
- [x] 検証用サンプル CGNS 生成 (`init-case`) と計算条件の読み書き (`cond-get` / `cond-set`)
- [x] `Nays2DH`（Functional 条件・IFace/JFace 格子属性）対応と計算実行検証
- [x] 計算時間の事前試算 (`estimate`: 静的規模算出 ＋ 2点ショートラン外挿) と `run` 実測時間計測
- [x] 計算結果の統計サマリ JSON 抽出 (`result`)
- [ ] 境界条件・格子属性（河床高など）の一括インポート / エクスポート
- [ ] 複数ケースのパラメータスイープ・バッチ実行機能

### Phase 4: `iric-skills`（AI エージェント連携・初期構築済み）
- [x] `iric-cli` の `--json` 出力とコマンド体系をベースにしたエージェント向けスキル定義（[skills/iric-cli/SKILL.md](../skills/iric-cli/SKILL.md)）の作成
- [ ] 条件変更 → ヘッドレス実行 → 収束・結果検証を自律ループで回す本格検証・テスト整備（`pytest`）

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
