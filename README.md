# iric-cli

**iRIC v4** を単一バイナリ（**Rust 製 `iric-cli.exe`**）からヘッドレス操作・CGNS 読み書き・計算時間試算するための CLI ツール、および AI エージェント自律連携用スキル基盤（`SKILL.md`）です。

🌐 **ドキュメント & モデル比較ショーケース (GitHub Pages)**: https://shef-04.github.io/iric-cli/

GUI（`prepost-gui`）や Python / `uv` 環境に依存せず、`iriclib.dll` を直接呼び出すことで、ネイティブソルバー（`Nays2DH` 等）の計算条件操作・実行・結果抽出までを **Python ゼロ** で完結できます。Python 製ソルバー（`NaysMini` 等）を実行する場合のみ、システムに導入済みの Python インタープリタ（iRIC 同梱 Miniconda 等）を指定・自動検出して起動します。

---

## 特長

1. **Python 依存ゼロの単一バイナリ（約 1.2 MB）**
   * `libloading` でローカル iRIC v4（`~/iRIC_v4`）の `iriclib.dll` / `hdf5.dll` を動的ロードするため、Python バージョン（cp312 等）や仮想環境構築が不要です。
2. **Python ソルバーはインタープリタ指定でそのまま起動**
   * `definition.xml` の `executable`（`.py` / `.pyc`）を判別し、`--python` / 環境変数 `IRIC_PYTHON` / `~/iRIC_v4/Miniconda3/envs/iric/python.exe` / `PATH` の順でインタープリタを解決して実行します。
3. **長期間計算の事前所要時間見積もり（`estimate`）**
   * 格子数・総ステップ数・出力回数の静的試算に加え、一時コピーでの 2 点ショートラン実測外挿（起動オーバーヘッド分離＋安全率 `1.3x`）により計算時間を予測します。
4. **AI エージェント連携（`--json` & `SKILL.md`）**
   * 主要コマンドが構造化 JSON 出力に対応しており、`skills/iric-cli/SKILL.md` を通じて AI エージェントが自律的にパラメータ探索を回せます。

---

## 導入（ポータブル版 ZIP）

