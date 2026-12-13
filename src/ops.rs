//! CGNS 操作・条件読み書き・結果サマリ抽出・計算時間試算のビジネスロジック。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::Serialize;

use crate::env::{
    collect_dll_dirs, find_dll_location, get_sdk_paths, parse_solver_definition,
    resolve_python_interpreter, run_solver_process, CalculationItem, GridItem, REQUIRED_DLLS,
};
use crate::iric_ffi::{
    has_base_iterative_data, IricFile, IricLib, IRIC_MODE_MODIFY, IRIC_MODE_READ, IRIC_MODE_WRITE,
};

/// 結果サマリで既定探索する代表的な節点変数名（NaysMini / Nays2DH 等）
const DEFAULT_RESULT_VARIABLES: &[&str] = &[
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
    "ElevationChange(m)",
    "FroudeNumber",
    "ShieldsNumber",
    "ShearStress(Nm-2)",
    "Vorticity(s-1)",
    "BedloadFlux(m2s-1)X",
    "BedloadFlux(m2s-1)Y",
];

/// Functional（ハイドログラフ）へ透過マップする仮想計算条件キー
const VIRTUAL_HYDRO_KEYS: &[&str] = &["etime", "discharge", "water_level", "hydrograph"];

/// 型付きの計算条件値（JSON 出力時は数値・文字列をそのまま表現する）
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum CondValue {
    Int(i32),
    Real(f64),
    Str(String),
}

impl std::fmt::Display for CondValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CondValue::Int(v) => write!(f, "{v}"),
            CondValue::Real(v) => write!(f, "{v}"),
            CondValue::Str(v) => write!(f, "{v}"),
        }
    }
}

impl CondValue {
    fn as_f64(&self) -> Option<f64> {
        match self {
            CondValue::Int(v) => Some(f64::from(*v)),
            CondValue::Real(v) => Some(*v),
            CondValue::Str(s) => s.trim().parse::<f64>().ok(),
        }
    }
}

/// `doctor` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub iric_root: String,
    pub iric_root_exists: bool,
    pub sdk_bin_exists: bool,
    pub site_packages_exists: bool,
    pub prepost_dir_exists: bool,
    pub solvers_dir_exists: bool,
    pub python_interpreter: Option<String>,
    pub dlls: BTreeMap<String, Option<String>>,
    pub iriclib_loaded: bool,
    pub load_error: Option<String>,
}

/// `inspect` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct InspectReport {
    pub file: String,
    pub node_count: Option<i32>,
    pub cell_count: Option<i32>,
    pub structured_grid_2d_size: Option<[i32; 2]>,
    pub solution_count: i32,
    pub solution_time_bounds: Vec<f64>,
}

/// `init-case` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct InitCaseReport {
    pub file: String,
    pub solver: String,
    pub grid_size: [i32; 2],
    pub node_count: i32,
    pub cell_count: i32,
    pub channel_length: f64,
    pub channel_width: f64,
    pub slope: f64,
    pub conditions: BTreeMap<String, CondValue>,
}

/// `cond-get` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct CondGetReport {
    pub file: String,
    pub solver: String,
    pub conditions: BTreeMap<String, CondValue>,
    pub missing: Vec<String>,
}

/// `cond-set` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct CondSetReport {
    pub file: String,
    pub updated: BTreeMap<String, CondValue>,
}

/// 計算結果統計サマリ（1変数分）
#[derive(Debug, Serialize)]
pub struct VariableStats {
    pub min: f64,
    pub max: f64,
    pub mean: f64,
}

/// `result` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct ResultReport {
    pub file: String,
    pub solution_count: i32,
    pub step: Option<i32>,
    pub time: Option<f64>,
    pub variables: BTreeMap<String, VariableStats>,
}

/// 静的パラメータ試算結果
#[derive(Debug, Serialize)]
pub struct StaticEstimate {
    pub node_count: i32,
    pub cell_count: i32,
    pub dt: f64,
    pub tuk: f64,
    pub t_out_start: Option<f64>,
    pub etime: f64,
    pub total_steps: usize,
    pub expected_outputs: usize,
    pub cell_steps: u64,
}

/// ショートラン実測結果（1回分）
#[derive(Debug, Serialize)]
pub struct DryRunPoint {
    pub steps: usize,
    pub elapsed_sec: f64,
}

/// `estimate` サブコマンドの出力構造
#[derive(Debug, Serialize)]
pub struct EstimateReport {
    pub file: String,
    pub solver: String,
    pub static_info: StaticEstimate,
    pub dry_runs: Vec<DryRunPoint>,
    pub estimated_init_sec: f64,
    pub estimated_per_step_ms: f64,
    pub estimated_sec: f64,
    pub safety_factor: f64,
    pub estimated_with_margin_sec: f64,
}

