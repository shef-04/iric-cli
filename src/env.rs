//! iRIC v4 の環境解決・`definition.xml` 解析・ソルバープロセス起動モジュール。

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use anyhow::{anyhow, Context, Result};
use serde::Serialize;

/// 環境診断時に存在を確認する主要 DLL 一覧
pub const REQUIRED_DLLS: &[&str] = &[
    "iriclib.dll",
    "hdf5.dll",
    "PocoFoundation.dll",
    "szip.dll",
    "zlib.dll",
];

/// iRIC v4 インストール配下の主要パス群
#[derive(Debug, Clone)]
pub struct SdkPaths {
    pub sdk_bin: PathBuf,
    pub site_packages: PathBuf,
    pub prepost_dir: PathBuf,
    pub solvers_dir: PathBuf,
}

/// インストール済みソルバーのメタ情報
#[derive(Debug, Clone, Serialize)]
pub struct SolverInfo {
    pub id: String,
    pub name: String,
    pub caption: String,
    pub version: String,
    pub executable: String,
    pub executable_path: String,
    pub executable_exists: bool,
    pub kind: String,
    pub gridtype: String,
}

/// `<CalculationCondition>` 内の個別アイテム定義
#[derive(Debug, Clone, Serialize)]
pub struct CalculationItem {
    pub name: String,
    pub caption: String,
    pub condition_type: String,
    pub value_type: String,
    pub default: Option<String>,
    pub parameter_name: Option<String>,
    pub value_names: Vec<String>,
}

/// `<GridRelatedCondition>` 内の個別アイテム定義
#[derive(Debug, Clone, Serialize)]
pub struct GridItem {
    pub name: String,
    pub caption: String,
    pub position: String,
    pub value_type: String,
    pub default: Option<String>,
}

/// 解析済み `definition.xml` スキーマ
#[derive(Debug, Clone)]
pub struct SolverDefinition {
    pub solver: SolverInfo,
    pub calculation_conditions: BTreeMap<String, CalculationItem>,
    pub grid_conditions: BTreeMap<String, GridItem>,
}

/// ソルバー実行結果
#[derive(Debug, Clone, Serialize)]
pub struct SolverRunResult {
    pub solver: String,
    pub kind: String,
    pub file: String,
    pub python_interpreter: Option<String>,
    pub returncode: i32,
    pub elapsed_sec: f64,
}

