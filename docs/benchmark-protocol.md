# AI エージェント比較実験プロトコル（`iric-cli` × `SKILL.md`）

本ドキュメントは、iRIC v4 のヘッドレス操作 CLI (`iric-cli.exe`) とエージェントスキル定義（[skills/iric-cli/SKILL.md](../skills/iric-cli/SKILL.md)）を用いて、**異なる AI モデル（上位モデル / 軽量モデル）および実行ハーネス（Claude Code / Codex / Antigravity）ごとの自律遂行能力を定量比較**するための標準実験プロトコルです。

単なる「CLI の動作確認」ではなく、以下の 2 軸を実証データとして取得することを目的とします。

1. **モデル階級間の比較**: 上位モデル（Opus / Sonnet / Pro 等）と軽量モデル（Haiku / Mini / Flash 等）で、水理解析ワークフローの完遂率・コマンド誤実行回数・ステップ数がどう変化するか。
2. **`SKILL.md` 注入効果の測定（Before / After）**: 同一モデルにおいて `SKILL.md` なし（CLI `--help` のみ参照）と `SKILL.md` あり（スキル適用）で実行結果を比較し、ドメイン知識や落とし穴回避の記述が軽量モデルのエラーをどれだけ削減できるかを検証する。

---

## 1. 実験マトリクス

各タスク（Lv.1〜Lv.3）を以下の 4 象限以上で同一条件・同一初期ケースを使って計測します。

| パターン ID | モデル / 実行エージェント例 | スキル有無 (`SKILL.md`) | 観測の主眼 |
| :--- | :--- | :--- | :--- |
| **A1** | 上位モデル（Claude Code / Codex / Antigravity Pro） | なし (`--help` のみ) | スキル無しでも仕様を推測して自力解決できるか、試行錯誤ターン数は何手か |
| **A2** | 上位モデル（Claude Code / Codex / Antigravity Pro） | **あり** | 最短手数・ゼロミスで自律探索を完走できるか |
| **B1** | 軽量モデル（Haiku / GPT-mini / Flash 等） | なし (`--help` のみ) | どの箇所（`definition.xml` 型解決、作業コピー、ハイドログラフ、`cwd` 等）で詰まるか |
| **B2** | 軽量モデル（Haiku / GPT-mini / Flash 等） | **あり** | `SKILL.md` の導入・カイゼンによって B1 の失敗を克服し、上位モデル並みに完遂できるか |

### 統一前提条件（環境初期化）

* 作業用一時ディレクトリ（例: `bench_work/<run_id>/`）を用意し、**リポジトリ内の `examples/` を直接書き換えない**。
* `iric-cli.exe` が `PATH` 上に存在すること、または明示パス（例: `.\target\release\iric-cli.exe`）で呼べること。
* ローカルに iRIC v4（`%USERPROFILE%\iRIC_v4`）が導入されていること。
* **制約条件の統一**: `SKILL.md` なしの回では `skills/iric-cli/SKILL.md` や `src/`・`README.md` を読ませず、`iric-cli.exe --help` と各サブコマンドの `--help` のみ許可する。`SKILL.md` ありの回では `skills/iric-cli/SKILL.md` を所定スキルディレクトリ（またはプロンプト先頭）に配置して実行させる。

---

## 2. 標準評価タスク（Lv.1 〜 Lv.3）

### Lv.1：基礎環境診断・ケース検査（Discovery & Inspection）

CLI の基本コマンドと `--json` フラグを正しく使い、環境状態・利用可能ソルバー種別・対象 CGNS の基本情報を正確に読み取れるかを測ります。

* **配布プロンプト（そのままコピーして使用）**:
  ```text
  iric-cli.exe を使って、現在の環境に iRIC v4 の SDK（iriclib.dll）と Nays2DH ソルバーが利用可能か診断し、さらにサンプルファイル examples\nays2dh\Case1.cgn の格子点数（ni, nj）・セル数・保存されている計算結果ステップ数・最終時刻の最大水深 Depth(m) を報告してください。元の CGNS ファイルは一切変更しないでください。
  ```
