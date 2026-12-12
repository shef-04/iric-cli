"""iRIC CGNS ファイルおよびソルバー定義 (definition.xml) の操作モジュール。"""

from __future__ import annotations

import shutil
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any

import numpy as np

from iric_cli.bridge import (
    find_solver,
    has_base_iterative_data,
    load_iric,
    resolve_iric_root,
    run_solver_process,
)

# 結果サマリで既定探索する代表的な節点変数名（NaysMini / Nays2DH 等）
DEFAULT_RESULT_VARIABLES = (
    "Depth",
    "WaterSurface",
    "VelocityX",
    "VelocityY",
    "Vorticity",
    "Depth(m)",
    "WaterSurfaceElevation(m)",
    "Velocity(ms-1)X",
    "Velocity(ms-1)Y",
    "Elevation(m)",
    "FroudeNumber",
    "ShearStress(Nm-2)",
    "Vorticity(s-1)",
)

# Functional（時系列境界条件）へ透過的にマップする仮想条件キー
VIRTUAL_HYDRO_KEYS = ("etime", "discharge", "water_level")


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
    digits = stripped[1:] if stripped.startswith(("+", "-")) else stripped
    if digits.isdigit():
        return int(stripped)

    try:
        return float(stripped)
    except ValueError:
        return raw


def _safe_numeric_default(raw_default: str | None, value_type: str) -> int | float:
    """definition.xml の default 属性から安全に初期数値を取り出す。"""
    if raw_default is None:
        return 0 if value_type == "integer" else 0.0
    try:
        if value_type == "integer":
            return int(float(raw_default))
        return float(raw_default)
    except ValueError:
        # "max" のような非数値キーワードは 0 で初期化する
        return 0 if value_type == "integer" else 0.0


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

        condition_type = definition.attrib.get("conditionType", "constant")
        value_type = definition.attrib.get("valueType", "real")
        raw_default = definition.attrib.get("default")
        entry: dict[str, Any] = {
            "name": name,
            "caption": elem.attrib.get("caption", ""),
            "condition_type": condition_type,
            "value_type": value_type,
            "default": raw_default,
        }
        if condition_type == "functional":
            param_elem = next(
                (child for child in definition if _local_tag(child) == "Parameter"),
                None,
            )
            entry["parameter_name"] = (
                param_elem.attrib.get("name") if param_elem is not None else None
            )
            entry["value_names"] = [
                child.attrib["name"]
                for child in definition
                if _local_tag(child) == "Value" and child.attrib.get("name")
            ]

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

        item = schema.get(key)
        value_type = (
            item["value_type"]
            if item and item.get("condition_type") != "functional"
            else None
        )
        parsed[key] = _coerce_value(raw_value, value_type)
    return parsed


def _write_calc_condition(
    iric: Any,
    fid: int,
    key: str,
    value: Any,
    value_type: str | None,
) -> None:
    """型に応じた iric API で計算条件を書き込む。"""
    if value_type == "integer" or (
        value_type is None and isinstance(value, int) and not isinstance(value, bool)
    ):
        iric.cg_iRIC_Write_Integer(fid, key, int(value))
    elif value_type == "real" or (value_type is None and isinstance(value, float)):
        iric.cg_iRIC_Write_Real(fid, key, float(value))
    else:
        iric.cg_iRIC_Write_String(fid, key, str(value))


def _read_calc_condition(
    iric: Any,
    fid: int,
    key: str,
    value_type: str | None,
) -> Any:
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


def _write_functional_default(
    iric: Any,
    fid: int,
    key: str,
    item: dict[str, Any],
    *,
    etime_val: float,
    discharge_val: float,
    water_level_val: float,
) -> None:
    """Functional 型計算条件の初期配列を書き込む。"""
    param_name = item.get("parameter_name")
    value_names: list[str] = item.get("value_names", [])

    if key == "discharge_waterlevel" or param_name == "time":
        times = np.array([0.0, etime_val], dtype=np.float64)
        iric.cg_iRIC_Write_FunctionalWithName(fid, key, param_name or "time", times)
        for vname in value_names:
            val = water_level_val if "water" in vname.lower() else discharge_val
            arr = np.array([val, val], dtype=np.float64)
            iric.cg_iRIC_Write_FunctionalWithName(fid, key, vname, arr)
        return

    if param_name and value_names:
        params = np.array([0.1, 1.0], dtype=np.float64)
        iric.cg_iRIC_Write_FunctionalWithName(fid, key, param_name, params)
        for vname in value_names:
            # 粒径加積分布などのダミー値は単調非減少 (0 -> 100) に設定する
            arr = np.array([0.0, 100.0], dtype=np.float64)
            iric.cg_iRIC_Write_FunctionalWithName(fid, key, vname, arr)
        return

    # 名前なし functional（discharge_t 等）
    params = np.array([0.0, etime_val], dtype=np.float64)
    vals = np.array([0.0, 0.0], dtype=np.float64)
    iric.cg_iRIC_Write_Functional(fid, key, params, vals)