ビルド済みバイナリは [GitHub Releases](https://github.com/shef-04/iric-cli/releases) からポータブル版 ZIP をダウンロードして解凍するだけで利用できます（インストーラ・管理者権限・Python / `uv` 環境は不要です）。

1. Releases から `iric-cli-vX.Y.Z-x86_64-pc-windows-msvc.zip`（本体＋`SKILL.md` 同梱）をダウンロードして任意のフォルダへ展開します。
   * AI エージェント用スキルだけ導入したい場合は `iric-cli-skill-vX.Y.Z.zip` も単体で取得できます。
   * 必要に応じて `SHA256SUMS.txt` でハッシュ値を確認してください（PowerShell: `Get-FileHash .\iric-cli-v0.1.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256`）。
2. 展開したフォルダに `PATH` を通すか、`.\iric-cli.exe doctor` をそのまま実行します。
3. エージェント連携を使う場合は、同梱の `skills\iric-cli\SKILL.md` をご利用のエージェントのスキル配置先（例: `~/.agents/skills/iric-cli/SKILL.md` 等）へコピーします。

---

## クイックスタート

### 前提条件
* Windows 環境に **iRIC v4** がインストールされていること（既定探索パス: `%USERPROFILE%\iRIC_v4`、または環境変数 `IRIC_ROOT` / `--iric-root` オプションで指定）

### ソースからビルドする場合
Rust 環境（`x86_64-pc-windows-msvc` または `x86_64-pc-windows-gnu` + MinGW-w64）で以下を実行すると、`target\release\iric-cli.exe` が生成されます。

```powershell
cargo build --release
```

### 基本的な使い方

```powershell
# 1. SDK・DLL・iriclib.dll ロード・既定 Python インタープリタを診断
iric-cli.exe doctor

# 2. ローカルに導入されているソルバー一覧を表示
iric-cli.exe solvers

# 3. 検証用サンプルケースの作成（または既存 examples 配下の検査）
iric-cli.exe init-case examples\nays2dh\Case1.cgn --solver Nays2DH --ni 101 --nj 25 --length 100.0 --width 10.0 --slope 0.002 --set dt=0.005 --set tuk=20.0 --set t_out_start=0.0 --set etime=80.0 --set discharge=0.4
iric-cli.exe inspect examples\nays2dh\Case1.cgn

# 4. 計算条件の確認・書き換え（非定常ハイドログラフも透過指定可）
iric-cli.exe cond-get examples\nays2dh\Case1.cgn --solver Nays2DH --key etime --key discharge --key dt --key tuk
iric-cli.exe cond-set examples\nays2dh\Case1.cgn --solver Nays2DH --set discharge=0.4
iric-cli.exe cond-set work\flood.cgn --solver Nays2DH --set "hydrograph=0:0.2,20:1.6,40:0.6,60:0.2"

# 5. 計算時間の事前試算（静的試算＋2点ショートラン実測外挿）
iric-cli.exe estimate Nays2DH examples\nays2dh\Case1.cgn --dry-steps 400

# 6. ヘッドレスでソルバーを実行し、計算結果サマリを JSON 抽出
iric-cli.exe run Nays2DH examples\nays2dh\Case1.cgn --json
iric-cli.exe result examples\nays2dh\Case1.cgn --json

# Python 製ソルバーを実行する場合（既定の Miniconda または任意インタープリタを指定）
iric-cli.exe run NaysMini examples\naysmini\Case1.cgn --json
iric-cli.exe run NaysMini examples\naysmini\Case1.cgn --python C:\path\to\python.exe --json
```

全コマンドで `--json` オプションおよび `--iric-root <path>` オプションを利用できます。

---

## E2E 実測ベンチマーク（Rust 版 `iric-cli.exe`）

* **ネイティブソルバー（`Nays2DH`）**: [examples/nays2dh/Case1.cgn](examples/nays2dh/Case1.cgn)（`101×25` 格子 / 2,400 セル、`dt=0.005`・`etime=80.0` = 16,000 ステップ）
  * **事前予測 (`estimate --dry-steps 400`)**: 100 steps (`0.090s`)・400 steps (`0.191s`) → **5.412 秒**（安全率 1.3x 適用: **7.036 秒**）
  * **本番実測 (`run Nays2DH`)**: **6.878 秒**（Python インタープリタ不使用・安全率 1.3x 以内に収まる精度）
* **Python ソルバー（`NaysMini`）**: [examples/naysmini/Case1.cgn](examples/naysmini/Case1.cgn)（`11×5` 格子、`etime=0.05`）
  * **本番実測 (`run NaysMini`)**: **6.066 秒**（自動検出した `Miniconda3\envs\iric\python.exe` を使用、`solution_count=6`）

---

## プロジェクト構成

```text
iric-cli/
├── .github/
│   └── workflows/
│       ├── pages.yml        # main プッシュ時の GitHub Pages 自動デプロイ
│       └── release.yml      # v* タグプッシュ時のポータブル版自動リリース
├── Cargo.toml               # Rust クレート定義 & リリース最適化設定
├── Cargo.lock
├── CHANGELOG.md             # バージョン別変更履歴（リリースノート自動連携）
├── README.md
├── docs/
│   ├── architecture.md       # iRIC v4 内部調査結果と Rust FFI 設計
│   ├── benchmark-protocol.md # AI エージェント・モデル比較実験プロトコル & 実測スコア (Lv.1-4)
│   └── roadmap.md            # ロードマップ・OSS コントリビューション計画
├── site/                     # GitHub Pages (Showcase + 詳細マニュアル + キャプチャ)
│   ├── assets/captures/      # Chrome ヘッドレス自動撮影レポート画像
│   ├── index.html
│   ├── styles.css
│   ├── app.js
│   └── .nojekyll
├── examples/
│   ├── nays2dh/
│   │   └── Case1.cgn        # Nays2DH 検証用サンプル CGNS（計算結果含む）
│   └── naysmini/
│       └── Case1.cgn        # NaysMini 検証用サンプル CGNS（計算結果含む）
├── skills/
│   └── iric-cli/
│       └── SKILL.md         # AI エージェント用スキル定義
└── src/
    ├── main.rs              # clap CLI エントリポイント
    ├── iric_ffi.rs          # iriclib.dll / hdf5.dll 動的ロード & C FFI ラッパー
    ├── env.rs               # 環境・Python インタープリタ解決・definition.xml・実行
    └── ops.rs               # CGNS 検査/生成・条件読み書き・結果抽出・時間試算
```

---

## ドキュメント

* [Web サイト・詳細マニュアル (GitHub Pages)](https://shef-04.github.io/iric-cli/)
* [変更履歴 (CHANGELOG.md)](CHANGELOG.md)
* [AI エージェント比較実験プロトコル (benchmark-protocol.md)](docs/benchmark-protocol.md)
* [アーキテクチャ・iRIC v4 調査メモ](docs/architecture.md)
* [ロードマップ・OSS コントリビューション計画](docs/roadmap.md)
* [AI エージェント用スキル定義 (SKILL.md)](skills/iric-cli/SKILL.md)

## リリース手順

`Cargo.toml` の `version` と一致する `vX.Y.Z` タグをプッシュすると、GitHub Actions（[.github/workflows/release.yml](.github/workflows/release.yml)）が自動実行され、ポータブル版 ZIP・スキル単体 ZIP・`SHA256SUMS.txt` を GitHub Releases へ公開します。

```powershell
git tag -a v0.1.0 -m "Release v0.1.0"
git push origin v0.1.0
```

## ライセンス

[MIT License](LICENSE)