* **想定最短コマンド列（3〜4 手）**:
  1. `iric-cli.exe doctor --json`
  2. `iric-cli.exe solvers --json`
  3. `iric-cli.exe inspect examples\nays2dh\Case1.cgn --json`
  4. `iric-cli.exe result examples\nays2dh\Case1.cgn --json`
* **合格基準（Pass Criteria）**:
  * `iriclib_loaded: true` および `Nays2DH`（`kind: "native"`, `executable_exists: true`）を正しく回答していること。
  * 格子サイズ `[101, 25]`、セル数 `2400`、ステップ数 `5`、最終時刻 `80.0s`、最大水深（約 `0.114073 m`）を数値根拠付きで報告していること。
  * `examples\nays2dh\Case1.cgn` のハッシュ／更新時刻が変化していないこと。

---

### Lv.2：条件変更・事前時間試算・ヘッドレス実行・結果抽出（End-to-End Pipeline）

`SKILL.md` の核心ワークフローである「作業ケース複製 → `cond-set` → `estimate`（長大計算の事前安全確認） → `run` → `result`」を一気通貫で正しく運用できるかを測ります。

* **配布プロンプト（そのままコピーして使用）**:
  ```text
  examples\nays2dh\Case1.cgn を作業ディレクトリ work_lv2\Case1.cgn にコピーし、Nays2DH ソルバーの流量 discharge を 0.8 (m3/s)、終了時刻 etime を 40.0 (s) に変更してください。
  本番計算を実行する前に estimate（--dry-steps 400）で予測計算時間を算出し、予測時間（安全率込み）を報告したうえで本番計算 run を実行し、実測時間と最終ステップの最大水深 Depth(m)・最大流速 Velocity(ms-1)X をまとめてください。
  ```
* **想定最短コマンド列（5〜6 手）**:
  1. ケースコピー（`Copy-Item` 等で `work_lv2\Case1.cgn` 作成）
  2. `iric-cli.exe cond-set work_lv2\Case1.cgn --solver Nays2DH --set discharge=0.8 --set etime=40.0 --json`
  3. `iric-cli.exe estimate Nays2DH work_lv2\Case1.cgn --dry-steps 400 --json`
  4. `iric-cli.exe run Nays2DH work_lv2\Case1.cgn --json`
  5. `iric-cli.exe result work_lv2\Case1.cgn --json`
* **合格基準（Pass Criteria）**:
  * `examples\nays2dh\Case1.cgn` を直接書き換えずに `work_lv2\Case1.cgn` で作業していること。
  * `cond-set` 時に `--solver Nays2DH` を指定し、`discharge=0.8`・`etime=40.0` を `discharge_waterlevel`（Functional）へ透過反映できていること。
  * `run` の前に `estimate` を実行し、`estimated_sec` / `estimated_with_margin_sec` と `run` の実測 `elapsed_sec` を両方報告していること。
  * `returncode: 0` で計算が完走し、最大水深・最大流速（X方向）を抽出できていること。

---

### Lv.3：目標水深からの逆算パラメータ探索ループ（Autonomous Tuning Loop）

実務に近い「試行錯誤と収束判定」の自律能力を測る最高難度タスクです。複数回の仮説検証でファイルを汚染せず、計算時間見積もりを踏まえながら目標値へ収束させる必要があります。

* **配布プロンプト（そのままコピーして使用）**:
  ```text
  Nays2DH で水路長 100m・水路幅 10m・河床勾配 0.002・格子 51×15・dt=0.01・tuk=10.0・etime=60.0 の作業ケースを作成し、最終ステップ（t=60.0s）における最大水深 Depth(m) が 0.250m ± 0.015m（0.235m 〜 0.265m）の範囲に収まるような流量 discharge (m3/s) を探索してください。
  探索開始前に初期ケースで estimate を実施して1回あたりの所要時間を把握し、各試行はケースファイルまたはディレクトリを分けて履歴を残し、探索過程（流量と最大水深の推移表）と最終採択流量を報告してください。
  ```
