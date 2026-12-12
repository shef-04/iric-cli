"""iRIC CGNS ファイルおよびソルバー定義 (definition.xml) の操作モジュール。"""

from __future__ import annotations

import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any

import numpy as np

from iric_cli.bridge import (
    find_solver,
    has_base_iterative_data,
    load_iric,
    resolve_iric_root,
)

# 結果サマリで既定探索する代表的な節点変数名
DEFAULT_RESULT_VARIABLES = (
    "Depth",
    "WaterSurface",
    "VelocityX",
    "VelocityY",
    "Vorticity",
)


def _local_tag(element: ET.Element) -> str:
    """XML 名前空間を除いたローカルタグ名を返す。"""
    return element.tag.split("}", 1)[-1]


def _coerce_value(raw: str, value_type: str | None = None) -> Any:
    """文字列を指定型（または自動推論）で int / float / str に変換する。"""
    if value_type == "integer":
        return int(float(raw))
    if value_type == "real":
        return float(raw)
    if value_type == "string":
        return str(raw)

    # スキーマ未指定時は int -> float -> str の順で安全に変換する
    stripped = raw.strip()
    try:
        if stripped.startswith(("+", "-")):
            digits = stripped[1:]
        else:
            digits = stripped
        if digits.isdigit():
            return int(stripped)
    except Exception:  # noqa: BLE001
        pass

    try:
        return float(stripped)
    except ValueError:
        return raw


def _parse_definition_items(
    section: ET.Element | None,
    *,
    include_position: bool,
) -> dict[str, dict[str, Any]]:
    """セクション配下の <Item> 要素を走査してスキーマ辞書を構築する。"""
    if section is None:
        return {}

    items: dict[str, dict[str, Any]] = {}
    for elem in section.iter():
        if _local_tag(elem) != "Item":
            continue
        name = elem.attrib.get("name")
        if not name:
            continue

        definition = next(
            (child for child in elem if _local_tag(child) == "Definition"),
            None,
        )
        if definition is None:
            continue

        value_type = definition.attrib.get("valueType", "real")
        raw_default = definition.attrib.get("default")
        entry: dict[str, Any] = {
            "name": name,
            "caption": elem.attrib.get("caption", ""),
            "value_type": value_type,
            "default": raw_default,
        }
        if include_position:
            entry["position"] = definition.attrib.get("position", "node")

        items[name] = entry
    return items


def parse_solver_definition(
    solver_name: str,
    iric_root: Path | None = None,
) -> dict[str, Any]:
    """対象ソルバーの definition.xml を解析して計算条件と格子属性スキーマを返す。"""
    resolved_root = resolve_iric_root(iric_root)
    solver = find_solver(solver_name, resolved_root)
    def_path = Path(solver["executable_path"]).parent / "definition.xml"
    if not def_path.is_file():
        raise FileNotFoundError(f"definition.xml が見つかりません: {def_path}")

    root = ET.parse(def_path).getroot()
    calc_section = next(
        (child for child in root if _local_tag(child) == "CalculationCondition"),
        None,
    )
    grid_section = next(
        (child for child in root if _local_tag(child) == "GridRelatedCondition"),
        None,
    )

    return {
        "solver": solver,
        "definition_path": str(def_path),
        "calculation_conditions": _parse_definition_items(
            calc_section,
            include_position=False,
        ),
        "grid_conditions": _parse_definition_items(
            grid_section,
            include_position=True,
        ),
    }


def parse_key_value_pairs(
    pairs: list[str] | None,
    calc_schema: dict[str, dict[str, Any]] | None = None,
) -> dict[str, Any]:
    """KEY=VALUE 形式の引数リストをパースして辞書に変換する。"""
    parsed: dict[str, Any] = {}
    if not pairs:
        return parsed

    schema = calc_schema or {}
    for pair in pairs:
        if "=" not in pair:
            raise ValueError(f"KEY=VALUE 形式で指定してください: {pair}")
        key, raw_value = pair.split("=", 1)
        key = key.strip()
        if not key:
            raise ValueError(f"キー名が空です: {pair}")

        value_type = schema[key]["value_type"] if key in schema else None
        parsed[key] = _coerce_value(raw_value, value_type)
    return parsed


def _write_calc_condition(iric: Any, fid: int, key: str, value: Any, value_type: str | None) -> None:
    """型に応じた iric API で計算条件を書き込む。"""
    if value_type == "integer" or (value_type is None and isinstance(value, int) and not isinstance(value, bool)):
        iric.cg_iRIC_Write_Integer(fid, key, int(value))
    elif value_type == "real" or (value_type is None and isinstance(value, float)):
        iric.cg_iRIC_Write_Real(fid, key, float(value))
    else:
        iric.cg_iRIC_Write_String(fid, key, str(value))


