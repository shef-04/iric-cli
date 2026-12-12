"""ローカルの iRIC v4 SDK と uv 仮想環境を接続するためのブリッジモジュール。"""

from __future__ import annotations

import ctypes
import importlib
import os
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any

# Windows の add_dll_directory ハンドルが GC で閉じられないように保持する
_DLL_DIR_HANDLES: list[Any] = []
_REGISTERED_DLL_DIRS: set[Path] = set()

# iric バインディングの読み込みに必要な主要 DLL 一覧
REQUIRED_DLLS = (
    "iriclib.dll",
    "hdf5.dll",
    "PocoFoundation.dll",
    "szip.dll",
    "zlib.dll",
)


def resolve_iric_root(explicit_root: str | Path | None = None) -> Path:
    """iRIC v4 のインストール先ディレクトリを解決する。

    優先順位は explicit_root 引数 > 環境変数 IRIC_ROOT > ~/iRIC_v4。
    """
    if explicit_root is not None:
        return Path(explicit_root).expanduser().resolve()

    env_root = os.environ.get("IRIC_ROOT")
    if env_root:
        return Path(env_root).expanduser().resolve()

    return (Path.home() / "iRIC_v4").resolve()


def get_sdk_paths(iric_root: Path) -> dict[str, Path]:
    """iRIC v4 インストール配下の主要パス群を返す。"""
    sdk_bin = iric_root / "sdk" / "c" / "bin"
    return {
        "iric_root": iric_root,
        "sdk_bin": sdk_bin,
        "site_packages": sdk_bin / "Lib" / "site-packages",
        "prepost_dir": iric_root / "guis" / "prepost",
        "solvers_dir": iric_root / "solvers",
    }


def collect_dll_dirs(iric_root: Path) -> list[Path]:
    """iriclib と依存ライブラリ（HDF5 / Poco 等）を含む DLL ディレクトリ一覧を返す。"""
    paths = get_sdk_paths(iric_root)
    candidates = [paths["sdk_bin"], paths["prepost_dir"]]
    return [path for path in candidates if path.is_dir()]


def register_iric_paths(iric_root: Path | None = None) -> dict[str, Path]:
    """DLL 検索パスと sys.path に iRIC v4 SDK の場所を登録する。

    Miniconda 環境や手動 DLL コピーを使わず、uv 環境から直接
    `import iric` を実行できるようにするために必要な初期化を行う。
    """
    resolved_root = resolve_iric_root(iric_root)
    paths = get_sdk_paths(resolved_root)

    # Windows 環境では os.add_dll_directory への登録がないと .pyd の依存 DLL が解決されない
    dll_dirs = collect_dll_dirs(resolved_root)
    current_path = os.environ.get("PATH", "")
    path_entries = current_path.split(os.pathsep) if current_path else []

    for dll_dir in dll_dirs:
        if hasattr(os, "add_dll_directory") and dll_dir not in _REGISTERED_DLL_DIRS:
            _DLL_DIR_HANDLES.append(os.add_dll_directory(str(dll_dir)))
            _REGISTERED_DLL_DIRS.add(dll_dir)

        dll_dir_str = str(dll_dir)
        if dll_dir_str not in path_entries:
            path_entries.insert(0, dll_dir_str)

    if path_entries:
        os.environ["PATH"] = os.pathsep.join(path_entries)

    # SDK 内の site-packages（iric.py と _iric.*.pyd の配置先）を sys.path 先頭に追加
    site_packages = paths["site_packages"]
    if site_packages.is_dir():
        site_packages_str = str(site_packages)
        if site_packages_str not in sys.path:
            sys.path.insert(0, site_packages_str)

    return paths


def load_iric(iric_root: Path | None = None) -> Any:
    """パスを解決したうえで `iric` モジュールを読み込んで返す。"""
    paths = register_iric_paths(iric_root)
    if not paths["site_packages"].is_dir():
        raise FileNotFoundError(
            f"iRIC SDK の site-packages が見つかりません: {paths['site_packages']}"
        )
    return importlib.import_module("iric")