def _write_grid_attributes(
    iric: Any,
    fid: int,
    grid_schema: dict[str, dict[str, Any]],
    ni: int,
    nj: int,
    length: float,
    slope: float,
    x_coords: np.ndarray,
) -> None:
    """GridRelatedCondition に定義された節点・セル・面属性を書き込む。"""
    node_count = ni * nj
    cell_count = (ni - 1) * (nj - 1)
    size_by_pos = {
        "node": node_count,
        "cell": cell_count,
        "iface": ni * (nj - 1),
        "jface": (ni - 1) * nj,
    }
    writers = {
        ("node", "real"): iric.cg_iRIC_Write_Grid_Real_Node,
        ("node", "integer"): iric.cg_iRIC_Write_Grid_Integer_Node,
        ("cell", "real"): iric.cg_iRIC_Write_Grid_Real_Cell,
        ("cell", "integer"): iric.cg_iRIC_Write_Grid_Integer_Cell,
        ("iface", "real"): iric.cg_iRIC_Write_Grid_Real_IFace,
        ("iface", "integer"): iric.cg_iRIC_Write_Grid_Integer_IFace,
        ("jface", "real"): iric.cg_iRIC_Write_Grid_Real_JFace,
        ("jface", "integer"): iric.cg_iRIC_Write_Grid_Integer_JFace,
    }

    for key, item in grid_schema.items():
        position = item.get("position", "node")
        value_type = item.get("value_type", "real")
        writer = writers.get((position, value_type))
        count = size_by_pos.get(position)
        if writer is None or count is None:
            continue

        if position == "node" and value_type == "real" and key.lower().startswith("elevation"):
            # 下流端 (x=length) を基準 0m とし、上流へ向かって slope 勾配で上げる
            arr = (length - x_coords) * slope
        else:
            fill_val = _safe_numeric_default(item.get("default"), value_type)
            dtype = np.int32 if value_type == "integer" else np.float64
            arr = np.full(count, fill_val, dtype=dtype)
        writer(fid, key, arr)


def _read_discharge_waterlevel(iric: Any, fid: int) -> dict[str, Any] | None:
    """discharge_waterlevel (Functional) の概要を読み取る。"""
    try:
        times = np.asarray(
            iric.cg_iRIC_Read_FunctionalWithName(fid, "discharge_waterlevel", "time"),
            dtype=np.float64,
        )
    except Exception:  # noqa: BLE001 - ソルバーによっては存在しないため None を返す
        return None

    info: dict[str, Any] = {"time": times}
    for vname in ("discharge", "water_level"):
        try:
            info[vname] = np.asarray(
                iric.cg_iRIC_Read_FunctionalWithName(fid, "discharge_waterlevel", vname),
                dtype=np.float64,
            )
        except Exception:  # noqa: BLE001
            pass
    return info