/// `iriclib.dll` と依存 DLL 群をロードして返す。
fn load_iric_dll(iric_root: &Path) -> Result<(IricLib, PathBuf)> {
    let paths = get_sdk_paths(iric_root);
    let dll_dirs = collect_dll_dirs(&paths);
    let dll_dir_refs: Vec<&Path> = dll_dirs.iter().map(PathBuf::as_path).collect();

    let iriclib_path = find_dll_location("iriclib.dll", &dll_dirs).ok_or_else(|| {
        anyhow!(
            "iriclib.dll が見つかりません（探索先: {}, {}）",
            paths.sdk_bin.display(),
            paths.prepost_dir.display()
        )
    })?;
    let hdf5_path = find_dll_location("hdf5.dll", &dll_dirs).ok_or_else(|| {
        anyhow!(
            "hdf5.dll が見つかりません（探索先: {}, {}）",
            paths.sdk_bin.display(),
            paths.prepost_dir.display()
        )
    })?;

    let lib = IricLib::load(&iriclib_path, &dll_dir_refs)?;
    Ok((lib, hdf5_path))
}

/// パスを標準の絶対パスへ正規化する（Windows の `\\?\` プレフィックスは付けない）。
fn abs_path(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path)
        .with_context(|| format!("パスの絶対化に失敗しました: {}", path.display()))
}

/// 文字列を指定型（または自動推論）で `CondValue` に変換する。
fn coerce_value(raw: &str, value_type: Option<&str>) -> Result<CondValue> {
    match value_type {
        Some("integer") => {
            let v = raw
                .trim()
                .parse::<f64>()
                .with_context(|| format!("整数への変換に失敗しました: {raw}"))?;
            Ok(CondValue::Int(v as i32))
        }
        Some("real") => {
            let v = raw
                .trim()
                .parse::<f64>()
                .with_context(|| format!("実数への変換に失敗しました: {raw}"))?;
            Ok(CondValue::Real(v))
        }
        Some("string") => Ok(CondValue::Str(raw.to_string())),
        _ => {
            let trimmed = raw.trim();
            if let Ok(i) = trimmed.parse::<i32>() {
                return Ok(CondValue::Int(i));
            }
            if let Ok(f) = trimmed.parse::<f64>() {
                return Ok(CondValue::Real(f));
            }
            Ok(CondValue::Str(raw.to_string()))
        }
    }
}

/// `KEY=VALUE` 形式の引数リストをパースする。
pub fn parse_key_value_pairs(
    pairs: &[String],
    calc_schema: Option<&BTreeMap<String, CalculationItem>>,
) -> Result<BTreeMap<String, CondValue>> {
    let mut parsed = BTreeMap::new();
    for pair in pairs {
        let Some((k, raw_v)) = pair.split_once('=') else {
            return Err(anyhow!("KEY=VALUE 形式で指定してください: {pair}"));
        };
        let key = k.trim();
        if key.is_empty() {
            return Err(anyhow!("キー名が空です: {pair}"));
        }
        let vtype = calc_schema.and_then(|s| s.get(key)).and_then(|item| {
            if item.condition_type != "functional" {
                Some(item.value_type.as_str())
            } else {
                None
            }
        });
        parsed.insert(key.to_string(), coerce_value(raw_v, vtype)?);
    }
    Ok(parsed)
}

/// 型に応じて `iriclib.dll` へ計算条件を書き込む。
fn write_calc_condition(
    file: &IricFile<'_>,
    key: &str,
    value: &CondValue,
    value_type: Option<&str>,
) -> Result<()> {
    match value_type {
        Some("integer") => {
            let v = match value {
                CondValue::Int(i) => *i,
                CondValue::Real(f) => *f as i32,
                CondValue::Str(s) => s.trim().parse::<f64>()? as i32,
            };
            file.write_integer(key, v)
        }
        Some("real") => {
            let v = value
                .as_f64()
                .ok_or_else(|| anyhow!("{key} の実数変換に失敗しました: {value}"))?;
            file.write_real(key, v)
        }
        Some("string") => file.write_string(key, &value.to_string()),
        _ => match value {
            CondValue::Int(i) => file.write_integer(key, *i),
            CondValue::Real(f) => file.write_real(key, *f),
            CondValue::Str(s) => file.write_string(key, s),
        },
    }
}

/// 型に応じて `iriclib.dll` から計算条件を読み取る。
fn read_calc_condition(
    file: &IricFile<'_>,
    key: &str,
    value_type: Option<&str>,
) -> Result<CondValue> {
    match value_type {
        Some("integer") => Ok(CondValue::Int(file.read_integer(key)?)),
        Some("real") => Ok(CondValue::Real(file.read_real(key)?)),
        Some("string") => Ok(CondValue::Str(file.read_string(key)?)),
        _ => {
            if let Ok(v) = file.read_real(key) {
                return Ok(CondValue::Real(v));
            }
            if let Ok(v) = file.read_integer(key) {
                return Ok(CondValue::Int(v));
            }
            if let Ok(v) = file.read_string(key) {
                return Ok(CondValue::Str(v));
            }
            Err(anyhow!("計算条件 '{key}' を読み取れませんでした"))
        }
    }
}

/// `discharge_waterlevel`（Functional）を読み取る。
fn read_discharge_waterlevel(
    file: &IricFile<'_>,
) -> Option<(Vec<f64>, Option<Vec<f64>>, Option<Vec<f64>>)> {
    let times = file
        .read_functional_with_name("discharge_waterlevel", "time")
        .ok()?;
    let discharge = file
        .read_functional_with_name("discharge_waterlevel", "discharge")
        .ok();
    let water_level = file
        .read_functional_with_name("discharge_waterlevel", "water_level")
        .ok();
    Some((times, discharge, water_level))
}