def has_base_iterative_data(cgns_path: Path, iric_root: Path | None = None) -> bool:
    """CGNS ファイル内に BaseIterativeData グループが存在するかを安全に確認する。

    iriclib_v4 では IRIC_MODE_READ で開いたファイルに BaseIterativeData が無い場合、
    cg_iRIC_Read_Sol_Count() が nullptr 参照でアクセス違反を起こすため、
    HDF5 DLL を直接参照して事前チェックを行う。
    """
    resolved_root = resolve_iric_root(iric_root)
    dll_dirs = collect_dll_dirs(resolved_root)
    hdf5_path = _find_dll_location("hdf5.dll", dll_dirs)
    if not hdf5_path:
        return False

    h5 = ctypes.CDLL(hdf5_path)
    h5.H5Eget_auto2.argtypes = [ctypes.c_int64, ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_void_p)]
    h5.H5Eget_auto2.restype = ctypes.c_int
    h5.H5Eset_auto2.argtypes = [ctypes.c_int64, ctypes.c_void_p, ctypes.c_void_p]
    h5.H5Eset_auto2.restype = ctypes.c_int
    h5.H5Fopen.argtypes = [ctypes.c_char_p, ctypes.c_uint, ctypes.c_int64]
    h5.H5Fopen.restype = ctypes.c_int64
    h5.H5Fclose.argtypes = [ctypes.c_int64]
    h5.H5Fclose.restype = ctypes.c_int
    h5.H5Gget_num_objs.argtypes = [ctypes.c_int64, ctypes.POINTER(ctypes.c_uint64)]
    h5.H5Gget_num_objs.restype = ctypes.c_int
    h5.H5Gget_objname_by_idx.argtypes = [ctypes.c_int64, ctypes.c_uint64, ctypes.c_char_p, ctypes.c_size_t]
    h5.H5Gget_objname_by_idx.restype = ctypes.c_ssize_t
    h5.H5Gopen2.argtypes = [ctypes.c_int64, ctypes.c_char_p, ctypes.c_int64]
    h5.H5Gopen2.restype = ctypes.c_int64
    h5.H5Gclose.argtypes = [ctypes.c_int64]
    h5.H5Gclose.restype = ctypes.c_int
    h5.H5Lexists.argtypes = [ctypes.c_int64, ctypes.c_char_p, ctypes.c_int64]
    h5.H5Lexists.restype = ctypes.c_int

    prev_func = ctypes.c_void_p()
    prev_client_data = ctypes.c_void_p()
    h5.H5Eget_auto2(0, ctypes.byref(prev_func), ctypes.byref(prev_client_data))
    h5.H5Eset_auto2(0, None, None)

    fid = -1
    try:
        resolved_str = str(cgns_path.resolve())
        for encoding in ("utf-8", "mbcs"):
            try:
                encoded = resolved_str.encode(encoding)
            except UnicodeEncodeError:
                continue
            fid = h5.H5Fopen(encoded, 0, 0)
            if fid >= 0:
                break

        if fid < 0:
            return False

        obj_count = ctypes.c_uint64()
        if h5.H5Gget_num_objs(fid, ctypes.byref(obj_count)) < 0:
            return False

        for idx in range(obj_count.value):
            name_buf = ctypes.create_string_buffer(256)
            if h5.H5Gget_objname_by_idx(fid, idx, name_buf, len(name_buf)) < 0:
                continue
            gid = h5.H5Gopen2(fid, name_buf.value, 0)
            if gid < 0:
                continue
            try:
                if h5.H5Lexists(gid, b"BaseIterativeData", 0) > 0:
                    return True
            finally:
                h5.H5Gclose(gid)
        return False
    finally:
        if fid >= 0:
            h5.H5Fclose(fid)
        h5.H5Eset_auto2(0, prev_func, prev_client_data)


def _find_dll_location(dll_name: str, dll_dirs: list[Path]) -> str | None:
    """指定された DLL が存在する最初のディレクトリ内パスを返す。"""
    for directory in dll_dirs:
        candidate = directory / dll_name
        if candidate.is_file():
            return str(candidate)
    return None


def diagnose_environment(iric_root: Path | None = None) -> dict[str, Any]:
    """uv 環境からの iRIC v4 SDK・DLL・iric モジュール接続状態を診断する。"""
    resolved_root = resolve_iric_root(iric_root)
    paths = get_sdk_paths(resolved_root)
    dll_dirs = collect_dll_dirs(resolved_root)

    dll_status = {
        dll_name: _find_dll_location(dll_name, dll_dirs) for dll_name in REQUIRED_DLLS
    }

    iric_imported = False
    iric_file: str | None = None
    import_error: str | None = None
    try:
        iric_module = load_iric(resolved_root)
        iric_imported = True
        iric_file = getattr(iric_module, "__file__", None)
    except Exception as exc:  # noqa: BLE001 - 診断コマンドのため例外内容を文字列で返す
        import_error = f"{type(exc).__name__}: {exc}"

    return {
        "python_executable": sys.executable,
        "python_version": sys.version.split()[0],
        "iric_root": str(resolved_root),
        "iric_root_exists": resolved_root.is_dir(),
        "sdk_bin_exists": paths["sdk_bin"].is_dir(),
        "site_packages_exists": paths["site_packages"].is_dir(),
        "prepost_dir_exists": paths["prepost_dir"].is_dir(),
        "solvers_dir_exists": paths["solvers_dir"].is_dir(),
        "dlls": dll_status,
        "iric_imported": iric_imported,
        "iric_file": iric_file,
        "import_error": import_error,
    }


