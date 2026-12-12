"""iRIC v4 をヘッドレス・CLI から操作するためのエントリポイント。"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path
from typing import Any, Callable

from iric_cli import __version__
from iric_cli.bridge import (
    collect_dll_dirs,
    diagnose_environment,
    find_solver,
    has_base_iterative_data,
    list_solvers,
    load_iric,
    resolve_iric_root,
)


def _safe_iric_call(func: Callable[..., Any], *args: Any) -> Any | None:
    """CGNS ファイルの要素が存在しない場合などに例外を吸収して None を返す。"""
    try:
        return func(*args)
    except Exception:  # noqa: BLE001 - 非対応要素や空データの有無を安全に判定するため
        return None


def _inspect_cgns(cgns_path: Path, iric_root: Path | None) -> dict[str, Any]:
    """iric ライブラリを用いて CGNS ファイルの基本情報を読み取る。"""
    if not cgns_path.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {cgns_path}")

    iric = load_iric(iric_root)
    has_solutions = has_base_iterative_data(cgns_path, iric_root)
    fid = iric.cg_iRIC_Open(str(cgns_path.resolve()), iric.IRIC_MODE_READ)
    try:
        str_size = _safe_iric_call(iric.cg_iRIC_Read_Grid2d_Str_Size, fid)
        node_count = _safe_iric_call(iric.cg_iRIC_Read_Grid_NodeCount, fid)
        cell_count = _safe_iric_call(iric.cg_iRIC_Read_Grid_CellCount, fid)
        # BaseIterativeData が無いファイルで cg_iRIC_Read_Sol_Count を呼ぶと
        # iriclib_v4 側でアクセス違反が発生するため事前判定する
        sol_count = (
            _safe_iric_call(iric.cg_iRIC_Read_Sol_Count, fid) if has_solutions else 0
        )

        sol_times: list[float] = []
        if isinstance(sol_count, int) and sol_count > 0:
            # 先頭・末尾を含むタイムステップ概要のみ取得する（1始まりインデックス）
            sample_steps = sorted({1, sol_count})
            for step in sample_steps:
                t = _safe_iric_call(iric.cg_iRIC_Read_Sol_Time, fid, step)
                if t is not None:
                    sol_times.append(float(t))

        return {
            "file": str(cgns_path.resolve()),
            "node_count": node_count,
            "cell_count": cell_count,
            "structured_grid_2d_size": list(str_size) if str_size is not None else None,
            "solution_count": sol_count,
            "solution_time_bounds": sol_times,
        }
    finally:
        iric.cg_iRIC_Close(fid)


def _handle_doctor(args: argparse.Namespace) -> int:
    """doctor サブコマンドを実行する。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    report = diagnose_environment(iric_root)

    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
        return 0 if report["iric_imported"] else 1

    print(f"Python         : {report['python_version']} ({report['python_executable']})")
    print(f"iRIC Root      : {report['iric_root']} (存在={report['iric_root_exists']})")
    print(f"SDK bin        : {report['sdk_bin_exists']}")
    print(f"site-packages  : {report['site_packages_exists']}")
    print(f"guis/prepost   : {report['prepost_dir_exists']}")
    print("主要 DLL:")
    for dll_name, dll_path in report["dlls"].items():
        status = dll_path if dll_path else "未検出"
        print(f"  - {dll_name}: {status}")
    print(f"import iric    : {'成功' if report['iric_imported'] else '失敗'}")
    if report["iric_file"]:
        print(f"iric モジュール: {report['iric_file']}")
    if report["import_error"]:
        print(f"エラー詳細     : {report['import_error']}")

    return 0 if report["iric_imported"] else 1


def _handle_solvers(args: argparse.Namespace) -> int:
    """solvers サブコマンドを実行する。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    solvers = list_solvers(iric_root)

    if args.json:
        print(json.dumps(solvers, ensure_ascii=False, indent=2))
        return 0

    if not solvers:
        print("インストール済みソルバーが見つかりませんでした。")
        return 0

    print(f"{'Name':<24} {'Kind':<8} {'Version':<16} {'Executable'}")
    print("-" * 76)
    for solver in solvers:
        print(
            f"{solver['name']:<24} {solver['kind']:<8} "
            f"{solver['version']:<16} {solver['executable']}"
        )
    return 0


def _handle_inspect(args: argparse.Namespace) -> int:
    """inspect サブコマンドを実行する。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    info = _inspect_cgns(Path(args.cgns), iric_root)

    if args.json:
        print(json.dumps(info, ensure_ascii=False, indent=2))
        return 0

    print(f"CGNS ファイル   : {info['file']}")
    print(f"節点数 (Nodes)  : {info['node_count']}")
    print(f"セル数 (Cells)  : {info['cell_count']}")
    print(f"2D 構造格子サイズ: {info['structured_grid_2d_size']}")
    print(f"計算結果ステップ数: {info['solution_count']}")
    if info["solution_time_bounds"]:
        print(f"結果時刻 (先頭/末尾): {info['solution_time_bounds']}")
    return 0


