---
name: iric-cli
description: iRIC v4 の CGNS ケース作成・計算条件変更・ヘッドレスソルバー実行・結果抽出を uv 環境から CLI で自律操作するためのスキル。水理計算のパラメータスタディや試行錯誤ループを実行するときに使う。
---

# iric-cli スキルガイド

`iric-cli` を使用して、GUI (`prepost-gui`) を起動せずに iRIC v4 の水理・河床変動計算ワークフローを完結させる手順です。

## ワークフロー（自律ループ）

1. **環境と利用可能ソルバーの確認**
   ```powershell
   uv run iric-cli doctor --json
   uv run iric-cli solvers --json
   ```
   `iric_imported: true` であること、および対象ソルバーの `executable_exists: true` を確認する。

2. **テスト・作業ケースの準備（または既存 CGNS の検査）**
   ```powershell
   # 新規に検証用ケースを作成する場合（例: NaysMini）
   uv run iric-cli init-case work\Case1.cgn --solver NaysMini --set etime=0.05 --set tuk=0.01 --set dt=0.01 --json

   # 既存ケースの格子・ステップ概要と現在の条件を確認する場合
   uv run iric-cli inspect work\Case1.cgn --json
   uv run iric-cli cond-get work\Case1.cgn --solver NaysMini --json
   ```

3. **計算条件の書き換え (`cond-set`)**
   ```powershell
   uv run iric-cli cond-set work\Case1.cgn --solver NaysMini --set qp=0.08 --set snm=0.025 --json
   ```
   `--solver` を指定すると `definition.xml` に基づいて `integer` / `real` / `string` の型を正確に保ったまま書き込めます（`Nays2DH` の場合は `etime` / `discharge` / `water_level` を `discharge_waterlevel` に透過反映します）。

4. **長期間計算の事前所要時間見積もり (`estimate`)**
   ```powershell
   uv run iric-cli estimate Nays2DH work\Case1.cgn --dry-steps 400 --json
   ```
   本番計算を投げる前に、セル数×総ステップ数や予定出力回数の静的試算と、一時コピーを使った 2 点ショートラン実測外挿（起動オーバーヘッド分離＋安全率 `1.3x` 込み）で所要時間を見積もります。

5. **ヘッドレスでのソルバー実行 (`run`)**
   ```powershell
   uv run iric-cli run Nays2DH work\Case1.cgn --json
   ```
   Python 製ソルバー（`.py`）は `uv` 仮想環境上で DLL パスとスクリプトパスを解決したうえで直接実行され、終了時にファイルハンドルのクローズまで保証されます。ネイティブソルバー（`.exe`）は SDK / `guis/prepost` の DLL パスを付与して起動し、実測実行時間（`elapsed_sec`）を返します。

6. **計算結果の抽出・評価 (`result`)**
   ```powershell
   uv run iric-cli result work\Case1.cgn --json
   ```
   出力される `solution_count`、`step`、`time`、`variables`（`Depth` / `Depth(m)`、`VelocityX` / `Velocity(ms-1)X` 等）の `min` / `max` / `mean` を評価し、必要に応じてステップ 3 へ戻って条件を再調整する。

## 注意事項とベストプラクティス

* **Python バージョン**: iRIC v4 SDK 同梱の拡張バイナリ（`_iric.cp312-win_amd64.pyd`）と ABI を合わせるため、Python 3.12 を使用します。
* **作業ディレクトリの扱い**: ソルバーが `Case1.cgn` をカレントディレクトリ前提で扱うため、`run` コマンドは常に対象 CGNS ファイルと同じディレクトリを `cwd` として起動します。
* **破壊的変更の回避**: 既存の元データを直接上書きせず、パラメータ探索時はケースごとにファイルやフォルダを複製したうえで `cond-set` / `run` を実行してください。
* **追加の科学計算パッケージ**: `scipy` / `pandas` / `matplotlib` 等を要求するカスタムソルバーを動かす場合は `uv sync --extra science` を利用してください。
