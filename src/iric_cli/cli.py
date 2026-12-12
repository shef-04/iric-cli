"""iRIC v4 をヘッドレス・CLI から操作するためのエントリポイント。"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any, Callable

from iric_cli import __version__
from iric_cli.bridge import (
    diagnose_environment,
    has_base_iterative_data,
    list_solvers,
    load_iric,
    run_solver_process,
)
from iric_cli.case_ops import (
    create_sample_case,
    estimate_runtime,
    parse_key_value_pairs,
    parse_solver_definition,
    read_conditions,
    summarize_results,
    update_conditions,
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
    iric_root = Path(args.iric_root) if args.iric_root else None
    result = run_solver_process(
        args.solver,
        Path(args.cgns),
        iric_root=iric_root,
        python_bin=args.python,
        capture_output=bool(args.json),
    )

    if args.json:
        payload = {
            "solver": result["solver"],
            "kind": result["kind"],
            "file": result["file"],
            "returncode": result["returncode"],
            "elapsed_sec": round(result["elapsed_sec"], 4),
        }
        print(json.dumps(payload, ensure_ascii=False, indent=2))
        return int(result["returncode"])

    print(
        f"[iric-cli] 計算完了: 実測 {result['elapsed_sec']:.3f} 秒 "
        f"(returncode={result['returncode']})"
    )
    return int(result["returncode"])


def _handle_estimate(args: argparse.Namespace) -> int:
    """estimate サブコマンドを実行し、静的試算＋ショートラン外挿で計算時間を見積もる。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    report = estimate_runtime(
        args.solver,
        Path(args.cgns),
        dry_steps=args.dry_steps,
        safety_factor=args.safety_factor,
        iric_root=iric_root,
        python_bin=args.python,
    )

    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
        return 0

    st = report["static"]
    d1, d2 = report["dry_runs"]
    print(f"対象ファイル      : {report['file']}")
    print(f"対象ソルバー      : {report['solver']}")
    print(f"格子規模          : Nodes={st['node_count']}, Cells={st['cell_count']}")
    print(
        f"計算条件          : etime={st['etime']}s, dt={st['dt']}s, "
        f"tuk={st['tuk']}s (総ステップ数={st['total_steps']}, 出力回数={st['expected_outputs']})"
    )
    print(f"負荷指標          : {st['cell_steps']:,} cell-steps")
    print(
        f"ショートラン実測  : {d1['steps']} steps -> {d1['elapsed_sec']:.3f}s / "
        f"{d2['steps']} steps -> {d2['elapsed_sec']:.3f}s"
    )
    print(
        f"推定単価 / 初期負荷: {report['estimated_per_step_ms']:.3f} ms/step "
        f"(初期オーバーヘッド {report['estimated_init_sec']:.3f}s)"
    )
    print(
        f"予測計算時間      : {report['estimated_sec']:.3f} 秒 "
        f"(安全率 {report['safety_factor']}x 適用: {report['estimated_with_margin_sec']:.3f} 秒)"
    )
    return 0


def _handle_init_case(args: argparse.Namespace) -> int:
    """init-case サブコマンドを実行し、検証用 CGNS ケースを生成する。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    calc_schema = parse_solver_definition(args.solver, iric_root)["calculation_conditions"]
    overrides = parse_key_value_pairs(args.set, calc_schema)
    summary = create_sample_case(
        Path(args.cgns),
        solver_name=args.solver,
        ni=args.ni,
        nj=args.nj,
        length=args.length,
        width=args.width,
        slope=args.slope,
        overrides=overrides,
        iric_root=iric_root,
    )

    if args.json:
        print(json.dumps(summary, ensure_ascii=False, indent=2))
        return 0

    print(f"生成ファイル  : {summary['file']}")
    print(f"対象ソルバー  : {summary['solver']}")
    print(f"格子サイズ    : {summary['grid_size']} (Nodes={summary['node_count']}, Cells={summary['cell_count']})")
    print(f"水路形状      : length={summary['channel_length']}, width={summary['channel_width']}, slope={summary['slope']}")
    print(f"初期条件件数  : {len(summary['conditions'])}")
    return 0


def _handle_cond_get(args: argparse.Namespace) -> int:
    """cond-get サブコマンドを実行し、計算条件を表示する。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    result = read_conditions(
        Path(args.cgns),
        solver_name=args.solver,
        keys=args.key,
        iric_root=iric_root,
    )

    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0

    print(f"CGNS ファイル : {result['file']}")
    print(f"対象ソルバー  : {result['solver']}")
    for key, val in result["conditions"].items():
        print(f"  {key:<16} = {val}")
    if result["missing"]:
        print(f"未設定/未検出 : {', '.join(result['missing'])}")
    return 0