/// ハイドログラフ指定文字列（`t0:q0,t1:q1,...` または `t0:q0:wl0,...`）を配列へパースする。
fn parse_hydrograph_spec(spec: &str) -> Result<(Vec<f64>, Vec<f64>, Option<Vec<f64>>)> {
    let entries: Vec<&str> = spec
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if entries.len() < 2 {
        return Err(anyhow!(
            "hydrograph は 't0:q0,t1:q1,...' 形式で 2 点以上指定してください: {spec}"
        ));
    }

    let mut times = Vec::with_capacity(entries.len());
    let mut discharges = Vec::with_capacity(entries.len());
    let mut water_levels: Vec<Option<f64>> = Vec::with_capacity(entries.len());
    let mut has_any_wl = false;

    for entry in entries {
        let parts: Vec<&str> = entry.split(':').map(str::trim).collect();
        if parts.len() != 2 && parts.len() != 3 {
            return Err(anyhow!(
                "hydrograph の各点は '時刻:流量' または '時刻:流量:水位' で指定してください: {entry}"
            ));
        }
        let t = parts[0]
            .parse::<f64>()
            .with_context(|| format!("hydrograph の時刻が不正です: {}", parts[0]))?;
        let q = parts[1]
            .parse::<f64>()
            .with_context(|| format!("hydrograph の流量が不正です: {}", parts[1]))?;
        if let Some(&prev_t) = times.last() {
            if t < prev_t {
                return Err(anyhow!(
                    "hydrograph の時刻は昇順に指定してください: {prev_t} -> {t}"
                ));
            }
        }
        let wl = if parts.len() == 3 && !parts[2].is_empty() {
            has_any_wl = true;
            Some(
                parts[2]
                    .parse::<f64>()
                    .with_context(|| format!("hydrograph の水位が不正です: {}", parts[2]))?,
            )
        } else {
            None
        };
        times.push(t);
        discharges.push(q);
        water_levels.push(wl);
    }

    let wl_vec = if has_any_wl {
        Some(water_levels.into_iter().map(|w| w.unwrap_or(0.0)).collect())
    } else {
        None
    };

    Ok((times, discharges, wl_vec))
}

/// `discharge_waterlevel` の時刻終端・流量・水位・非定常ハイドログラフを更新する。
fn update_discharge_waterlevel(
    file: &IricFile<'_>,
    etime: Option<f64>,
    discharge: Option<f64>,
    water_level: Option<f64>,
    hydrograph: Option<&str>,
) -> Result<BTreeMap<String, CondValue>> {
    let (mut times, mut q_arr, mut wl_arr) = match read_discharge_waterlevel(file) {
        Some((t, q, wl)) => {
            let n = t.len().max(2);
            (
                t,
                q.unwrap_or_else(|| vec![0.05; n]),
                wl.unwrap_or_else(|| vec![0.0; n]),
            )
        }
        None => (
            vec![0.0, etime.unwrap_or(10.0)],
            vec![discharge.unwrap_or(0.05); 2],
            vec![water_level.unwrap_or(0.0); 2],
        ),
    };

    let mut updated = BTreeMap::new();
    if let Some(spec) = hydrograph {
        let (h_times, h_q, h_wl_opt) = parse_hydrograph_spec(spec)?;
        let default_wl = wl_arr.first().copied().unwrap_or(0.0);
        let n = h_times.len();
        times = h_times;
        q_arr = h_q;
        wl_arr = h_wl_opt.unwrap_or_else(|| vec![water_level.unwrap_or(default_wl); n]);
        updated.insert("hydrograph".to_string(), CondValue::Str(spec.to_string()));
        if let Some(&end_t) = times.last() {
            updated.insert("etime".to_string(), CondValue::Real(end_t));
        }
    }

    if let Some(new_etime) = etime {
        if new_etime <= 0.0 {
            return Err(anyhow!("etime は正の値を指定してください: {new_etime}"));
        }
        let orig_end = times.last().copied().unwrap_or(0.0);
        if times.len() >= 2 && orig_end > 0.0 {
            let scale = new_etime / orig_end;
            for t in &mut times {
                *t *= scale;
            }
        } else {
            let n = times.len().max(2);
            times = (0..n)
                .map(|i| new_etime * (i as f64) / ((n - 1) as f64))
                .collect();
        }
        updated.insert("etime".to_string(), CondValue::Real(new_etime));
    }

    if let Some(q) = discharge {
        q_arr.fill(q);
        updated.insert("discharge".to_string(), CondValue::Real(q));
    }
    if let Some(wl) = water_level {
        wl_arr.fill(wl);
        updated.insert("water_level".to_string(), CondValue::Real(wl));
    }

    file.write_functional_with_name("discharge_waterlevel", "time", &times)?;
    file.write_functional_with_name("discharge_waterlevel", "discharge", &q_arr)?;
    file.write_functional_with_name("discharge_waterlevel", "water_level", &wl_arr)?;
    Ok(updated)
}