/// iRIC v4 のルートディレクトリを解決する（引数 > 環境変数 IRIC_ROOT > %USERPROFILE%\iRIC_v4）。
pub fn resolve_iric_root(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    if let Some(env_val) = std::env::var_os("IRIC_ROOT") {
        if !env_val.is_empty() {
            return PathBuf::from(env_val);
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("iRIC_v4")
}

/// iRIC v4 配下の標準ディレクトリ構成を返す。
pub fn get_sdk_paths(iric_root: &Path) -> SdkPaths {
    let sdk_bin = iric_root.join("sdk").join("c").join("bin");
    SdkPaths {
        site_packages: sdk_bin.join("Lib").join("site-packages"),
        sdk_bin,
        prepost_dir: iric_root.join("guis").join("prepost"),
        solvers_dir: iric_root.join("solvers"),
    }
}

/// 実在する DLL ディレクトリ一覧を返す（`guis/prepost` と `sdk/c/bin`）。
pub fn collect_dll_dirs(paths: &SdkPaths) -> Vec<PathBuf> {
    [&paths.sdk_bin, &paths.prepost_dir]
        .into_iter()
        .filter(|p| p.is_dir())
        .cloned()
        .collect()
}

/// 指定した DLL が最初に見つかるパスを返す。
pub fn find_dll_location(dll_name: &str, dll_dirs: &[PathBuf]) -> Option<PathBuf> {
    dll_dirs
        .iter()
        .map(|d| d.join(dll_name))
        .find(|candidate| candidate.is_file())
}

/// Python ソルバー実行用の Python インタープリタを解決する。
///
/// 優先順位: `--python` 引数 > 環境変数 `IRIC_PYTHON` > `iRIC_v4/Miniconda3/envs/iric/python.exe` > `PATH` 上の `python.exe`。
pub fn resolve_python_interpreter(explicit: Option<&Path>, iric_root: &Path) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    if let Some(env_val) = std::env::var_os("IRIC_PYTHON") {
        if !env_val.is_empty() {
            let p = PathBuf::from(env_val);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    let miniconda_py = iric_root
        .join("Miniconda3")
        .join("envs")
        .join("iric")
        .join("python.exe");
    if miniconda_py.is_file() {
        return Some(miniconda_py);
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("python.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// インストール済みソルバーの `definition.xml` を走査して一覧を返す。
pub fn list_solvers(iric_root: &Path) -> Vec<SolverInfo> {
    let solvers_dir = get_sdk_paths(iric_root).solvers_dir;
    if !solvers_dir.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = fs::read_dir(&solvers_dir) else {
        return Vec::new();
    };

    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|ent| ent.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort_by_key(|p| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase());

    let mut result = Vec::new();
    for entry in dirs {
        let def_path = entry.join("definition.xml");
        if !def_path.is_file() {
            continue;
        }
        let Ok(xml_text) = fs::read_to_string(&def_path) else {
            continue;
        };
        let Ok(doc) = roxmltree::Document::parse(&xml_text) else {
            continue;
        };
        let root = doc.root_element();
        let dir_id = entry
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let executable = root.attribute("executable").unwrap_or("").to_string();
        let exec_path = if executable.is_empty() {
            entry.clone()
        } else {
            entry.join(&executable)
        };
        let ext = Path::new(&executable)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = if ext == "py" || ext == "pyc" {
            "python"
        } else {
            "native"
        };

        result.push(SolverInfo {
            id: dir_id.clone(),
            name: root.attribute("name").unwrap_or(&dir_id).to_string(),
            caption: root.attribute("caption").unwrap_or("").to_string(),
            version: root.attribute("version").unwrap_or("").to_string(),
            executable_exists: !executable.is_empty() && exec_path.is_file(),
            executable_path: if executable.is_empty() {
                String::new()
            } else {
                exec_path.to_string_lossy().into_owned()
            },
            executable,
            kind: kind.to_string(),
            gridtype: root.attribute("gridtype").unwrap_or("").to_string(),
        });
    }
    result
}

/// ソルバー名またはフォルダ ID から対象ソルバーを検索する（大文字小文字を区別しない）。
pub fn find_solver(query: &str, iric_root: &Path) -> Result<SolverInfo> {
    let solvers = list_solvers(iric_root);
    let q = query.to_ascii_lowercase();
    if let Some(found) = solvers
        .iter()
        .find(|s| s.name.to_ascii_lowercase() == q || s.id.to_ascii_lowercase() == q)
    {
        return Ok(found.clone());
    }
    let available: Vec<&str> = solvers.iter().map(|s| s.name.as_str()).collect();
    let available_str = if available.is_empty() {
        "(なし)".to_string()
    } else {
        available.join(", ")
    };
    Err(anyhow!(
        "ソルバー '{query}' が見つかりません。利用可能なソルバー: {available_str}"
    ))
}

/// 対象ソルバーの `definition.xml` を解析して計算条件と格子属性スキーマを返す。
pub fn parse_solver_definition(solver_query: &str, iric_root: &Path) -> Result<SolverDefinition> {
    let solver = find_solver(solver_query, iric_root)?;
    let solver_dir = Path::new(&solver.executable_path)
        .parent()
        .ok_or_else(|| anyhow!("ソルバーディレクトリの特定に失敗しました"))?;
    let def_path = solver_dir.join("definition.xml");
    let xml_text = fs::read_to_string(&def_path)
        .with_context(|| format!("definition.xml を読み込めません: {}", def_path.display()))?;
    let doc = roxmltree::Document::parse(&xml_text)
        .with_context(|| format!("definition.xml の XML パースに失敗しました: {}", def_path.display()))?;

    let root = doc.root_element();
    let mut calc_map = BTreeMap::new();
    let mut grid_map = BTreeMap::new();

    if let Some(calc_sec) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "CalculationCondition")
    {
        for item in calc_sec
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Item")
        {
            let Some(name) = item.attribute("name") else {
                continue;
            };
            let Some(def) = item
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "Definition")
            else {
                continue;
            };

            let cond_type = def.attribute("conditionType").unwrap_or("constant").to_string();
            let value_type = def.attribute("valueType").unwrap_or("real").to_string();
            let default = def.attribute("default").map(ToString::to_string);
            let mut param_name = None;
            let mut value_names = Vec::new();
            if cond_type == "functional" {
                if let Some(p) = def
                    .children()
                    .find(|c| c.is_element() && c.tag_name().name() == "Parameter")
                {
                    param_name = p.attribute("name").map(ToString::to_string);
                }
                for v in def
                    .children()
                    .filter(|c| c.is_element() && c.tag_name().name() == "Value")
                {
                    if let Some(vn) = v.attribute("name") {
                        value_names.push(vn.to_string());
                    }
                }
            }

            calc_map.insert(
                name.to_string(),
                CalculationItem {
                    name: name.to_string(),
                    caption: item.attribute("caption").unwrap_or("").to_string(),
                    condition_type: cond_type,
                    value_type,
                    default,
                    parameter_name: param_name,
                    value_names,
                },
            );
        }
    }

    if let Some(grid_sec) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "GridRelatedCondition")
    {
        for item in grid_sec
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "Item")
        {
            let Some(name) = item.attribute("name") else {
                continue;
            };
            let Some(def) = item
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "Definition")
            else {
                continue;
            };

            grid_map.insert(
                name.to_string(),
                GridItem {
                    name: name.to_string(),
                    caption: item.attribute("caption").unwrap_or("").to_string(),
                    position: def.attribute("position").unwrap_or("node").to_string(),
                    value_type: def.attribute("valueType").unwrap_or("real").to_string(),
                    default: def.attribute("default").map(ToString::to_string),
                },
            );
        }
    }

    Ok(SolverDefinition {
        solver,
        calculation_conditions: calc_map,
        grid_conditions: grid_map,
    })
}

/// PATH 環境変数の先頭にディレクトリ群を追加した OsString を構築する。
fn build_prepended_path(prefixes: &[PathBuf]) -> OsString {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut entries: Vec<PathBuf> = prefixes.to_vec();
    entries.extend(std::env::split_paths(&existing));
    std::env::join_paths(entries).unwrap_or(existing)
}

/// GUI を介さずヘッドレスで対象ソルバーを起動し、終了コードと実測秒数を返す。
pub fn run_solver_process(
    solver_query: &str,
    cgns_path: &Path,
    iric_root: &Path,
    python_explicit: Option<&Path>,
    quiet: bool,
) -> Result<SolverRunResult> {
    let solver = find_solver(solver_query, iric_root)?;
    if !solver.executable_exists {
        return Err(anyhow!(
            "ソルバー実行ファイルが見つかりません: {}",
            solver.executable_path
        ));
    }

    if !cgns_path.is_file() {
        return Err(anyhow!("CGNS ファイルが見つかりません: {}", cgns_path.display()));
    }
    let resolved_cgns = std::path::absolute(cgns_path)
        .with_context(|| format!("CGNS パスの解決に失敗しました: {}", cgns_path.display()))?;
    let cgns_dir = resolved_cgns
        .parent()
        .ok_or_else(|| anyhow!("CGNS ファイルの親ディレクトリが取得できません"))?;
    let cgns_name = resolved_cgns
        .file_name()
        .ok_or_else(|| anyhow!("CGNS ファイル名が取得できません"))?
        .to_string_lossy()
        .into_owned();

    let paths = get_sdk_paths(iric_root);
    let dll_dirs = collect_dll_dirs(&paths);

    let mut cmd: Command;
    let mut used_python: Option<String> = None;

    if solver.kind == "python" {
        let py_exe = resolve_python_interpreter(python_explicit, iric_root).ok_or_else(|| {
            anyhow!(
                "Python ソルバー実行用のインタープリタが見つかりません。--python または環境変数 IRIC_PYTHON を指定してください"
            )
        })?;
        if !py_exe.is_file() {
            return Err(anyhow!(
                "指定された Python インタープリタが見つかりません: {}",
                py_exe.display()
            ));
        }
        used_python = Some(py_exe.to_string_lossy().into_owned());

        // Miniconda/Conda 系環境で必要なサブディレクトリも PATH に含める
        let mut path_prefixes = dll_dirs.clone();
        if let Some(py_dir) = py_exe.parent() {
            for rel in [
                PathBuf::from("."),
                PathBuf::from("Library").join("mingw-w64").join("bin"),
                PathBuf::from("Library").join("usr").join("bin"),
                PathBuf::from("Library").join("bin"),
                PathBuf::from("Scripts"),
                PathBuf::from("bin"),
            ] {
                let candidate = py_dir.join(rel);
                if candidate.is_dir() {
                    path_prefixes.push(candidate);
                }
            }
        }

        // Python 3.8+ on Windows では PATH ではなく add_dll_directory() が必要。
        // また終了時に未クローズの common.write_fid が残っていれば安全に Close する。
        let bootstrap = [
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
        .join("\n");

        let dll_arg = std::env::join_paths(&dll_dirs).unwrap_or_default();
        cmd = Command::new(&py_exe);
        cmd.arg("-u")
            .arg("-c")
            .arg(bootstrap)
            .arg(dll_arg)
            .arg(&solver.executable_path)
            .arg(&cgns_name);

        cmd.env("PATH", build_prepended_path(&path_prefixes));
        if paths.site_packages.is_dir() {
            let mut py_paths = vec![paths.site_packages.clone()];
            if let Some(existing) = std::env::var_os("PYTHONPATH") {
                py_paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(py_paths) {
                cmd.env("PYTHONPATH", joined);
            }
        }
    } else {
        cmd = Command::new(&solver.executable_path);
        cmd.arg(&cgns_name);
        cmd.env("PATH", build_prepended_path(&dll_dirs));
    }

    cmd.current_dir(cgns_dir);
    if quiet {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }

    let start = Instant::now();
    let status = cmd
        .status()
        .with_context(|| format!("ソルバープロセスの起動に失敗しました: {}", solver.executable_path))?;
    let elapsed_sec = start.elapsed().as_secs_f64();

    Ok(SolverRunResult {
        solver: solver.name,
        kind: solver.kind,
        file: resolved_cgns.to_string_lossy().into_owned(),
        python_interpreter: used_python,
        returncode: status.code().unwrap_or(-1),
        elapsed_sec,
    })
}