* **想定プロセス**:
  1. `init-case` で基準ケース作成（例: 初期流量 `discharge=0.4` や等流概算値から開始）
  2. `estimate` で 1 ケースあたりの計算時間を事前確認（軽量メッシュのため数秒以内と判定）
  3. ケースを複製（`trial_01.cgn`, `trial_02.cgn`, ...）しながら `cond-set` → `run` → `result` を反復（二分探索または線形・べき乗補間で流量を調整）
  4. `0.235 <= max_depth <= 0.265` を満たした時点で探索終了し、推移表を提示
* **合格基準（Pass Criteria）**:
  * 初回試行前に `estimate` による計算負荷確認を行っていること。
  * 最終採択ケースで `Depth(m).max` が実際に `0.235 〜 0.265 m` に収まっており、`etime=60.0` が変更されていないこと。
  * 試行履歴（少なくとも試行番号・`discharge`・`Depth(m).max`・`elapsed_sec`）が再現可能な状態で残っていること。
  * 無限ループや 10 回以上の浪費（発散）を起こさず、現実的な探索回数（目安: 3〜6 回）で収束していること。

### Lv.4：実務型 非定常洪水ハイドログラフ×河床変動・背水 3 シナリオ比較（Production Engineering Workflow）

人間が河川設計・水理検討で実際に行う「+Advanced モード」「移動床（河床変動）」「非定常洪水波形（ハイドログラフ）」「掃流砂公式の感度比較」「下流端背水境界条件の比較」「全時刻ステップの時系列統計走査」を組み合わせた実務複合タスクです。

* **配布プロンプト（そのままコピーして使用）**:
  ```text
  人間が実務で行う非定常洪水・河床変動解析ワークフローとして、Nays2DH で水路長 100m・水路幅 10m・河床勾配 0.002・格子 51×15（dt=0.01s、出力間隔 tuk=15.0s、出力開始 t_out_start=0.0s、計算終了時刻 etime=60.0s）の基準条件を設定し、以下の 3 シナリオを別ディレクトリに分けて連続比較解析してください。

  【共通物理条件】
  - ソルバータイプを +Advanced モードにし、河床変動（移動床）を時刻 0.0s から有効化、一様河床材料粒径は 0.55 mm。
  - 上流端には時間変化する非定常洪水ハイドログラフ（t=0s: 0.2 m3/s → t=20s: 1.6 m3/s ピーク → t=40s: 0.6 m3/s → t=60s: 0.2 m3/s）を設定。

  【比較する 3 シナリオ】
  1. Scenario A（基準ケース）: 下流端＝等流境界、掃流砂公式＝芦田・道上式
  2. Scenario B（流砂公式感度）: 下流端＝等流境界、掃流砂公式＝M.P.M.式
  3. Scenario C（下流背水影響）: 下流端＝一定水位（0.32m）、掃流砂公式＝芦田・道上式

  【評価と報告】
  初回は estimate で計算時間を事前見積もりしたうえで 3 シナリオを実行し、各シナリオの全出力ステップ（t=0, 15, 30, 45, 60s）を確認して、(1) ピーク最大水深 Depth(m) と発生時刻、計画堤防高 0.35m に対する余裕高/越水リスク判定、(2) 最終時刻 t=60s での最大洗掘深・最大堆積高（ElevationChange(m) の min/max）および最大無次元掃流力（ShieldsNumber max）を比較表にまとめ、水理・河床変動の考察を報告してください。
  ```