/// Functional 型計算条件の初期配列を書き込む。
fn write_functional_default(
    file: &IricFile<'_>,
    key: &str,
    item: &CalculationItem,
    etime_val: f64,
    discharge_val: f64,
    water_level_val: f64,
) -> Result<()> {
    if key == "discharge_waterlevel" || item.parameter_name.as_deref() == Some("time") {
        let times = [0.0, etime_val];
        let p_name = item.parameter_name.as_deref().unwrap_or("time");
        file.write_functional_with_name(key, p_name, &times)?;
        for vname in &item.value_names {
            let val = if vname.to_ascii_lowercase().contains("water") {
                water_level_val
            } else {
                discharge_val
            };
            file.write_functional_with_name(key, vname, &[val, val])?;
        }
        return Ok(());
    }

    if let Some(p_name) = &item.parameter_name {
        if !item.value_names.is_empty() {
            file.write_functional_with_name(key, p_name, &[0.1, 1.0])?;
            for vname in &item.value_names {
                file.write_functional_with_name(key, vname, &[0.0, 100.0])?;
            }
            return Ok(());
        }
    }

    file.write_functional(key, &[0.0, etime_val], &[0.0, 0.0])
}

/// `default` 属性を数値として安全に解釈する。
fn safe_numeric_default(raw: Option<&str>) -> f64 {
    raw.and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0)
}

/// `GridRelatedCondition` の節点・セル・面属性を書き込む。
fn write_grid_attributes(
    file: &IricFile<'_>,
    grid_schema: &BTreeMap<String, GridItem>,
    ni: i32,
    nj: i32,
    length: f64,
    slope: f64,
    x_coords: &[f64],
) -> Result<()> {
    let node_count = (ni * nj) as usize;
    let cell_count = ((ni - 1) * (nj - 1)) as usize;
    let iface_count = (ni * (nj - 1)) as usize;
    let jface_count = ((ni - 1) * nj) as usize;

    for (key, item) in grid_schema {
        let count = match item.position.as_str() {
            "node" => node_count,
            "cell" => cell_count,
            "iface" => iface_count,
            "jface" => jface_count,
            _ => continue,
        };

        let real_symbol: Option<&[u8]> = match item.position.as_str() {
            "node" => Some(b"cg_iRIC_Write_Grid_Real_Node\0"),
            "cell" => Some(b"cg_iRIC_Write_Grid_Real_Cell\0"),
            "iface" => Some(b"cg_iRIC_Write_Grid_Real_IFace\0"),
            "jface" => Some(b"cg_iRIC_Write_Grid_Real_JFace\0"),
            _ => None,
        };
        let int_symbol: Option<&[u8]> = match item.position.as_str() {
            "node" => Some(b"cg_iRIC_Write_Grid_Integer_Node\0"),
            "cell" => Some(b"cg_iRIC_Write_Grid_Integer_Cell\0"),
            "iface" => Some(b"cg_iRIC_Write_Grid_Integer_IFace\0"),
            "jface" => Some(b"cg_iRIC_Write_Grid_Integer_JFace\0"),
            _ => None,
        };

        if item.value_type == "real" {
            let sym = real_symbol.expect("real_symbol");
            if item.position == "node" && key.to_ascii_lowercase().starts_with("elevation") {
                let elev: Vec<f64> = x_coords.iter().map(|x| (length - x) * slope).collect();
                file.write_grid_real_array(sym, key, &elev)?;
            } else {
                let fill = safe_numeric_default(item.default.as_deref());
                let arr = vec![fill; count];
                file.write_grid_real_array(sym, key, &arr)?;
            }
        } else if item.value_type == "integer" {
            let sym = int_symbol.expect("int_symbol");
            let fill = safe_numeric_default(item.default.as_deref()) as i32;
            let arr = vec![fill; count];
            file.write_grid_int_array(sym, key, &arr)?;
        }
    }
    Ok(())
}

/// `doctor`: iRIC v4 SDK・DLL・`iriclib.dll` ロード状況・Python インタープリタを診断する。
pub fn diagnose_environment(iric_root: &Path, python_explicit: Option<&Path>) -> DoctorReport {
    let paths = get_sdk_paths(iric_root);
    let dll_dirs = collect_dll_dirs(&paths);
    let mut dlls = BTreeMap::new();
    for dll_name in REQUIRED_DLLS {
        let loc = find_dll_location(dll_name, &dll_dirs).map(|p| p.to_string_lossy().into_owned());
        dlls.insert((*dll_name).to_string(), loc);
    }

    let (iriclib_loaded, load_error) = match load_iric_dll(iric_root) {
        Ok(_) => (true, None),
        Err(e) => (false, Some(e.to_string())),
    };

    let py_interp =
        resolve_python_interpreter(python_explicit, iric_root).map(|p| p.to_string_lossy().into_owned());

    DoctorReport {
        iric_root: iric_root.to_string_lossy().into_owned(),
        iric_root_exists: iric_root.is_dir(),
        sdk_bin_exists: paths.sdk_bin.is_dir(),
        site_packages_exists: paths.site_packages.is_dir(),
        prepost_dir_exists: paths.prepost_dir.is_dir(),
        solvers_dir_exists: paths.solvers_dir.is_dir(),
        python_interpreter: py_interp,
        dlls,
        iriclib_loaded,
        load_error,
    }
}