def _update_discharge_waterlevel(
    iric: Any,
    fid: int,
    *,
    etime: float | None = None,
    discharge: float | None = None,
    water_level: float | None = None,
) -> dict[str, Any]:
    """discharge_waterlevel の時刻終端・流量・水位配列を上書き更新する。"""
    current = _read_discharge_waterlevel(iric, fid)
    if current is None:
        times = np.array([0.0, etime if etime is not None else 10.0], dtype=np.float64)
        q_arr = np.full(2, discharge if discharge is not None else 0.05, dtype=np.float64)
        wl_arr = np.full(2, water_level if water_level is not None else 0.0, dtype=np.float64)
    else:
        times = current["time"].copy()
        q_arr = current.get("discharge", np.full_like(times, 0.05)).copy()
        wl_arr = current.get("water_level", np.zeros_like(times)).copy()

    updated: dict[str, Any] = {}
    if etime is not None:
        new_etime = float(etime)
        if new_etime <= 0:
            raise ValueError(f"etime は正の値を指定してください: {etime}")
        orig_end = float(times[-1]) if times.size > 0 else 0.0
        if times.size >= 2 and orig_end > 0:
            # 既存ハイドログラフの配列長を保ったまま終了時刻をスケーリングする
            times = times * (new_etime / orig_end)
        else:
            times = np.linspace(0.0, new_etime, max(2, times.size), dtype=np.float64)
        updated["etime"] = new_etime

    if discharge is not None:
        q_arr[:] = float(discharge)
        updated["discharge"] = float(discharge)

    if water_level is not None:
        wl_arr[:] = float(water_level)
        updated["water_level"] = float(water_level)

    iric.cg_iRIC_Write_FunctionalWithName(fid, "discharge_waterlevel", "time", times)
    iric.cg_iRIC_Write_FunctionalWithName(fid, "discharge_waterlevel", "discharge", q_arr)
    iric.cg_iRIC_Write_FunctionalWithName(fid, "discharge_waterlevel", "water_level", wl_arr)
    return updated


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

    # 定数条件と Functional 条件を分離して管理する
    const_schema = {
        k: v for k, v in calc_schema.items() if v.get("condition_type") != "functional"
    }
    func_schema = {
        k: v for k, v in calc_schema.items() if v.get("condition_type") == "functional"
    }

    conditions: dict[str, Any] = {}
    for key, item in const_schema.items():
        if item["default"] is not None:
            conditions[key] = _coerce_value(str(item["default"]), item["value_type"])

    override_map = dict(overrides) if overrides else {}
    for key, val in override_map.items():
        if key in const_schema or key not in VIRTUAL_HYDRO_KEYS:
            value_type = const_schema[key]["value_type"] if key in const_schema else None
            conditions[key] = _coerce_value(str(val), value_type)

    # Functional（ハイドログラフ等）用の代表値を決定
    etime_val = float(override_map.get("etime", conditions.get("etime", 10.0)))
    discharge_val = float(
        override_map.get("discharge", override_map.get("qp", conditions.get("qp", 0.05)))
    )
    water_level_val = float(override_map.get("water_level", 0.0))

    target_path = cgns_path.resolve()
    target_path.parent.mkdir(parents=True, exist_ok=True)
    if target_path.exists():
        target_path.unlink()

    iric = load_iric(resolved_root)
    fid = iric.cg_iRIC_Open(str(target_path), iric.IRIC_MODE_WRITE)
    try:
        for key, value in conditions.items():
            value_type = const_schema[key]["value_type"] if key in const_schema else None
            _write_calc_condition(iric, fid, key, value, value_type)

        for key, item in func_schema.items():
            _write_functional_default(
                iric,
                fid,
                key,
                item,
                etime_val=etime_val,
                discharge_val=discharge_val,
                water_level_val=water_level_val,
            )

        # Fortran オーダー (idx = i + ni * j) で 2D 矩形水路の格子座標を生成する
        node_count = ni * nj
        x = np.zeros(node_count, dtype=np.float64)
        y = np.zeros(node_count, dtype=np.float64)
        for j in range(nj):
            y_val = (width * j) / (nj - 1)
            for i in range(ni):
                idx = i + ni * j
                x[idx] = (length * i) / (ni - 1)
                y[idx] = y_val

        iric.cg_iRIC_Write_Grid2d_Coords(fid, ni, nj, x, y)
        _write_grid_attributes(iric, fid, grid_schema, ni, nj, length, slope, x)
    finally:
        iric.cg_iRIC_Close(fid)

    reported_conditions = dict(conditions)
    if "discharge_waterlevel" in func_schema:
        reported_conditions["etime"] = etime_val
        reported_conditions["discharge"] = discharge_val
        reported_conditions["water_level"] = water_level_val

    return {
        "file": str(target_path),
        "solver": schema["solver"]["name"],
        "grid_size": [ni, nj],
        "node_count": ni * nj,
        "cell_count": (ni - 1) * (nj - 1),
        "channel_length": length,
        "channel_width": width,
        "slope": slope,
        "conditions": reported_conditions,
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
    const_keys = [
        k for k, v in calc_schema.items() if v.get("condition_type") != "functional"
    ]
    target_keys = keys if keys else const_keys

    iric = load_iric(resolved_root)
    fid = iric.cg_iRIC_Open(str(resolved_path), iric.IRIC_MODE_READ)
    try:
        values: dict[str, Any] = {}
        missing: list[str] = []

        # discharge_waterlevel がある場合は etime / discharge / water_level を補完できるよう取得
        hydro = _read_discharge_waterlevel(iric, fid)
        hydro_map: dict[str, float] = {}
        if hydro is not None:
            if hydro["time"].size > 0:
                hydro_map["etime"] = float(hydro["time"][-1])
            if "discharge" in hydro and hydro["discharge"].size > 0:
                hydro_map["discharge"] = float(hydro["discharge"][0])
            if "water_level" in hydro and hydro["water_level"].size > 0:
                hydro_map["water_level"] = float(hydro["water_level"][0])

        for key in target_keys:
            if key in hydro_map and key not in const_keys:
                values[key] = hydro_map[key]
                continue

            item = calc_schema.get(key)
            value_type = (
                item["value_type"]
                if item and item.get("condition_type") != "functional"
                else None
            )
            try:
                values[key] = _read_calc_condition(iric, fid, key, value_type)
            except Exception:  # noqa: BLE001 - 未定義条件の有無を分離して報告する
                if key in hydro_map:
                    values[key] = hydro_map[key]
                else:
                    missing.append(key)

        if not keys:
            for vkey, vval in hydro_map.items():
                values.setdefault(vkey, vval)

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
        hydro_updates: dict[str, float] = {}
        has_hydro = _read_discharge_waterlevel(iric, fid) is not None

        for key, raw_val in updates.items():
            item = calc_schema.get(key)
            is_const = bool(item and item.get("condition_type") != "functional")

            # 定数定義になく、discharge_waterlevel が存在するファイルの仮想キーは Functional を更新
            if not is_const and key in VIRTUAL_HYDRO_KEYS and (
                has_hydro or "discharge_waterlevel" in calc_schema
            ):
                hydro_updates[key] = float(raw_val)
                continue

            value_type = item["value_type"] if is_const else None
            coerced = _coerce_value(str(raw_val), value_type)
            _write_calc_condition(iric, fid, key, coerced, value_type)
            applied[key] = coerced

        if hydro_updates:
            applied.update(
                _update_discharge_waterlevel(
                    iric,
                    fid,
                    etime=hydro_updates.get("etime"),
                    discharge=hydro_updates.get("discharge"),
                    water_level=hydro_updates.get("water_level"),
                )
            )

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


def _read_estimation_params(
    iric: Any,
    cgns_path: Path,
    calc_schema: dict[str, dict[str, Any]],
) -> dict[str, Any]:
    """計算時間試算に必要な格子規模・時間刻み・総出力回数パラメータを読み取る。"""
    fid = iric.cg_iRIC_Open(str(cgns_path), iric.IRIC_MODE_READ)
    try:
        node_count = int(iric.cg_iRIC_Read_Grid_NodeCount(fid))
        cell_count = int(iric.cg_iRIC_Read_Grid_CellCount(fid))
        dt = float(iric.cg_iRIC_Read_Real(fid, "dt"))
        tuk = float(iric.cg_iRIC_Read_Real(fid, "tuk"))

        t_out_start = 0.0
        has_t_out_start = "t_out_start" in calc_schema
        if has_t_out_start:
            try:
                t_out_start = float(iric.cg_iRIC_Read_Real(fid, "t_out_start"))
            except Exception:  # noqa: BLE001
                has_t_out_start = False

        # etime は定数項目または discharge_waterlevel の時刻終端から取得する
        etime: float | None = None
        if "etime" in calc_schema and calc_schema["etime"].get("condition_type") != "functional":
            etime = float(iric.cg_iRIC_Read_Real(fid, "etime"))
        else:
            hydro = _read_discharge_waterlevel(iric, fid)
            if hydro is not None and hydro["time"].size > 0:
                etime = float(hydro["time"][-1])

        if etime is None:
            raise ValueError("計算終了時間 (etime または discharge_waterlevel) を読み取れませんでした。")
        if dt <= 0:
            raise ValueError(f"時間刻み dt が不正です: {dt}")

        total_steps = max(1, int(round(etime / dt)))
        effective_span = max(0.0, etime - t_out_start) if etime >= t_out_start else 0.0
        expected_outputs = (int(effective_span / tuk) + 1) if tuk > 0 and etime >= t_out_start else 0

        return {
            "node_count": node_count,
            "cell_count": cell_count,
            "dt": dt,
            "tuk": tuk,
            "t_out_start": t_out_start if has_t_out_start else None,
            "etime": etime,
            "total_steps": total_steps,
            "expected_outputs": expected_outputs,
            "cell_steps": cell_count * total_steps,
        }
    finally:
        iric.cg_iRIC_Close(fid)


def estimate_runtime(
    solver_name: str,
    cgns_path: Path,
    *,
    dry_steps: int = 300,
    safety_factor: float = 1.3,
    iric_root: Path | None = None,
    python_bin: str | None = None,
) -> dict[str, Any]:
    """静的パラメータ試算と 2 点ショートラン実測外挿を組み合わせて計算時間を見積もる。"""
    if dry_steps < 10:
        raise ValueError("dry_steps は 10 以上を指定してください。")
    if safety_factor < 1.0:
        raise ValueError("safety_factor は 1.0 以上を指定してください。")

    resolved_path = cgns_path.resolve()
    if not resolved_path.is_file():
        raise FileNotFoundError(f"CGNS ファイルが見つかりません: {resolved_path}")

    resolved_root = resolve_iric_root(iric_root)
    schema = parse_solver_definition(solver_name, resolved_root)
    calc_schema = schema["calculation_conditions"]
    iric = load_iric(resolved_root)

    static_info = _read_estimation_params(iric, resolved_path, calc_schema)
    total_steps = static_info["total_steps"]
    dt = static_info["dt"]
    orig_tuk = static_info["tuk"]

    # 短い 2 点 (N1, N2) のショートランで初期起動オーバーヘッドと 1 ステップ単価を分離する
    n2 = max(10, min(dry_steps, total_steps))
    n1 = max(2, n2 // 4)
    if n1 >= n2:
        n1 = max(1, n2 - 1)

    dry_results: list[dict[str, Any]] = []
    with tempfile.TemporaryDirectory(prefix="iric_estimate_") as tmp_dir:
        tmp_base = Path(tmp_dir)
        for idx, steps in enumerate((n1, n2), start=1):
            run_dir = tmp_base / f"dry_{idx}"
            run_dir.mkdir(parents=True, exist_ok=True)
            dry_cgns = run_dir / "Case1.cgn"
            shutil.copy2(resolved_path, dry_cgns)

            dry_etime = steps * dt
            dry_updates: dict[str, Any] = {
                "etime": dry_etime,
                "tuk": max(orig_tuk, dry_etime * 2.0),
            }
            if static_info["t_out_start"] is not None:
                dry_updates["t_out_start"] = dry_etime * 2.0

            update_conditions(
                dry_cgns,
                updates=dry_updates,
                solver_name=solver_name,
                iric_root=resolved_root,
            )

            proc = run_solver_process(
                solver_name,
                dry_cgns,
                iric_root=resolved_root,
                python_bin=python_bin,
                capture_output=True,
            )
            if proc["returncode"] != 0:
                detail = (proc["stderr"] or proc["stdout"] or "").strip()
                raise RuntimeError(
                    f"ショートラン (steps={steps}) が終了コード {proc['returncode']} で失敗しました。"
                    f"{f' 詳細: {detail}' if detail else ''}"
                )

            dry_results.append({"steps": steps, "elapsed_sec": proc["elapsed_sec"]})

    t1 = dry_results[0]["elapsed_sec"]
    t2 = dry_results[1]["elapsed_sec"]
    raw_slope = (t2 - t1) / max(1, n2 - n1)
    # ジッタ等で 2 点間の傾きが極端に小さく出た場合は N2 平均単価の 10% を下限とする
    t_step = max(raw_slope, (t2 / n2) * 0.1)
    t_init = max(0.0, t1 - n1 * t_step)

    estimated_sec = t_init + t_step * total_steps
    estimated_with_margin = estimated_sec * safety_factor

    return {
        "file": str(resolved_path),
        "solver": schema["solver"]["name"],
        "static": static_info,
        "dry_runs": dry_results,
        "estimated_init_sec": t_init,
        "estimated_per_step_ms": t_step * 1000.0,
        "estimated_sec": estimated_sec,
        "safety_factor": safety_factor,
        "estimated_with_margin_sec": estimated_with_margin,
    }
