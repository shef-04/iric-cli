# iRIC v4 内部構造と `iric-cli` アーキテクチャ

このドキュメントでは、`i-RIC/iriclib_v4`、`i-RIC/prepost-gui`、およびローカルの iRIC v4 インストール構成を調査して明らかになった仕組みと、それに基づく `iric-cli` の設計方針をまとめます。

---

## 1. iRIC v4 の 3 つのレイヤー構成

| レイヤー | 対象リポジトリ / 実体 | 役割 | Python / Miniconda との関係 |
| :--- | :--- | :--- | :--- |
| **CGNS API / Python バインディング** | `i-RIC/iriclib_v4` | CGNS (HDF5) 入出力ライブラリ (`iriclib.dll`) と Python ラッパー (`iric.py`, `_iric.*.pyd`) を生成 | CMake + SWIG + 標準 Python (python.org) でビルド済み。Miniconda 自体は不要。ただし `pyproject.toml` / wheel 配布は未対応 |
| **GUI / ランチャー** | `i-RIC/prepost-gui` | 前後処理 GUI (`iRIC.exe`)。`iriclib` を直接リンクし、ソルバーは外部プロセスとして起動 | CLI 実行モードはなし。`pythonutil.cpp` で既定パスを `Miniconda3/envs/iric/python.exe` とするのみ（任意パスへ変更可） |
| **インストーラ / 配布環境** | `online_update_v4`・`miniconda_create_venv.bat` | ユーザー PC に Python 環境とソルバー群を同梱配布 | `conda-forge` 経由で `python=3.12`, `numpy`, `numba`, `scipy`, `gdal`, `pandas`, `matplotlib` 等を導入 |

---

## 2. なぜこれまで Miniconda が使われてきたか

1. **`gdal` などのネイティブバイナリ依存**
   * 一部の Python ソルバーや前処理スクリプトが `gdal` 等の C/C++ ライブラリに依存しており、Windows 上では `conda-forge` 経由での一括導入が手軽だったため。
2. **Python 用 `iriclib` の手動配置方式**
   * 現状の `iriclib_v4` は PyPI / wheel としてパッケージ化されておらず、`sdk/c/bin/Lib/site-packages/` 配下の `iric.py` と `_iric.cp312-win_amd64.pyd` に加え、`iriclib.dll`・`hdf5.dll`・`PocoFoundation.dll`・`szip.dll`・`zlib.dll` 等が別ディレクトリ（`sdk/c/bin` と `guis/prepost`）に分かれて配置されている。

---

## 3. `iric-cli` のアプローチ（動的 DLL ブリッジ＋ヘッドレス実行）

### 3.1 `uv` 環境からの `import iric` 解決 (`bridge.py`)
Windows の Python 3.8 以降では、拡張モジュール（`.pyd`）が依存する DLL の検索に `PATH` ではなく **`os.add_dll_directory()`** が使われます。

`iric-cli` は iRIC v4 インストール先（`IRIC_ROOT` または `~/iRIC_v4`）から以下を動的に登録することで、Miniconda や手動コピーなしで `uv` 仮想環境から `import iric` を成立させます。

1. `sdk/c/bin` と `guis/prepost` を `os.add_dll_directory()` および環境変数 `PATH` に登録
2. `sdk/c/bin/Lib/site-packages` を `sys.path` に追加

> **Python バージョン要件について**
> ローカル SDK に含まれる拡張バイナリ `_iric.cp312-win_amd64.pyd` の ABI に合わせるため、`pyproject.toml` および `.python-version` では **Python 3.12** を指定しています。

### 3.2 GUI を通さないソルバー起動 (`cli.py`)
`prepost-gui` の `SolverConsoleWindow` が行っている処理の本質は、CGNS ファイルがある作業ディレクトリで以下を実行することです。

* ネイティブソルバー: `<solver.exe> Case1.cgn`
* Python ソルバー: `<python.exe> -u <solver.py> Case1.cgn`

`iric-cli run` は `solvers/*/definition.xml` を読み取って対象ソルバーの種類と実行ファイルを特定し、必要な DLL 検索パスを与えたうえでサブプロセスとしてヘッドレス実行します。