/// `inspect`: CGNS ファイルの格子規模・計算結果ステップ概要を読み取る。
pub fn inspect_cgns(cgns_path: &Path, iric_root: &Path) -> Result<InspectReport> {
    if !cgns_path.is_file() {
        return Err(anyhow!("CGNS ファイルが見つかりません: {}", cgns_path.display()));
    }
    let resolved = abs_path(cgns_path)?;
    let (lib, hdf5_dll) = load_iric_dll(iric_root)?;
    let has_solutions = has_base_iterative_data(&hdf5_dll, &resolved);

    let file = lib.open(&resolved, IRIC_MODE_READ)?;
    let structured_grid_2d_size = file.read_grid2d_str_size().ok().map(|(i, j)| [i, j]);
    let node_count = file.read_grid_node_count().ok();
    let cell_count = file.read_grid_cell_count().ok();
    let solution_count = if has_solutions {
        file.read_sol_count().unwrap_or(0)
    } else {
        0
    };

    let mut solution_time_bounds = Vec::new();
    if solution_count > 0 {
        let mut steps = BTreeSet::new();
        steps.insert(1);
        steps.insert(solution_count);
        for step in steps {
            if let Ok(t) = file.read_sol_time(step) {
                solution_time_bounds.push(t);
            }
        }
    }
    file.close()?;

    Ok(InspectReport {
        file: resolved.to_string_lossy().into_owned(),
        node_count,
        cell_count,
        structured_grid_2d_size,
        solution_count,
        solution_time_bounds,
    })
}

/// `init-case`: ソルバー定義に基づく検証用 2D サンプル CGNS ケースを生成する。
#[allow(clippy::too_many_arguments)]
pub fn create_sample_case(
    cgns_path: &Path,
    solver_name: &str,
    ni: i32,
    nj: i32,
    length: f64,
    width: f64,
    slope: f64,
    overrides: &BTreeMap<String, CondValue>,
    iric_root: &Path,
) -> Result<InitCaseReport> {
    if ni < 2 || nj < 2 {
        return Err(anyhow!("格子サイズ ni, nj は 2 以上を指定してください。"));
    }

    let schema = parse_solver_definition(solver_name, iric_root)?;
    let mut conditions = BTreeMap::new();

    for (key, item) in &schema.calculation_conditions {
        if item.condition_type != "functional" {
            if let Some(def) = &item.default {
                conditions.insert(key.clone(), coerce_value(def, Some(&item.value_type))?);
            }
        }
    }

    for (key, val) in overrides {
        let in_const = schema
            .calculation_conditions
            .get(key)
            .is_some_and(|i| i.condition_type != "functional");
        if in_const || !VIRTUAL_HYDRO_KEYS.contains(&key.as_str()) {
            let vtype = schema
                .calculation_conditions
                .get(key)
                .filter(|i| i.condition_type != "functional")
                .map(|i| i.value_type.as_str());
            conditions.insert(key.clone(), coerce_value(&val.to_string(), vtype)?);
        }
    }

    let etime_val = overrides
        .get("etime")
        .and_then(CondValue::as_f64)
        .or_else(|| conditions.get("etime").and_then(CondValue::as_f64))
        .unwrap_or(10.0);
    let discharge_val = overrides
        .get("discharge")
        .and_then(CondValue::as_f64)
        .or_else(|| overrides.get("qp").and_then(CondValue::as_f64))
        .or_else(|| conditions.get("qp").and_then(CondValue::as_f64))
        .unwrap_or(0.05);
    let water_level_val = overrides
        .get("water_level")
        .and_then(CondValue::as_f64)
        .unwrap_or(0.0);

    let target = abs_path(cgns_path)?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    if target.exists() {
        fs::remove_file(&target)?;
    }

    let (lib, _) = load_iric_dll(iric_root)?;
    let file = lib.open(&target, IRIC_MODE_WRITE)?;

    for (key, val) in &conditions {
        let vtype = schema
            .calculation_conditions
            .get(key)
            .filter(|i| i.condition_type != "functional")
            .map(|i| i.value_type.as_str());
        write_calc_condition(&file, key, val, vtype)?;
    }

    let hydro_spec = overrides.get("hydrograph").map(ToString::to_string);

    for (key, item) in &schema.calculation_conditions {
        if item.condition_type == "functional" {
            if key == "discharge_waterlevel" {
                if let Some(spec) = &hydro_spec {
                    let (mut h_times, h_q, h_wl_opt) = parse_hydrograph_spec(spec)?;
                    if let Some(explicit_etime) = overrides.get("etime").and_then(CondValue::as_f64)
                    {
                        let orig_end = h_times.last().copied().unwrap_or(0.0);
                        if orig_end > 0.0 {
                            let scale = explicit_etime / orig_end;
                            for t in &mut h_times {
                                *t *= scale;
                            }
                        }
                    }
                    let n = h_times.len();
                    let h_wl = h_wl_opt.unwrap_or_else(|| vec![water_level_val; n]);
                    file.write_functional_with_name(key, "time", &h_times)?;
                    file.write_functional_with_name(key, "discharge", &h_q)?;
                    file.write_functional_with_name(key, "water_level", &h_wl)?;
                    conditions.insert("hydrograph".to_string(), CondValue::Str(spec.clone()));
                    if let Some(&end_t) = h_times.last() {
                        conditions.insert("etime".to_string(), CondValue::Real(end_t));
                    }
                    if let Some(&q0) = h_q.first() {
                        conditions.insert("discharge".to_string(), CondValue::Real(q0));
                    }
                    conditions.insert("water_level".to_string(), CondValue::Real(water_level_val));
                    continue;
                }
            }
            write_functional_default(
                &file,
                key,
                item,
                etime_val,
                discharge_val,
                water_level_val,
            )?;
        }
    }

    // Fortran オーダー (idx = i + ni * j) で 2D 構造格子座標を生成する
    let node_count = (ni * nj) as usize;
    let mut x = vec![0.0f64; node_count];
    let mut y = vec![0.0f64; node_count];
    for j in 0..nj {
        let y_val = width * (j as f64) / ((nj - 1) as f64);
        for i in 0..ni {
            let idx = (i + ni * j) as usize;
            x[idx] = length * (i as f64) / ((ni - 1) as f64);
            y[idx] = y_val;
        }
    }

    file.write_grid2d_coords(ni, nj, &x, &y)?;
    write_grid_attributes(&file, &schema.grid_conditions, ni, nj, length, slope, &x)?;
    file.close()?;

    if schema.calculation_conditions.contains_key("discharge_waterlevel") {
        conditions
            .entry("etime".to_string())
            .or_insert(CondValue::Real(etime_val));
        conditions
            .entry("discharge".to_string())
            .or_insert(CondValue::Real(discharge_val));
        conditions
            .entry("water_level".to_string())
            .or_insert(CondValue::Real(water_level_val));
    }

    Ok(InitCaseReport {
        file: target.to_string_lossy().into_owned(),
        solver: schema.solver.name,
        grid_size: [ni, nj],
        node_count: ni * nj,
        cell_count: (ni - 1) * (nj - 1),
        channel_length: length,
        channel_width: width,
        slope,
        conditions,
    })
}