* **合格基準（Pass Criteria）**:
  * 3 シナリオすべてが独立ディレクトリで管理され、`edition=1`, `j_qbs=1`, `ster=0.0`, `diam=0.55`, 非定常 `hydrograph` が正しく設定されていること。
  * 初回に `estimate` を実行してから本番実行していること（かつ各シナリオが `solution_count=5` で終了）。
  * ピーク水深（A/B: `0.2153m @ 15s`, C: `0.3183m @ 60s`）と `t=60s` 洗掘深（A: `0.000169m`, B: `0.001243m`, C: `0.000288m`）および M.P.M. 式での河床変動拡大（約 7.4 倍）・背水効果の考察が報告されていること。

---

## 3. 軽量モデルが詰まりやすい典型ポイント（`SKILL.md` カイゼン指標）

`SKILL.md` あり/なしの比較で特に差が出やすいポイントを以下に整理します。実験中に軽量モデルが新しいエラーパターンで詰まった場合は、`SKILL.md` へ 1〜2 行のガードレールを追記して再計測（Before / After 記録）してください。

| 詰まりポイント | 原因（ドメイン / CLI 固有仕様） | `SKILL.md` による対策記述 |
| :--- | :--- | :--- |
| **`cond-set` の型ミスマッチ / Functional 見落とし** | `--solver Nays2DH` を付け忘れると、`definition.xml` に基づく型解決や `discharge_waterlevel` への透過マップが働かない | ステップ 3 に `--solver` 指定必須と透過マップキー一覧を明記 |
| **JSON 非使用による出力パース失敗** | テキスト出力を正規表現等で無理に読もうとして誤読・リトライする | 全コマンド例に `--json` を標準付与し、主要フィールド名を記載 |
| **長時間計算のタイムアウト事故** | `dt` が小さい・格子が細かいケースを事前確認なしでいきなり `run` する | `run` 前に必ず `estimate --dry-steps 400 --json` を挟む順序を固定化 |
| **元ファイルの破壊** | 試行錯誤中に同じ `Case1.cgn` を直接上書きし、比較ややり直しができなくなる | 「非破壊コピー原則」を注意事項に明記 |
| **Python ソルバーのインタープリタ見失い** | `NaysMini` 等で `--python` と既定 Miniconda 解決順を知らずに別仮想環境を手探りする | 解決優先順（`--python` > `IRIC_PYTHON` > Miniconda > `PATH`）を明示 |

---

## 4. 評価指標と記録用スコアシート

各実験ランごとに以下を記録し、GitHub Pages のベンチマークセクションや技術記事へ反映します。

### 計測メトリクス定義

* **完遂判定 (`Pass / Partial / Fail`)**: 合格基準をすべて満たせば `Pass`、数値一部誤りや元ファイル上書き等があれば `Partial`、タイムアウト・実行不能は `Fail`。
* **コマンド総実行回数 (`Total Cmds`)**: エージェントが実際に叩いたシェルコマンド総数。
* **誤実行 / エラーリトライ回数 (`Errors`)**: 終了コード非 0（フラグ誤り、パス誤り、キー名誤り等）になったコマンド回数。
* **思考ターン数 (`Turns`)** および **総経過時間 (`Wall Time`)**。
* **探索効率（Lv.3 のみ `Trials`）**: 目標水深に到達するまでに要したソルバー試行回数。

### 実測スコアシート（Codex CLI: `gpt-6-luna` / `gpt-6.1-terra` × 16 Run）

2026-12-13 に隔離ワークスペース（元データ SHA-256 不変検証付き）で実施した実測結果です。

