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

### 実験ログ記録テンプレート（Markdown 表）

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