/// `cond-get`: CGNS ファイルから計算条件を読み取る。
pub fn read_conditions(
    cgns_path: &Path,
    solver_name: &str,
    keys: &[String],
    iric_root: &Path,
) -> Result<CondGetReport> {
    if !cgns_path.is_file() {
        return Err(anyhow!("CGNS ファイルが見つかりません: {}", cgns_path.display()));
    }
    let resolved = abs_path(cgns_path)?;
    let schema = parse_solver_definition(solver_name, iric_root)?;
    let const_keys: Vec<String> = schema
        .calculation_conditions
        .iter()
        .filter(|(_, v)| v.condition_type != "functional")
        .map(|(k, _)| k.clone())
        .collect();
    let target_keys: Vec<String> = if keys.is_empty() {
        const_keys.clone()
    } else {
        keys.to_vec()
    };

    let (lib, _) = load_iric_dll(iric_root)?;
    let file = lib.open(&resolved, IRIC_MODE_READ)?;

    let mut hydro_map = BTreeMap::new();
    if let Some((times, q_opt, wl_opt)) = read_discharge_waterlevel(&file) {
        if let Some(&end_t) = times.last() {
            hydro_map.insert("etime".to_string(), CondValue::Real(end_t));
        }
        if let Some(q) = q_opt.as_ref().and_then(|v| v.first().copied()) {
            hydro_map.insert("discharge".to_string(), CondValue::Real(q));
        }
        if let Some(wl) = wl_opt.as_ref().and_then(|v| v.first().copied()) {
            hydro_map.insert("water_level".to_string(), CondValue::Real(wl));
        }
        if let Some(q_vec) = &q_opt {
            let series: Vec<String> = times
                .iter()
                .zip(q_vec.iter())
                .map(|(t, q)| format!("{t}:{q}"))
                .collect();
            hydro_map.insert("hydrograph".to_string(), CondValue::Str(series.join(",")));
        }
    }

    let mut conditions = BTreeMap::new();
    let mut missing = Vec::new();
    for key in &target_keys {
        let is_const = const_keys.contains(key);
        if !is_const {
            if let Some(hv) = hydro_map.get(key) {
                conditions.insert(key.clone(), hv.clone());
                continue;
            }
        }
        let vtype = schema
            .calculation_conditions
            .get(key)
            .filter(|i| i.condition_type != "functional")
            .map(|i| i.value_type.as_str());
        match read_calc_condition(&file, key, vtype) {
            Ok(v) => {
                conditions.insert(key.clone(), v);
            }
            Err(_) => {
                if let Some(hv) = hydro_map.get(key) {
                    conditions.insert(key.clone(), hv.clone());
                } else {
                    missing.push(key.clone());
                }
            }
        }
    }

    if keys.is_empty() {
        for (k, v) in hydro_map {
            conditions.entry(k).or_insert(v);
        }
    }
    file.close()?;

    Ok(CondGetReport {
        file: resolved.to_string_lossy().into_owned(),
        solver: solver_name.to_string(),
        conditions,
        missing,
    })
}