def _read_calc_condition(iric: Any, fid: int, key: str, value_type: str | None) -> Any:
    """型に応じた iric API で計算条件を読み取る。"""
    if value_type == "integer":
        return iric.cg_iRIC_Read_Integer(fid, key)
    if value_type == "real":
        return iric.cg_iRIC_Read_Real(fid, key)
    if value_type == "string":
        return iric.cg_iRIC_Read_String(fid, key)

    # スキーマ不明時は実数・整数・文字列の順で試行する
    for reader in (
        iric.cg_iRIC_Read_Real,
        iric.cg_iRIC_Read_Integer,
        iric.cg_iRIC_Read_String,
    ):
        try:
            return reader(fid, key)
        except Exception:  # noqa: BLE001 - 型判定のためのフォールバック試行
            continue
    raise KeyError(f"計算条件 '{key}' を読み取れませんでした。")


def create_sample_case(
    cgns_path: Path,
    solver_name: str = "NaysMini",
    ni: int = 11,
    nj: int = 5,
    length: float = 10.0,
    width: float = 1.0,
    slope: float = 0.001,
    overrides: dict[str, Any] | None = None,
    iric_root: Path | None = None,
) -> dict[str, Any]:
    """検証用の 2D 構造格子 CGNS サンプルケースを生成する。"""
    if ni < 2 or nj < 2:
        raise ValueError("格子サイズ ni, nj は 2 以上を指定してください。")

    resolved_root = resolve_iric_root(iric_root)
    schema = parse_solver_definition(solver_name, resolved_root)
    calc_schema = schema["calculation_conditions"]
    grid_schema = schema["grid_conditions"]

    # 計算条件は definition.xml のデフォルト値に対して overrides を上書きする
    conditions: dict[str, Any] = {}
    for key, item in calc_schema.items():
        if item["default"] is not None:
            conditions[key] = _coerce_value(str(item["default"]), item["value_type"])

    if overrides:
        for key, val in overrides.items():
            value_type = calc_schema[key]["value_type"] if key in calc_schema else None
            conditions[key] = _coerce_value(str(val), value_type)

    target_path = cgns_path.resolve()
    target_path.parent.mkdir(parents=True, exist_ok=True)
    if target_path.exists():
        target_path.unlink()

    iric = load_iric(resolved_root)
    fid = iric.cg_iRIC_Open(str(target_path), iric.IRIC_MODE_WRITE)
    try:
        for key, value in conditions.items():
            value_type = calc_schema[key]["value_type"] if key in calc_schema else None
            _write_calc_condition(iric, fid, key, value, value_type)

        # Fortran オーダー (idx = i + ni * j) で 2D 矩形水路の格子座標を生成する
        node_count = ni * nj
        cell_count = (ni - 1) * (nj - 1)
        x = np.zeros(node_count, dtype=np.float64)
        y = np.zeros(node_count, dtype=np.float64)
        for j in range(nj):
            y_val = (width * j) / (nj - 1)
            for i in range(ni):
                idx = i + ni * j
                x[idx] = (length * i) / (ni - 1)
                y[idx] = y_val

        iric.cg_iRIC_Write_Grid2d_Coords(fid, ni, nj, x, y)

        # 格子関連属性を書き込む（Elevation は一様勾配の河床高を設定）
        for key, item in grid_schema.items():
            position = item["position"]
            value_type = item["value_type"]
            raw_default = item["default"]

            if position == "node" and value_type == "real":
                if key.lower() == "elevation":
                    arr = (length - x) * slope
                else:
                    try:
                        fill_val = float(raw_default) if raw_default is not None else 0.0
                    except ValueError:
                        fill_val = 0.0
                    arr = np.full(node_count, fill_val, dtype=np.float64)
                iric.cg_iRIC_Write_Grid_Real_Node(fid, key, arr)
            elif position == "node" and value_type == "integer":
                try:
                    fill_int = int(float(raw_default)) if raw_default is not None else 0
                except ValueError:
                    fill_int = 0
                arr_int = np.full(node_count, fill_int, dtype=np.int32)
                iric.cg_iRIC_Write_Grid_Integer_Node(fid, key, arr_int)
            elif position == "cell" and value_type == "real":
                try:
                    fill_val = float(raw_default) if raw_default is not None else 0.0
                except ValueError:
                    fill_val = 0.0
                arr = np.full(cell_count, fill_val, dtype=np.float64)
                iric.cg_iRIC_Write_Grid_Real_Cell(fid, key, arr)
            elif position == "cell" and value_type == "integer":
                try:
                    fill_int = int(float(raw_default)) if raw_default is not None else 0
                except ValueError:
                    fill_int = 0
                arr_int = np.full(cell_count, fill_int, dtype=np.int32)
                iric.cg_iRIC_Write_Grid_Integer_Cell(fid, key, arr_int)
    finally:
        iric.cg_iRIC_Close(fid)

    return {
        "file": str(target_path),
        "solver": schema["solver"]["name"],
        "grid_size": [ni, nj],
        "node_count": ni * nj,
        "cell_count": (ni - 1) * (nj - 1),
        "channel_length": length,
        "channel_width": width,
        "slope": slope,
        "conditions": conditions,
    }