def list_solvers(iric_root: Path | None = None) -> list[dict[str, Any]]:
    """インストール済みソルバーの definition.xml を走査して一覧を返す。"""
    resolved_root = resolve_iric_root(iric_root)
    solvers_dir = get_sdk_paths(resolved_root)["solvers_dir"]
    if not solvers_dir.is_dir():
        return []

    solvers: list[dict[str, Any]] = []
    for entry in sorted(solvers_dir.iterdir(), key=lambda p: p.name.lower()):
        if not entry.is_dir():
            continue
        def_path = entry / "definition.xml"
        if not def_path.is_file():
            continue

        try:
            root = ET.parse(def_path).getroot()
        except ET.ParseError:
            # 壊れた XML が混在していても全体の走査は止めない
            continue

        executable = root.attrib.get("executable", "")
        exec_path = entry / executable if executable else entry
        suffix = Path(executable).suffix.lower()
        kind = "python" if suffix in {".py", ".pyc"} else "native"

        solvers.append(
            {
                "id": entry.name,
                "name": root.attrib.get("name", entry.name),
                "caption": root.attrib.get("caption", ""),
                "version": root.attrib.get("version", ""),
                "executable": executable,
                "executable_path": str(exec_path) if executable else "",
                "executable_exists": exec_path.is_file() if executable else False,
                "kind": kind,
                "gridtype": root.attrib.get("gridtype", ""),
            }
        )

    return solvers


def find_solver(solver_query: str, iric_root: Path | None = None) -> dict[str, Any]:
    """名前またはディレクトリ ID から対象のソルバー定義を検索する。"""
    solvers = list_solvers(iric_root)
    query_lower = solver_query.lower()

    for solver in solvers:
        if solver["name"].lower() == query_lower or solver["id"].lower() == query_lower:
            return solver

    available = ", ".join(s["name"] for s in solvers) or "(なし)"
    raise ValueError(
        f"ソルバー '{solver_query}' が見つかりません。利用可能なソルバー: {available}"
    )


def run_solver_process(
    solver_query: str,
    cgns_path: Path,
    *,
    iric_root: Path | None = None,
    python_bin: str | None = None,
    capture_output: bool = False,
) -> dict[str, Any]:
    """GUI を介さずヘッドレスで対象ソルバーを起動し、終了コードと実測時間を返す。"""
    resolved_root = resolve_iric_root(iric_root)
    solver = find_solver(solver_query, resolved_root)
    if not solver["executable_exists"]:
        raise FileNotFoundError(
            f"ソルバー実行ファイルが見つかりません: {solver['executable_path']}"
        )

    resolved_cgns = cgns_path.resolve()
    if not resolved_cgns.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {resolved_cgns}")

    # 既存の環境変数に iRIC SDK / prepost / site-packages のパスを追加して子プロセスへ渡す
    env = os.environ.copy()
    dll_dirs = [str(p) for p in collect_dll_dirs(resolved_root)]
    if dll_dirs:
        env["PATH"] = os.pathsep.join(dll_dirs) + os.pathsep + env.get("PATH", "")

    site_packages = resolved_root / "sdk" / "c" / "bin" / "Lib" / "site-packages"
    if site_packages.is_dir():
        existing_pythonpath = env.get("PYTHONPATH", "")
        env["PYTHONPATH"] = (
            f"{site_packages}{os.pathsep}{existing_pythonpath}"
            if existing_pythonpath
            else str(site_packages)
        )

    exec_path = Path(solver["executable_path"])
    if solver["kind"] == "python":
        selected_python = python_bin or sys.executable
        # Python 3.8以降のWindowsではPATHではなくadd_dll_directory()が必要なため、
        # 起動前にDLLディレクトリとソルバー配置ディレクトリを登録する。
        # また終了時に未クローズの write_fid が残っていれば安全に Close してフラッシュする。
        bootstrap = "\n".join(
            [
                "import os, runpy, sys",
                "dll_dirs = sys.argv[1].split(os.pathsep) if sys.argv[1] else []",
                "_handles = [os.add_dll_directory(d) for d in dll_dirs if hasattr(os, 'add_dll_directory') and os.path.isdir(d)]",
                "script_path = sys.argv[2]",
                "sys.path.insert(0, os.path.dirname(script_path))",
                "sys.argv = [script_path, sys.argv[3]]",
                "try:",
                "    runpy.run_path(script_path, run_name='__main__')",
                "finally:",
                "    common_mod = sys.modules.get('common')",
                "    iric_mod = sys.modules.get('iric')",
                "    fid = getattr(common_mod, 'write_fid', None) if common_mod else None",
                "    if iric_mod is not None and isinstance(fid, int) and fid > 0:",
                "        try:",
                "            iric_mod.cg_iRIC_Close(fid)",
                "        except Exception:",
                "            pass",
            ]
        )
        cmd = [
            selected_python,
            "-u",
            "-c",
            bootstrap,
            os.pathsep.join(dll_dirs),
            str(exec_path),
            resolved_cgns.name,
        ]
    else:
        cmd = [str(exec_path), resolved_cgns.name]

    # GUI 本体と同様に CGNS ファイルがある作業ディレクトリで実行する
    start = time.perf_counter()
    completed = subprocess.run(
        cmd,
        cwd=resolved_cgns.parent,
        env=env,
        capture_output=capture_output,
        text=capture_output,
        check=False,
    )
    elapsed_sec = time.perf_counter() - start

    return {
        "solver": solver["name"],
        "kind": solver["kind"],
        "file": str(resolved_cgns),
        "returncode": completed.returncode,
        "elapsed_sec": elapsed_sec,
        "stdout": completed.stdout if capture_output else None,
        "stderr": completed.stderr if capture_output else None,
    }