/// `cond-set`: CGNS ファイルの計算条件を上書き更新する。
pub fn update_conditions(
    cgns_path: &Path,
    updates: &BTreeMap<String, CondValue>,
    solver_name: Option<&str>,
    iric_root: &Path,
) -> Result<CondSetReport> {
    if updates.is_empty() {
        return Err(anyhow!("更新する条件が指定されていません。--set KEY=VALUE を指定してください。"));
    }
    if !cgns_path.is_file() {
        return Err(anyhow!("CGNS ファイルが見つかりません: {}", cgns_path.display()));
    }
    let resolved = abs_path(cgns_path)?;
    let schema = solver_name
        .map(|s| parse_solver_definition(s, iric_root))
        .transpose()?;

    let (lib, _) = load_iric_dll(iric_root)?;
    let file = lib.open(&resolved, IRIC_MODE_MODIFY)?;
    let has_hydro = read_discharge_waterlevel(&file).is_some();

    let mut applied = BTreeMap::new();
    let mut hydro_etime = None;
    let mut hydro_discharge = None;
    let mut hydro_wl = None;
    let mut hydro_spec: Option<String> = None;

    for (key, raw_val) in updates {
        let item = schema
            .as_ref()
            .and_then(|s| s.calculation_conditions.get(key));
        let is_const = item.is_some_and(|i| i.condition_type != "functional");
        let schema_has_hydro = schema
            .as_ref()
            .is_some_and(|s| s.calculation_conditions.contains_key("discharge_waterlevel"));

        if !is_const && VIRTUAL_HYDRO_KEYS.contains(&key.as_str()) && (has_hydro || schema_has_hydro)
        {
            if key == "hydrograph" {
                hydro_spec = Some(raw_val.to_string());
                continue;
            }
            let v = raw_val
                .as_f64()
                .ok_or_else(|| anyhow!("{key} には数値を指定してください: {raw_val}"))?;
            match key.as_str() {
                "etime" => hydro_etime = Some(v),
                "discharge" => hydro_discharge = Some(v),
                "water_level" => hydro_wl = Some(v),
                _ => {}
            }
            continue;
        }

        let vtype = item.filter(|_| is_const).map(|i| i.value_type.as_str());
        let coerced = coerce_value(&raw_val.to_string(), vtype)?;
        write_calc_condition(&file, key, &coerced, vtype)?;
        applied.insert(key.clone(), coerced);
    }

    if hydro_etime.is_some()
        || hydro_discharge.is_some()
        || hydro_wl.is_some()
        || hydro_spec.is_some()
    {
        let hydro_applied = update_discharge_waterlevel(
            &file,
            hydro_etime,
            hydro_discharge,
            hydro_wl,
            hydro_spec.as_deref(),
        )?;
        applied.extend(hydro_applied);
    }
    file.close()?;

    Ok(CondSetReport {
        file: resolved.to_string_lossy().into_owned(),
        updated: applied,
    })
}

/// `result`: CGNS ファイルの指定ステップから節点変数の統計サマリを抽出する。
pub fn summarize_results(
    cgns_path: &Path,
    step: Option<i32>,
    variables: &[String],
    iric_root: &Path,
) -> Result<ResultReport> {
    if !cgns_path.is_file() {
        return Err(anyhow!("CGNS ファイルが見つかりません: {}", cgns_path.display()));
    }
    let resolved = abs_path(cgns_path)?;
    let (lib, hdf5_dll) = load_iric_dll(iric_root)?;

    if !has_base_iterative_data(&hdf5_dll, &resolved) {
        return Ok(ResultReport {
            file: resolved.to_string_lossy().into_owned(),
            solution_count: 0,
            step: None,
            time: None,
            variables: BTreeMap::new(),
        });
    }

    let file = lib.open(&resolved, IRIC_MODE_READ)?;
    let sol_count = file.read_sol_count()?;
    if sol_count <= 0 {
        file.close()?;
        return Ok(ResultReport {
            file: resolved.to_string_lossy().into_owned(),
            solution_count: 0,
            step: None,
            time: None,
            variables: BTreeMap::new(),
        });
    }

    let target_step = step.unwrap_or(sol_count);
    if target_step < 1 || target_step > sol_count {
        return Err(anyhow!(
            "ステップ番号が範囲外です: {target_step} (有効範囲: 1..{sol_count})"
        ));
    }

    let node_count = file.read_grid_node_count()? as usize;
    let sol_time = file.read_sol_time(target_step).ok();
    let target_vars: Vec<String> = if variables.is_empty() {
        DEFAULT_RESULT_VARIABLES
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    } else {
        variables.to_vec()
    };

    let mut var_stats = BTreeMap::new();
    for var_name in target_vars {
        let Ok(arr) = file.read_sol_node_real(target_step, &var_name, node_count) else {
            continue;
        };
        if arr.is_empty() {
            continue;
        }
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        let mut sum = 0.0;
        for &v in &arr {
            if v < min_v {
                min_v = v;
            }
            if v > max_v {
                max_v = v;
            }
            sum += v;
        }
        var_stats.insert(
            var_name,
            VariableStats {
                min: min_v,
                max: max_v,
                mean: sum / (arr.len() as f64),
            },
        );
    }
    file.close()?;

    Ok(ResultReport {
        file: resolved.to_string_lossy().into_owned(),
        solution_count: sol_count,
        step: Some(target_step),
        time: sol_time,
        variables: var_stats,
    })
}