def _handle_run(args: argparse.Namespace) -> int:
    """run サブコマンドを実行し、GUI を介さずソルバーを起動する。"""
    resolved_root = resolve_iric_root(args.iric_root)
    solver = find_solver(args.solver, resolved_root)
    if not solver["executable_exists"]:
        raise FileNotFoundError(
            f"ソルバー実行ファイルが見つかりません: {solver['executable_path']}"
        )

    cgns_path = Path(args.cgns).resolve()
    if not cgns_path.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {cgns_path}")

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
        python_bin = args.python or sys.executable
        # Python 3.8以降のWindowsではPATHではなくadd_dll_directory()が必要なため、
        # 既存ソルバーを無改造で動かせるよう起動前にDLLディレクトリを登録する
        bootstrap = (
            "import os, runpy, sys; "
            "dll_dirs = sys.argv[1].split(os.pathsep) if sys.argv[1] else []; "
            "_handles = [os.add_dll_directory(d) for d in dll_dirs if hasattr(os, 'add_dll_directory') and os.path.isdir(d)]; "
            "sys.argv = [sys.argv[2], sys.argv[3]]; "
            "runpy.run_path(sys.argv[0], run_name='__main__')"
        )
        cmd = [
            python_bin,
            "-u",
            "-c",
            bootstrap,
            os.pathsep.join(dll_dirs),
            str(exec_path),
            cgns_path.name,
        ]
    else:
        cmd = [str(exec_path), cgns_path.name]

    # GUI 本体と同様に CGNS ファイルがある作業ディレクトリで実行する
    completed = subprocess.run(cmd, cwd=cgns_path.parent, env=env, check=False)
    return completed.returncode


def build_parser() -> argparse.ArgumentParser:
    """CLI のコマンドラインパーサを構築する。"""
    parser = argparse.ArgumentParser(
        prog="iric-cli",
        description="iRIC v4 をヘッドレス・uv 環境から扱うための CLI ツール",
    )
    parser.add_argument(
        "--version",
        action="version",
        version=f"%(prog)s {__version__}",
    )
    parser.add_argument(
        "--iric-root",
        help="iRIC v4 インストール先パス（未指定時は環境変数 IRIC_ROOT または ~/iRIC_v4）",
    )

    subparsers = parser.add_subparsers(dest="command", required=True)

    p_doctor = subparsers.add_parser(
        "doctor",
        help="iRIC v4 SDK・DLL・uv 環境からの import iric 動作を診断する",
    )
    p_doctor.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_doctor.set_defaults(func=_handle_doctor)

    p_solvers = subparsers.add_parser(
        "solvers",
        help="ローカルの iRIC v4 に導入されているソルバー一覧を表示する",
    )
    p_solvers.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_solvers.set_defaults(func=_handle_solvers)

    p_inspect = subparsers.add_parser(
        "inspect",
        help="CGNS ファイル（Case1.cgn 等）の格子・計算結果サマリを表示する",
    )
    p_inspect.add_argument("cgns", help="対象の CGNS ファイルパス")
    p_inspect.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_inspect.set_defaults(func=_handle_inspect)

    p_run = subparsers.add_parser(
        "run",
        help="GUI を介さずヘッドレスでソルバーを実行する",
    )
    p_run.add_argument("solver", help="ソルバー名またはフォルダ ID（例: Nays2DH, NaysMini）")
    p_run.add_argument("cgns", help="入力 CGNS ファイルパス（例: Case1.cgn）")
    p_run.add_argument(
        "--python",
        help="Python ソルバー実行時に使う Python 実行ファイル（既定: 現在の uv 環境）",
    )
    p_run.set_defaults(func=_handle_run)

    return parser


def main(argv: list[str] | None = None) -> int:
    """CLI のメインエントリポイント。"""
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return int(args.func(args))
    except Exception as exc:  # noqa: BLE001 - CLI 利用者向けに簡潔なエラーを標準エラーへ出す
        print(f"エラー: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