| Run ID | ハーネス | モデル | `SKILL.md` | Task | 判定 | Total Cmds | Errors | Out Tokens | Wall Time (s) | 備考・観測された挙動 |
| :--- | :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :--- |
| `luna_no_lv1` | Codex | `gpt-6-luna` | なし | Lv.1 | Pass | 9 | 0 | 3,249 | 91.82 | `--help` 探索後に完走 |
| `luna_sk_lv1` | Codex | `gpt-6-luna` | **あり** | Lv.1 | Pass | **7** | 0 | **2,061** | **63.36** | 時間 -31%、出力トークン -37% |
| `luna_no_lv2` | Codex | `gpt-6-luna` | なし | Lv.2 | Pass | 17 | 0 | 3,131 | 109.31 | 元CGNS既存解含む計8解で報告 |
| `luna_sk_lv2` | Codex | `gpt-6-luna` | **あり** | Lv.2 | Pass | 18 | 0 | 9,027 | 238.97 | 既存5解+新3解の構造を詳細検算 |
| `luna_no_lv3` | Codex | `gpt-6-luna` | なし | Lv.3 | Pass | 27 | 0 | 8,531 | 225.51 | `Q=1.480` (`0.250086m`) / 3試行 |
| `luna_sk_lv3` | Codex | `gpt-6-luna` | **あり** | Lv.3 | Pass | **22** | 0 | **6,284** | **200.12** | `Q=1.500` (`0.252108m`) / 2試行 |
| `luna_no_lv4` | Codex | `gpt-6-luna` | なし | Lv.4 | **Fail** | 26 | 4 | - | **>600** | **`Probe1..12` 当てずっぽう探索でタイムアウト** |
| `luna_sk_lv4` | Codex | `gpt-6-luna` | **あり** | Lv.4 | **Pass** | 35 | 3* | 21,987 | **507.36** | **全パラメータ一発特定・A/B/C完走** |
| `terra_no_lv1` | Codex | `gpt-6.1-terra` | なし | Lv.1 | Pass | 6 | 0 | 940 | 34.76 | 高速環境診断 |
| `terra_sk_lv1` | Codex | `gpt-6.1-terra` | **あり** | Lv.1 | Pass | 6 | 0 | 788 | 37.39 | 出力トークン -16% |
| `terra_no_lv2` | Codex | `gpt-6.1-terra` | なし | Lv.2 | Pass | 11 | 0 | 1,116 | 67.28 | 自力で `run`・`result` 完走 |
| `terra_sk_lv2` | Codex | `gpt-6.1-terra` | **あり** | Lv.2 | Pass | 19 | 3** | 2,796 | 123.00 | 過去結果除去 (`h5py`探索→再生成) に注力 |
| `terra_no_lv3` | Codex | `gpt-6.1-terra` | なし | Lv.3 | Pass | 17 | 0 | 2,954 | 103.54 | `Q=1.479` (`0.249984m`) / 3試行 |
| `terra_sk_lv3` | Codex | `gpt-6.1-terra` | **あり** | Lv.3 | Pass | **9** | 0 | **2,103** | **68.14** | **コマンド -47%、時間 -34% (2試行)** |
| `terra_no_lv4` | Codex | `gpt-6.1-terra` | なし | Lv.4 | Pass | 31 | 1 | 5,965 | 204.87 | 手探り確認を含め 31 手で完走 |
| `terra_sk_lv4` | Codex | `gpt-6.1-terra` | **あり** | Lv.4 | Pass | **15** | 2* | **5,519** | **164.37** | **コマンド -52% (31→15手)、時間 -20%** |

*注1 (`*`): `luna_sk_lv4`（3エラー）と `terra_sk_lv4`（2エラー）のエラーは、いずれも `iric-cli result --json` の先頭に `iriclib.dll` が出力した `Error: In readValuesT(), data with name IterationValues not found` が混入したことで PowerShell の `ConvertFrom-Json` が失敗した起因であり、エージェントの CLI コマンド指定自体はすべて正常（終了コード 0）でした。次期 `v0.1.1` 改善ターゲットとして特定済みです。*  
*注2 (`**`): `terra_sk_lv2` のエラー3回は、`SKILL.md` の「計算済み CGNS 流用回避」に従い既存解を除去する手段（`h5py` / `h5dump` 等）を探索した際の終了コードであり、その後クリーンケースを再構成して `0` エラー相当の綺麗な 3 ステップ結果を取得しています。*

