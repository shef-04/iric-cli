# iRIC v4 内部構造と `iric-cli` アーキテクチャ

このドキュメントでは、`i-RIC/iriclib_v4`、`i-RIC/prepost-gui`、およびローカルの iRIC v4 インストール構成を調査して明らかになった仕組みと、それに基づく Rust 版 `iric-cli` の設計方針をまとめます。

---

## 1. iRIC v4 の 3 つのレイヤー構成

| レイヤー | 対象リポジトリ / 実体 | 役割 | Python / Miniconda との関係 |
| :--- | :--- | :--- | :--- |
| **CGNS API** | `i-RIC/iriclib_v4` | CGNS (HDF5) 入出力ライブラリ (`iriclib.dll`) と各言語ラッパー | 本体 `iriclib.dll` は純粋な C ABI を公開しており、ネイティブ言語（Rust 等）から直接呼び出せる |
| **GUI / ランチャー** | `i-RIC/prepost-gui` | 前後処理 GUI (`iRIC.exe`)。`iriclib` を直接リンクし、ソルバーは外部プロセスとして起動 | CLI 実行モードはなし。`pythonutil.cpp` で既定パスを `Miniconda3/envs/iric/python.exe` とするのみ |
| **インストーラ / 配布環境** | `online_update_v4`・`miniconda_create_venv.bat` | ユーザー PC に Python 環境とソルバー群を同梱配布 | `conda-forge` 経由で `python=3.12`, `numpy`, `numba`, `scipy`, `gdal`, `pandas`, `matplotlib` 等を導入 |

---

## 2. なぜ Rust 単一バイナリ（`iriclib.dll` 直接 FFI）にしたか

初期プロトタイプでは Python + `uv` から `sdk/c/bin/Lib/site-packages/iric.py` をブリッジしていましたが、以下の課題を解消するため Rust 製の単一バイナリ（`iric-cli.exe`）へ移行しました。

1. **Python バージョン／実行環境依存からの完全解放**
   * Python 版ラッパー `_iric.cp312-win_amd64.pyd` は CPython 3.12 ABI に縛られ、実行マシン側にも Python 3.12 と `uv` / 仮想環境が必要でした。
   * Rust から `libloading` で `iriclib.dll` の C ABI（`cg_iRIC_Open`, `cg_iRIC_Read_*`, `cg_iRIC_Write_*` 等）を直接叩くことで、CLI 自体から Python 依存を完全に排除できます。
2. **ネイティブソルバー（`Nays2DH` 等）は Python ゼロで完結**
   * CGNS 条件編集・`estimate`・`run`・`result` すべてをネイティブバイナリで処理できるため、配布・起動（数ミリ秒）ともに極めて軽量です。
3. **Python ソルバーはインタープリタ指定で柔軟に起動**
   * `NaysMini.py` のような Python 製ソルバーを実行する場合のみ、`--python` / `IRIC_PYTHON` / `~/iRIC_v4/Miniconda3/envs/iric/python.exe` 自動検出 / `PATH` の順でインタープリタを解決します。

---

## 3. 技術的な実装ポイント

### 3.1 `iriclib.dll` / `hdf5.dll` 動的ロード (`src/iric_ffi.rs`)
* ロード前に `sdk/c/bin` と `guis/prepost` をプロセスの環境変数 `PATH` 先頭に追加し、`libloading::Library::new` で `iriclib.dll` と依存 DLL 群（`hdf5.dll`, `PocoFoundation.dll`, `szip.dll`, `zlib.dll`）を解決します。
* `iriclib_v4` 側の既知バグ（`IRIC_MODE_READ` で解が無い CGNS に `cg_iRIC_Read_Sol_Count` を呼ぶと `biterData()` が `nullptr` を返してアクセス違反になる問題）を回避するため、`hdf5.dll` の C API（`H5Fopen` / `H5Gopen2` / `H5Lexists`）で `BaseIterativeData` グループの有無を事前判定します。
* Windows で `std::fs::canonicalize()` が返す `\\?\` 拡張パスは C/HDF5/Fortran ライブラリで失敗する場合があるため、`std::path::absolute()` で通常の絶対パスへ正規化しています。

### 3.2 Python ソルバー起動ブリッジ (`src/env.rs`)
`prepost-gui` の `SolverConsoleWindow` と同様に作業ディレクトリを CGNS ファイルの親ディレクトリへ設定し、以下の初期化付きブートストラップ経由で Python ソルバーを起動します。

1. `sdk/c/bin`、`guis/prepost`、および Conda 環境配下の DLL ディレクトリ群を `PATH` に追加
2. `sdk/c/bin/Lib/site-packages` を `PYTHONPATH` に追加
3. Python 3.8+ 向けに `os.add_dll_directory()` を呼び出し、ソルバー配置ディレクトリを `sys.path` へ追加
4. `NaysMini.py` のように `cg_iRIC_Close` を明示呼び出しせずに終了するソルバー向けに、`finally` ブロックで `common.write_fid` を安全にクローズして HDF5 をフラッシュ