def _handle_cond_set(args: argparse.Namespace) -> int:
    """cond-set サブコマンドを実行し、計算条件を上書きする。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    calc_schema = (
        parse_solver_definition(args.solver, iric_root)["calculation_conditions"]
        if args.solver
        else None
    )
    updates = parse_key_value_pairs(args.set, calc_schema)
    result = update_conditions(
        Path(args.cgns),
        updates=updates,
        solver_name=args.solver,
        iric_root=iric_root,
    )

    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0

    print(f"更新ファイル  : {result['file']}")
    for key, val in result["updated"].items():
        print(f"  {key:<16} <- {val}")
    return 0


def _handle_result(args: argparse.Namespace) -> int:
    """result サブコマンドを実行し、計算結果サマリを表示する。"""
    iric_root = Path(args.iric_root) if args.iric_root else None
    summary = summarize_results(
        Path(args.cgns),
        step=args.step,
        variables=args.var,
        iric_root=iric_root,
    )

    if args.json:
        print(json.dumps(summary, ensure_ascii=False, indent=2))
        return 0

    print(f"CGNS ファイル     : {summary['file']}")
    print(f"計算結果ステップ数: {summary['solution_count']}")
    if summary["step"] is None:
        return 0
    print(f"対象ステップ      : {summary['step']} (time={summary['time']})")
    for var_name, stats in summary["variables"].items():
        print(
            f"  {var_name:<16} min={stats['min']:.6g}, "
            f"max={stats['max']:.6g}, mean={stats['mean']:.6g}"
        )
    return 0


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
    p_run.add_argument("--json", action="store_true", help="実行結果と実測秒数を JSON 形式で出力する")
    p_run.set_defaults(func=_handle_run)

    p_estimate = subparsers.add_parser(
        "estimate",
        help="静的パラメータ試算とショートラン実測外挿により計算時間を予測する",
    )
    p_estimate.add_argument("solver", help="ソルバー名またはフォルダ ID（例: Nays2DH, NaysMini）")
    p_estimate.add_argument("cgns", help="対象 CGNS ファイルパス（例: Case1.cgn）")
    p_estimate.add_argument(
        "--dry-steps",
        type=int,
        default=300,
        help="ショートラン外挿時の最大テストステップ数（既定: 300）",
    )
    p_estimate.add_argument(
        "--safety-factor",
        type=float,
        default=1.3,
        help="反復収束変動を考慮した安全率（既定: 1.3）",
    )
    p_estimate.add_argument(
        "--python",
        help="Python ソルバー実行時に使う Python 実行ファイル（既定: 現在の uv 環境）",
    )
    p_estimate.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_estimate.set_defaults(func=_handle_estimate)

    p_init = subparsers.add_parser(
        "init-case",
        help="ソルバー定義に基づく検証用 2D サンプル CGNS ケースを生成する",
    )
    p_init.add_argument("cgns", help="出力先 CGNS ファイルパス")
    p_init.add_argument("--solver", default="NaysMini", help="対象ソルバー名（既定: NaysMini）")
    p_init.add_argument("--ni", type=int, default=11, help="流下方向格子点数（既定: 11）")
    p_init.add_argument("--nj", type=int, default=5, help="横断方向格子点数（既定: 5）")
    p_init.add_argument("--length", type=float, default=10.0, help="水路長 (m)（既定: 10.0）")
    p_init.add_argument("--width", type=float, default=1.0, help="水路幅 (m)（既定: 1.0）")
    p_init.add_argument("--slope", type=float, default=0.001, help="河床勾配（既定: 0.001）")
    p_init.add_argument(
        "--set",
        action="append",
        metavar="KEY=VALUE",
        help="既定の計算条件を上書きする（複数指定可）",
    )
    p_init.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_init.set_defaults(func=_handle_init_case)

    p_cond_get = subparsers.add_parser(
        "cond-get",
        help="CGNS ファイルから計算条件を読み取って表示する",
    )
    p_cond_get.add_argument("cgns", help="対象の CGNS ファイルパス")
    p_cond_get.add_argument("--solver", default="NaysMini", help="定義参照ソルバー名（既定: NaysMini）")
    p_cond_get.add_argument(
        "--key",
        action="append",
        help="取得したい計算条件キー（未指定時は definition.xml の全項目）",
    )
    p_cond_get.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_cond_get.set_defaults(func=_handle_cond_get)

    p_cond_set = subparsers.add_parser(
        "cond-set",
        help="CGNS ファイルの計算条件を直接書き換える",
    )
    p_cond_set.add_argument("cgns", help="対象の CGNS ファイルパス")
    p_cond_set.add_argument("--solver", help="型解決に使う定義参照ソルバー名（任意）")
    p_cond_set.add_argument(
        "--set",
        action="append",
        required=True,
        metavar="KEY=VALUE",
        help="更新する計算条件（複数指定可）",
    )
    p_cond_set.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_cond_set.set_defaults(func=_handle_cond_set)

    p_result = subparsers.add_parser(
        "result",
        help="計算結果ステップ・節点変数の統計サマリ (min/max/mean) を抽出する",
    )
    p_result.add_argument("cgns", help="対象の CGNS ファイルパス")
    p_result.add_argument("--step", type=int, help="対象ステップ番号（既定: 最終ステップ）")
    p_result.add_argument(
        "--var",
        action="append",
        help="抽出する節点変数名（複数指定可、未指定時は主要変数を自動探索）",
    )
    p_result.add_argument("--json", action="store_true", help="JSON 形式で出力する")
    p_result.set_defaults(func=_handle_result)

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
