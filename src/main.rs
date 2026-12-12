//! iRIC v4 を単一バイナリからヘッドレス操作する CLI エントリポイント。

mod env;
mod iric_ffi;
mod ops;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::env::{list_solvers, parse_solver_definition, resolve_iric_root, run_solver_process};
use crate::ops::{
    create_sample_case, diagnose_environment, estimate_runtime, inspect_cgns,
    parse_key_value_pairs, read_conditions, summarize_results, update_conditions,
};

#[derive(Parser)]
#[command(
    name = "iric-cli",
    version,
    about = "iRIC v4 をヘッドレス・単一バイナリから操作する CLI ツール"
)]
struct Cli {
    /// iRIC v4 インストール先パス（未指定時は環境変数 IRIC_ROOT または %USERPROFILE%\iRIC_v4）
    #[arg(long, global = true)]
    iric_root: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// iRIC v4 SDK・DLL・iriclib.dll 接続状態と Python インタープリタを診断する
    Doctor {
        /// Python ソルバー用インタープリタパス（既定: Miniconda / PATH から自動検出）
        #[arg(long)]
        python: Option<PathBuf>,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// ローカルの iRIC v4 に導入されているソルバー一覧を表示する
    Solvers {
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// CGNS ファイル（Case1.cgn 等）の格子・計算結果サマリを表示する
    Inspect {
        /// 対象の CGNS ファイルパス
        cgns: PathBuf,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// ソルバー定義に基づく検証用 2D サンプル CGNS ケースを生成する
    InitCase {
        /// 出力先 CGNS ファイルパス
        cgns: PathBuf,
        /// 対象ソルバー名
        #[arg(long, default_value = "NaysMini")]
        solver: String,
        /// 流下方向格子点数
        #[arg(long, default_value_t = 11)]
        ni: i32,
        /// 横断方向格子点数
        #[arg(long, default_value_t = 5)]
        nj: i32,
        /// 水路長 (m)
        #[arg(long, default_value_t = 10.0)]
        length: f64,
        /// 水路幅 (m)
        #[arg(long, default_value_t = 1.0)]
        width: f64,
        /// 河床勾配
        #[arg(long, default_value_t = 0.001)]
        slope: f64,
        /// 既定の計算条件を上書きする（KEY=VALUE 形式、複数指定可）
        #[arg(long = "set", value_name = "KEY=VALUE")]
        sets: Vec<String>,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// CGNS ファイルから計算条件を読み取って表示する
    CondGet {
        /// 対象の CGNS ファイルパス
        cgns: PathBuf,
        /// 定義参照ソルバー名
        #[arg(long, default_value = "NaysMini")]
        solver: String,
        /// 取得したい計算条件キー（未指定時は definition.xml の全項目）
        #[arg(long = "key", value_name = "KEY")]
        keys: Vec<String>,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// CGNS ファイルの計算条件を直接書き換える
    CondSet {
        /// 対象の CGNS ファイルパス
        cgns: PathBuf,
        /// 型解決に使う定義参照ソルバー名（任意）
        #[arg(long)]
        solver: Option<String>,
        /// 更新する計算条件（KEY=VALUE 形式、複数指定可）
        #[arg(long = "set", required = true, value_name = "KEY=VALUE")]
        sets: Vec<String>,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// GUI を介さずヘッドレスでソルバーを実行する
    Run {
        /// ソルバー名またはフォルダ ID（例: Nays2DH, NaysMini）
        solver: String,
        /// 入力 CGNS ファイルパス（例: Case1.cgn）
        cgns: PathBuf,
        /// Python ソルバー実行時に使う Python 実行ファイル（既定: Miniconda / PATH 自動検出）
        #[arg(long)]
        python: Option<PathBuf>,
        /// 実行結果と実測秒数を JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// 静的パラメータ試算とショートラン実測外挿により計算時間を予測する
    Estimate {
        /// ソルバー名またはフォルダ ID（例: Nays2DH, NaysMini）
        solver: String,
        /// 対象 CGNS ファイルパス（例: Case1.cgn）
        cgns: PathBuf,
        /// ショートラン外挿時の最大テストステップ数
        #[arg(long, default_value_t = 300)]
        dry_steps: usize,
        /// 反復収束変動を考慮した安全率
        #[arg(long, default_value_t = 1.3)]
        safety_factor: f64,
        /// Python ソルバー実行時に使う Python 実行ファイル
        #[arg(long)]
        python: Option<PathBuf>,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
    /// 計算結果ステップ・節点変数の統計サマリ (min/max/mean) を抽出する
    Result {
        /// 対象の CGNS ファイルパス
        cgns: PathBuf,
        /// 対象ステップ番号（既定: 最終ステップ）
        #[arg(long)]
        step: Option<i32>,
        /// 抽出する節点変数名（複数指定可、未指定時は主要変数を自動探索）
        #[arg(long = "var", value_name = "VAR")]
        vars: Vec<String>,
        /// JSON 形式で出力する
        #[arg(long)]
        json: bool,
    },
}

fn dispatch(cli: Cli) -> Result<i32> {
    let iric_root = resolve_iric_root(cli.iric_root.as_deref());

    match cli.command {
        Commands::Doctor { python, json } => {
            let report = diagnose_environment(&iric_root, python.as_deref());
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(if report.iriclib_loaded { 0 } else { 1 });
            }
            println!(
                "iRIC Root      : {} (存在={})",
                report.iric_root, report.iric_root_exists
            );
            println!("SDK bin        : {}", report.sdk_bin_exists);
            println!("guis/prepost   : {}", report.prepost_dir_exists);
            println!(
                "Python 既定検出: {}",
                report.python_interpreter.as_deref().unwrap_or("未検出")
            );
            println!("主要 DLL:");
            for (name, path) in &report.dlls {
                println!("  - {name}: {}", path.as_deref().unwrap_or("未検出"));
            }
            println!(
                "iriclib.dll    : {}",
                if report.iriclib_loaded { "ロード成功" } else { "失敗" }
            );
            if let Some(err) = &report.load_error {
                println!("エラー詳細     : {err}");
            }
            Ok(if report.iriclib_loaded { 0 } else { 1 })
        }
        Commands::Solvers { json } => {
            let solvers = list_solvers(&iric_root);
            if json {
                println!("{}", serde_json::to_string_pretty(&solvers)?);
                return Ok(0);
            }
            if solvers.is_empty() {
                println!("インストール済みソルバーが見つかりませんでした。");
                return Ok(0);
            }
            println!(
                "{:<24} {:<8} {:<16} {}",
                "Name", "Kind", "Version", "Executable"
            );
            println!("{}", "-".repeat(76));
            for s in solvers {
                println!(
                    "{:<24} {:<8} {:<16} {}",
                    s.name, s.kind, s.version, s.executable
                );
            }
            Ok(0)
        }
        Commands::Inspect { cgns, json } => {
            let info = inspect_cgns(&cgns, &iric_root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&info)?);
                return Ok(0);
            }
            println!("CGNS ファイル     : {}", info.file);
            println!(
                "節点数 (Nodes)    : {}",
                info.node_count.map_or("-".to_string(), |v| v.to_string())
            );
            println!(
                "セル数 (Cells)    : {}",
                info.cell_count.map_or("-".to_string(), |v| v.to_string())
            );
            if let Some([i, j]) = info.structured_grid_2d_size {
                println!("2D 構造格子サイズ : [{i}, {j}]");
            }
            println!("計算結果ステップ数: {}", info.solution_count);
            if !info.solution_time_bounds.is_empty() {
                println!("結果時刻 (先頭/末尾): {:?}", info.solution_time_bounds);
            }
            Ok(0)
        }
        Commands::InitCase {
            cgns,
            solver,
            ni,
            nj,
            length,
            width,
            slope,
            sets,
            json,
        } => {
            let schema = parse_solver_definition(&solver, &iric_root)?;
            let overrides = parse_key_value_pairs(&sets, Some(&schema.calculation_conditions))?;
            let summary = create_sample_case(
                &cgns,
                &solver,
                ni,
                nj,
                length,
                width,
                slope,
                &overrides,
                &iric_root,
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
                return Ok(0);
            }
            println!("生成ファイル  : {}", summary.file);
            println!("対象ソルバー  : {}", summary.solver);
            println!(
                "格子サイズ    : {:?} (Nodes={}, Cells={})",
                summary.grid_size, summary.node_count, summary.cell_count
            );
            println!(
                "水路形状      : length={}, width={}, slope={}",
                summary.channel_length, summary.channel_width, summary.slope
            );
            println!("初期条件件数  : {}", summary.conditions.len());
            Ok(0)
        }
        Commands::CondGet {
            cgns,
            solver,
            keys,
            json,
        } => {
            let res = read_conditions(&cgns, &solver, &keys, &iric_root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res)?);
                return Ok(0);
            }
            println!("CGNS ファイル : {}", res.file);
            println!("対象ソルバー  : {}", res.solver);
            for (k, v) in &res.conditions {
                println!("  {k:<16} = {v}");
            }
            if !res.missing.is_empty() {
                println!("未設定/未検出 : {}", res.missing.join(", "));
            }
            Ok(0)
        }
        Commands::CondSet {
            cgns,
            solver,
            sets,
            json,
        } => {
            let schema = solver
                .as_deref()
                .map(|s| parse_solver_definition(s, &iric_root))
                .transpose()?;
            let updates = parse_key_value_pairs(
                &sets,
                schema.as_ref().map(|s| &s.calculation_conditions),
            )?;
            let res = update_conditions(&cgns, &updates, solver.as_deref(), &iric_root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res)?);
                return Ok(0);
            }
            println!("更新ファイル  : {}", res.file);
            for (k, v) in &res.updated {
                println!("  {k:<16} <- {v}");
            }
            Ok(0)
        }
        Commands::Run {
            solver,
            cgns,
            python,
            json,
        } => {
            let res =
                run_solver_process(&solver, &cgns, &iric_root, python.as_deref(), json)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&res)?);
                return Ok(res.returncode);
            }
            println!(
                "[iric-cli] 計算完了: 実測 {:.3} 秒 (returncode={})",
                res.elapsed_sec, res.returncode
            );
            Ok(res.returncode)
        }
        Commands::Estimate {
            solver,
            cgns,
            dry_steps,
            safety_factor,
            python,
            json,
        } => {
            let report = estimate_runtime(
                &solver,
                &cgns,
                dry_steps,
                safety_factor,
                &iric_root,
                python.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(0);
            }
            let st = &report.static_info;
            let d1 = &report.dry_runs[0];
            let d2 = &report.dry_runs[1];
            println!("対象ファイル      : {}", report.file);
            println!("対象ソルバー      : {}", report.solver);
            println!(
                "格子規模          : Nodes={}, Cells={}",
                st.node_count, st.cell_count
            );
            println!(
                "計算条件          : etime={}s, dt={}s, tuk={}s (総ステップ数={}, 出力回数={})",
                st.etime, st.dt, st.tuk, st.total_steps, st.expected_outputs
            );
            println!("負荷指標          : {} cell-steps", st.cell_steps);
            println!(
                "ショートラン実測  : {} steps -> {:.3}s / {} steps -> {:.3}s",
                d1.steps, d1.elapsed_sec, d2.steps, d2.elapsed_sec
            );
            println!(
                "推定単価 / 初期負荷: {:.3} ms/step (初期オーバーヘッド {:.3}s)",
                report.estimated_per_step_ms, report.estimated_init_sec
            );
            println!(
                "予測計算時間      : {:.3} 秒 (安全率 {}x 適用: {:.3} 秒)",
                report.estimated_sec, report.safety_factor, report.estimated_with_margin_sec
            );
            Ok(0)
        }
        Commands::Result {
            cgns,
            step,
            vars,
            json,
        } => {
            let summary = summarize_results(&cgns, step, &vars, &iric_root)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
                return Ok(0);
            }
            println!("CGNS ファイル     : {}", summary.file);
            println!("計算結果ステップ数: {}", summary.solution_count);
            let Some(step_no) = summary.step else {
                return Ok(0);
            };
            println!(
                "対象ステップ      : {step_no} (time={})",
                summary.time.map_or("-".to_string(), |t| t.to_string())
            );
            for (var_name, st) in &summary.variables {
                println!(
                    "  {var_name:<24} min={:.6}, max={:.6}, mean={:.6}",
                    st.min, st.max, st.mean
                );
            }
            Ok(0)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(cli) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from((code & 0xFF) as u8),
        Err(err) => {
            eprintln!("エラー: {err}");
            ExitCode::FAILURE
        }
    }
}
