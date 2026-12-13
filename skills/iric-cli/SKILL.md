---
name: iric-cli
description: iRIC v4 の CGNS ケース作成・計算条件変更・所要時間見積もり・ヘッドレスソルバー実行・結果抽出を単一バイナリ CLI (iric-cli.exe) で自律操作するためのスキル。水理計算のパラメータスタディや試行錯誤ループを実行するときに使う。
---

# iric-cli スキルガイド

Rust 製単一バイナリ `iric-cli.exe` を使用して、GUI (`prepost-gui`) を起動せずに iRIC v4 の水理・河床変動計算ワークフローを完結させる手順です。

## ワークフロー（自律ループ）

1. **環境と利用可能ソルバーの確認**
   ```powershell
   iric-cli.exe doctor --json
   iric-cli.exe solvers --json
   ```
   `iriclib_loaded: true` であること、および対象ソルバーの `executable_exists: true` を確認する。Python ソルバーを使う場合は `python_interpreter` が検出されているか確認する。

2. **テスト・作業ケースの準備（または既存 CGNS の検査）**
   ```powershell
   # 新規に検証用ケースを作成する場合（例: Nays2DH）
   iric-cli.exe init-case work\Case1.cgn --solver Nays2DH --ni 51 --nj 15 --length 50.0 --width 5.0 --slope 0.002 --set dt=0.005 --set tuk=5.0 --set t_out_start=0.0 --set etime=20.0 --set discharge=0.2 --json

   # 既存ケースの格子・ステップ概要と現在の条件を確認する場合
   iric-cli.exe inspect work\Case1.cgn --json
   iric-cli.exe cond-get work\Case1.cgn --solver Nays2DH --json
   ```

3. **計算条件の書き換え (`cond-set`)**
   ```powershell
   iric-cli.exe cond-set work\Case1.cgn --solver Nays2DH --set discharge=0.4 --set etime=80.0 --json
   # 非定常洪水ハイドログラフ（t0:q0,t1:q1,... 形式）を指定する場合
   iric-cli.exe cond-set work\Case1.cgn --solver Nays2DH --set "hydrograph=0:0.2,20:1.6,40:0.6,60:0.2" --json
   ```
   `--solver` を指定すると `definition.xml` に基づいて `integer` / `real` / `string` の型を正確に保ったまま書き込めます（`Nays2DH` の場合は `etime` / `discharge` / `water_level` / `hydrograph` を `discharge_waterlevel` に透過反映します）。

### `Nays2DH` 実務解析でよく使う計算条件キー
* **ソルバー・河床変動**: `edition` (`0`=Standard, `1`=+Advanced), `j_qbs` (`0`=無効, `1`=河床変動有効), `ster` (河床変動開始時刻 [s]), `j_bedload` (`0`=M.P.M.式, `1`=芦田・道上式), `diam` (一様河床材料粒径 [mm])
* **境界条件**: `j_wl` (`0`=一定水位 `h_down`, `1`=等流, `2`=時系列, `3`=自由流出), `h_down` (下流一定水位 [m]), `hydrograph` (`t0:q0,t1:q1,...` または `t0:q0:wl0,...`)
* **時間・出力制御**: `dt` (計算時間刻み [s]), `tuk` (出力間隔 [s]), `t_out_start` (出力開始時刻 [s]), `etime` (終了時刻 [s])

4. **長期間計算の事前所要時間見積もり (`estimate`)**
   ```powershell
   iric-cli.exe estimate Nays2DH work\Case1.cgn --dry-steps 400 --json
   ```
   本番計算を投げる前に、セル数×総ステップ数や予定出力回数の静的試算と、一時コピーを使った 2 点ショートラン実測外挿（起動オーバーヘッド分離＋安全率 `1.3x` 込み）で所要時間を見積もります。

5. **ヘッドレスでのソルバー実行 (`run`)**
   ```powershell
   # ネイティブソルバー (.exe) の場合（Python 環境不要）
   iric-cli.exe run Nays2DH work\Case1.cgn --json

   # Python 製ソルバー (.py) の場合（既定 Miniconda または任意インタープリタを指定）
   iric-cli.exe run NaysMini work\Case1.cgn --json
   iric-cli.exe run NaysMini work\Case1.cgn --python C:\path\to\python.exe --json
   ```

6. **計算結果の抽出・評価 (`result`)**
   ```powershell
   # 最終ステップの統計サマリ（Depth(m), Velocity(ms-1)X, ElevationChange(m), ShieldsNumber 等）
   iric-cli.exe result work\Case1.cgn --json
   # 時系列で特定ステップを確認する場合（--step 1 .. solution_count）
   iric-cli.exe result work\Case1.cgn --step 2 --json
   ```
   出力される `solution_count`、`step`、`time`、`variables`（`Depth(m)`、`ElevationChange(m)`、`ShieldsNumber`、`Velocity(ms-1)X` 等）の `min` / `max` / `mean` を評価し、必要に応じてステップ 3 へ戻って条件を再調整する。

## 注意事項とベストプラクティス

* **`--iric-root` は既定のままでよい**: `iRIC_v4` が標準位置 (`%USERPROFILE%\iRIC_v4`) にある場合は `--iric-root .` のようにカレントフォルダを指定しないこと（`iriclib.dll` のロードが失敗します）。

* **Python インタープリタの解決順**: Python 製ソルバー実行時は `--python` 引数 > 環境変数 `IRIC_PYTHON` > `~/iRIC_v4/Miniconda3/envs/iric/python.exe` > `PATH` 上の `python.exe` の優先順で解決されます。
* **作業ディレクトリの扱い**: ソルバーが `Case1.cgn` をカレントディレクトリ前提で扱うため、`run` コマンドは常に対象 CGNS ファイルと同じディレクトリを `cwd` として起動します。
* **破壊的変更・過去結果混入の回避**: 既存の元データを直接上書きせず、パラメータ探索や複数シナリオ分岐を行う際は**計算実行前（`init-case` 直後または結果未格納）のベース CGNS ファイル**をシナリオ別フォルダへ複製したうえで `cond-set` / `run` を実行してください（計算済み CGNS を流用するとソルバーによって過去ステップへ結果が追記されることがあります）。
