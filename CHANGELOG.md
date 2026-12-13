# Changelog

このプロジェクトの主な変更履歴は本ファイルに記録されます。  
フォーマットは [Keep a Changelog](https://keepachangelog.com/ja/1.1.0/)、バージョニングは [Semantic Versioning](https://semver.org/spec/v2.0.0.html) に準拠しています。

## [Unreleased]

## [0.1.1] - 2026-12-13

### Added
- `cond-set` / `init-case` における非定常洪水ハイドログラフ透過指定（`--set "hydrograph=t0:q0,t1:q1,..."` または `t0:q0:wl0,...`）、および `cond-get` での `hydrograph` 時系列文字列読み出しに対応（[src/ops.rs](src/ops.rs)）。
- `result` コマンドの既定探索変数へ、河床変動高 `ElevationChange(m)`・無次元掃流力 `ShieldsNumber`・掃流砂フラックス `BedloadFlux(m2s-1)X` / `Y` を追加（[src/ops.rs](src/ops.rs)）。
- Pattern A（Showcase + 詳細マニュアル統合型）の GitHub Pages Web サイト（[site/](site/)）および自動デプロイワークフロー（[.github/workflows/pages.yml](.github/workflows/pages.yml)）を構築・公開。
- AI エージェント比較実験プロトコル（[docs/benchmark-protocol.md](docs/benchmark-protocol.md)：Lv.1〜Lv.4 課題・合格基準・スコアシート）を策定し、Codex CLI 上の `gpt-6-luna` / `gpt-6.1-terra` を用いた全 16 Run 実測データと Chrome ヘッドレス自動撮影キャプチャ（[site/assets/captures/](site/assets/captures/)）を公開。
- 本ファイル [CHANGELOG.md](CHANGELOG.md) を追加し、タグプッシュ時に該当バージョンセクションを自動抽出して GitHub Releases 本文へ反映する仕組みを [.github/workflows/release.yml](.github/workflows/release.yml) に追加。

### Changed
- [skills/iric-cli/SKILL.md](skills/iric-cli/SKILL.md) に `Nays2DH` 実務物理パラメータ（`edition`, `j_qbs`, `ster`, `diam`, `j_bedload`, `j_wl`, `h_down`, `hydrograph`）、`--step` 時系列抽出、`--iric-root` 既定利用の注意点、および未計算ベースケースからの分岐複製ルールを追記。
- [README.md](README.md) に GitHub Pages 公開サイト、比較実験プロトコル、`hydrograph` 使用例、および Changelog への導線を追加。

## [0.1.0] - 2026-12-13

### Added
- **Rust 単一バイナリ CLI (`iric-cli.exe`)**: `libloading` で iRIC v4 の `iriclib.dll` / `hdf5.dll` を直接動的ロードし、Python や仮想環境に依存せずネイティブソルバーを動作させる初期リリースを構築。
- **全 9 サブコマンド実装 (`--json` / `--iric-root` 対応)**: `doctor`, `solvers`, `inspect`, `init-case`, `cond-get`, `cond-set`, `estimate`, `run`, `result` を実装。
- **事前計算時間見積もり (`estimate`)**: 格子規模・総ステップ数の静的試算に加え、一時コピーを用いた 2 点ショートラン実測外挿（起動オーバーヘッド分離＋安全率 `1.3x`）を実装し、`Nays2DH` 16,000 ステップで E2E 精度を検証。
- **Python ソルバー実行ブリッジ**: `definition.xml` の `.py` / `.pyc` ソルバーを判定し、`--python` > `IRIC_PYTHON` > `~/iRIC_v4/Miniconda3/envs/iric/python.exe` > `PATH` 順の解決と `cg_iRIC_Close` 安全クローズ付きブートストラップを実装（`NaysMini` E2E 検証済み）。
- **`iriclib_v4` バグ回避ガード**: `IRIC_MODE_READ` で解を持たない CGNS に対し `cg_iRIC_Read_Sol_Count` を呼ぶとヌルポインタアクセス違反が起きる問題を回避するため、`hdf5.dll` C API による `BaseIterativeData` 事前存在判定を実装。
- **自動リリース基盤 & 検証環境**: ポータブル版 ZIP・スキル単体 ZIP・`SHA256SUMS.txt` を公開する [.github/workflows/release.yml](.github/workflows/release.yml)、検証サンプル `examples/nays2dh/Case1.cgn`・`examples/naysmini/Case1.cgn`、および [docs/architecture.md](docs/architecture.md)・[docs/roadmap.md](docs/roadmap.md)・[skills/iric-cli/SKILL.md](skills/iric-cli/SKILL.md) を整備。

[Unreleased]: https://github.com/shef-04/iric-cli/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/shef-04/iric-cli/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/shef-04/iric-cli/releases/tag/v0.1.0