def read_conditions(
    cgns_path: Path,
    solver_name: str = "NaysMini",
    keys: list[str] | None = None,
    iric_root: Path | None = None,
) -> dict[str, Any]:
    """CGNS ファイルから計算条件を読み取って返す。"""
    resolved_path = cgns_path.resolve()
    if not resolved_path.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {resolved_path}")

    resolved_root = resolve_iric_root(iric_root)
    calc_schema = parse_solver_definition(solver_name, resolved_root)["calculation_conditions"]
    target_keys = keys if keys else list(calc_schema.keys())

    iric = load_iric(resolved_root)
    fid = iric.cg_iRIC_Open(str(resolved_path), iric.IRIC_MODE_READ)
    try:
        values: dict[str, Any] = {}
        missing: list[str] = []
        for key in target_keys:
            value_type = calc_schema[key]["value_type"] if key in calc_schema else None
            try:
                values[key] = _read_calc_condition(iric, fid, key, value_type)
            except Exception:  # noqa: BLE001 - 未定義条件の有無を分離して報告する
                missing.append(key)
        return {
            "file": str(resolved_path),
            "solver": solver_name,
            "conditions": values,
            "missing": missing,
        }
    finally:
        iric.cg_iRIC_Close(fid)


def update_conditions(
    cgns_path: Path,
    updates: dict[str, Any],
    solver_name: str | None = None,
    iric_root: Path | None = None,
) -> dict[str, Any]:
    """CGNS ファイルの計算条件を指定値で上書き更新する。"""
    if not updates:
        raise ValueError("更新する条件が指定されていません。--set KEY=VALUE を指定してください。")

    resolved_path = cgns_path.resolve()
    if not resolved_path.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {resolved_path}")

    resolved_root = resolve_iric_root(iric_root)
    calc_schema = (
        parse_solver_definition(solver_name, resolved_root)["calculation_conditions"]
        if solver_name
        else {}
    )

    iric = load_iric(resolved_root)
    fid = iric.cg_iRIC_Open(str(resolved_path), iric.IRIC_MODE_MODIFY)
    try:
        applied: dict[str, Any] = {}
        for key, raw_val in updates.items():
            value_type = calc_schema[key]["value_type"] if key in calc_schema else None
            coerced = _coerce_value(str(raw_val), value_type)
            _write_calc_condition(iric, fid, key, coerced, value_type)
            applied[key] = coerced

        return {
            "file": str(resolved_path),
            "updated": applied,
        }
    finally:
        iric.cg_iRIC_Close(fid)


def summarize_results(
    cgns_path: Path,
    step: int | None = None,
    variables: list[str] | None = None,
    iric_root: Path | None = None,
) -> dict[str, Any]:
    """CGNS ファイルの計算結果（指定ステップの統計サマリ）を抽出する。"""
    resolved_path = cgns_path.resolve()
    if not resolved_path.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {resolved_path}")

    resolved_root = resolve_iric_root(iric_root)
    iric = load_iric(resolved_root)

    if not has_base_iterative_data(resolved_path, resolved_root):
        return {
            "file": str(resolved_path),
            "solution_count": 0,
            "step": None,
            "time": None,
            "variables": {},
        }

    fid = iric.cg_iRIC_Open(str(resolved_path), iric.IRIC_MODE_READ)
    try:
        sol_count = int(iric.cg_iRIC_Read_Sol_Count(fid))
        if sol_count <= 0:
            return {
                "file": str(resolved_path),
                "solution_count": 0,
                "step": None,
                "time": None,
                "variables": {},
            }

        target_step = step if step is not None else sol_count
        if target_step < 1 or target_step > sol_count:
            raise ValueError(
                f"ステップ番号が範囲外です: {target_step} (有効範囲: 1..{sol_count})"
            )

        try:
            sol_time = float(iric.cg_iRIC_Read_Sol_Time(fid, target_step))
        except Exception:  # noqa: BLE001 - 反復計算など時刻未記録ケースに備える
            sol_time = None

        target_vars = variables if variables else list(DEFAULT_RESULT_VARIABLES)
        var_stats: dict[str, dict[str, float]] = {}
        for var_name in target_vars:
            try:
                arr = np.asarray(
                    iric.cg_iRIC_Read_Sol_Node_Real(fid, target_step, var_name),
                    dtype=np.float64,
                )
            except Exception:  # noqa: BLE001 - 存在しない変数名はスキップする
                continue

            if arr.size == 0:
                continue
            var_stats[var_name] = {
                "min": float(np.min(arr)),
                "max": float(np.max(arr)),
                "mean": float(np.mean(arr)),
            }

        return {
            "file": str(resolved_path),
            "solution_count": sol_count,
            "step": target_step,
            "time": sol_time,
            "variables": var_stats,
        }
    finally:
        iric.cg_iRIC_Close(fid)