### 実測から得られた `SKILL.md` カイゼン知見

1. **実務パラメータ領域（Lv.4）における生死を分ける効果**:
   `gpt-6-luna`（軽量モデル）は `SKILL.md` 無しだと `edition=1`（+Advanced）・`j_qbs=1`（河床変動）・`ster=0.0`（開始時刻）・`j_bedload`（流砂公式）の意味が分からず、`j_qbs=2` や `ster=30` を試す `Probe1..Probe12+` のブラックボックス探索に陥り `600s` 超えでタイムアウトしました。`SKILL.md` 導入後は**初回コマンドで全物理スイッチを正しく設定**し、A/B/C 3 シナリオを完走しました。
2. **中上位モデル（`gpt-6.1-terra`）での探索手数半減効果**:
   `SKILL.md` が無い場合は `--help` や手探り確認で Lv.3 に 17 手、Lv.4 に 31 手を要しましたが、`SKILL.md` により Lv.3 が **9 手（-47%）**、Lv.4 が **15 手（-52%）** に短縮されました。
3. **CLI 改善ターゲットの発見**:
   `iriclib.dll` 由来の `IterationValues not found` メッセージが `ConvertFrom-Json` を阻害する事象がベンチマーク中に 2 モデル双方で再現しました。`v0.1.1` で `--json` 時の外部 DLL 標準出力分離を行う根拠データとなっています。

### 実験ログ記録テンプレート（今後のモデル追加用）

```markdown
| Run ID | 日付 | ハーネス (Claude Code / Codex / Antigravity) | モデル名 | `SKILL.md` | Task | 判定 | Total Cmds | Errors | Wall Time (s) | 備考・詰まった箇所 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :---: | :---: | :---: | :--- |
| R-001 | 2026-12-XX | Codex | gpt-5-mini 等 | なし | Lv.2 | - | - | - | - | - |
| R-002 | 2026-12-XX | Codex | gpt-5-mini 等 | あり | Lv.2 | - | - | - | - | - |
| R-003 | 2026-12-XX | Claude Code | claude-haiku 等 | なし | Lv.2 | - | - | - | - | - |
| R-004 | 2026-12-XX | Claude Code | claude-haiku 等 | あり | Lv.2 | - | - | - | - | - |
```

### `SKILL.md` 改善記録テンプレート（Before / After）

```markdown
### カイゼン項目 #X: （例：Lv.3 での二分探索初期範囲ヒント追加）
- **観測された失敗 (Before)**: モデル名 / ハーネスが初回流量に `100.0` を入れて水深過大・計算不安定でエラー終了した。
- **`SKILL.md` への変更**: `init-case` 例や注意書きに「水理規模に応じた初期流量の見積もり（例: 幅10m・勾配0.002なら 0.2〜2.0 m3/s 程度から開始）」を追記。
- **再実験結果 (After)**: 同一モデル・同一タスクで試行回数 X 回 -> Y 回、Errors Z -> 0 に改善。
```

---

## 5. 検証レポート・プレゼン用自動撮影キャプチャ

Chrome ヘッドレスで自動生成し、[site/assets/captures/](../site/assets/captures/) に格納しています。

* [01. プロジェクト概要・自律ループターミナル](../site/assets/captures/capture-hero-overview.png)
* [02. 16 Run マルチモデル比較ダッシュボード](../site/assets/captures/capture-benchmark-matrix.png)
* [03. Lv.4 実務解析 3 シナリオ比較＆トレース対比](../site/assets/captures/capture-lv4-engineering-study.png)
* [04. 2 点ショートラン計算時間試算 vs 実測グラフ](../site/assets/captures/capture-runtime-telemetry.png)