/// `estimate` 用の静的パラメータを CGNS から読み取る。
fn read_estimation_params(
    lib: &IricLib,
    cgns_path: &Path,
    calc_schema: &BTreeMap<String, CalculationItem>,
) -> Result<StaticEstimate> {
    let file = lib.open(cgns_path, IRIC_MODE_READ)?;
    let node_count = file.read_grid_node_count()?;
    let cell_count = file.read_grid_cell_count()?;
    let dt = file.read_real("dt")?;
    let tuk = file.read_real("tuk")?;

    let t_out_start = if calc_schema.contains_key("t_out_start") {
        file.read_real("t_out_start").ok()
    } else {
        None
    };

    let etime = if calc_schema
        .get("etime")
        .is_some_and(|i| i.condition_type != "functional")
    {
        file.read_real("etime")?
    } else {
        let (times, _, _) = read_discharge_waterlevel(&file).ok_or_else(|| {
            anyhow!("計算終了時間 (etime または discharge_waterlevel) を読み取れませんでした。")
        })?;
        *times
            .last()
            .ok_or_else(|| anyhow!("discharge_waterlevel の時刻配列が空です。"))?
    };
    file.close()?;

    if dt <= 0.0 {
        return Err(anyhow!("時間刻み dt が不正です: {dt}"));
    }

    let total_steps = ((etime / dt).round() as isize).max(1) as usize;
    let start_t = t_out_start.unwrap_or(0.0);
    let expected_outputs = if tuk > 0.0 && etime >= start_t {
        (((etime - start_t).max(0.0) / tuk) as usize) + 1
    } else {
        0
    };
    let cell_steps = (cell_count.max(0) as u64) * (total_steps as u64);

    Ok(StaticEstimate {
        node_count,
        cell_count,
        dt,
        tuk,
        t_out_start,
        etime,
        total_steps,
        expected_outputs,
        cell_steps,
    })
}

/// `estimate`: 静的パラメータ試算と 2 点ショートラン実測外挿を組み合わせて計算時間を見積もる。
pub fn estimate_runtime(
    solver_name: &str,
    cgns_path: &Path,
    dry_steps: usize,
    safety_factor: f64,
    iric_root: &Path,
    python_explicit: Option<&Path>,
) -> Result<EstimateReport> {
    if dry_steps < 10 {
        return Err(anyhow!("dry_steps は 10 以上を指定してください。"));
    }
    if safety_factor < 1.0 {
        return Err(anyhow!("safety_factor は 1.0 以上を指定してください。"));
    }
    if !cgns_path.is_file() {
        return Err(anyhow!("CGNS ファイルが見つかりません: {}", cgns_path.display()));
    }

    let resolved = abs_path(cgns_path)?;
    let schema = parse_solver_definition(solver_name, iric_root)?;
    let (lib, _) = load_iric_dll(iric_root)?;
    let static_info = read_estimation_params(&lib, &resolved, &schema.calculation_conditions)?;

    let n2 = dry_steps.min(static_info.total_steps).max(10);
    let mut n1 = (n2 / 4).max(2);
    if n1 >= n2 {
        n1 = (n2 - 1).max(1);
    }

    let tmp_dir = tempfile::Builder::new()
        .prefix("iric_estimate_")
        .tempdir()?;
    let mut dry_runs = Vec::with_capacity(2);

    for (idx, steps) in [n1, n2].into_iter().enumerate() {
        let run_dir = tmp_dir.path().join(format!("dry_{}", idx + 1));
        fs::create_dir_all(&run_dir)?;
        let dry_cgns = run_dir.join("Case1.cgn");
        fs::copy(&resolved, &dry_cgns)?;

        let dry_etime = (steps as f64) * static_info.dt;
        let mut dry_updates = BTreeMap::new();
        dry_updates.insert("etime".to_string(), CondValue::Real(dry_etime));
        dry_updates.insert(
            "tuk".to_string(),
            CondValue::Real(static_info.tuk.max(dry_etime * 2.0)),
        );
        if static_info.t_out_start.is_some() {
            dry_updates.insert("t_out_start".to_string(), CondValue::Real(dry_etime * 2.0));
        }

        update_conditions(&dry_cgns, &dry_updates, Some(solver_name), iric_root)?;
        let proc_res =
            run_solver_process(solver_name, &dry_cgns, iric_root, python_explicit, true)?;
        if proc_res.returncode != 0 {
            return Err(anyhow!(
                "ショートラン (steps={steps}) が終了コード {} で失敗しました",
                proc_res.returncode
            ));
        }
        dry_runs.push(DryRunPoint {
            steps,
            elapsed_sec: proc_res.elapsed_sec,
        });
    }

    let t1 = dry_runs[0].elapsed_sec;
    let t2 = dry_runs[1].elapsed_sec;
    let raw_slope = (t2 - t1) / ((n2 - n1).max(1) as f64);
    let t_step = raw_slope.max((t2 / (n2 as f64)) * 0.1);
    let t_init = (t1 - (n1 as f64) * t_step).max(0.0);

    let estimated_sec = t_init + t_step * (static_info.total_steps as f64);
    let estimated_with_margin_sec = estimated_sec * safety_factor;

    Ok(EstimateReport {
        file: resolved.to_string_lossy().into_owned(),
        solver: schema.solver.name,
        static_info,
        dry_runs,
        estimated_init_sec: t_init,
        estimated_per_step_ms: t_step * 1000.0,
        estimated_sec,
        safety_factor,
        estimated_with_margin_sec,
    })
}
