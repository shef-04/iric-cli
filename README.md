# iric-cli

**iRIC v4** を Miniconda 非依存の `uv` 環境・ヘッドレス CLI・AI エージェント（`iric-skills`）から扱うための Python CLI ツールです。

GUI（`prepost-gui`）を起動せずに CGNS ファイル（`Case1.cgn` など）を検査・操作し、インストール済みソルバーをコマンドラインから直接実行するための基盤を提供します。

---

## 背景と目的

1. **脱 Miniconda・モダン Python（`uv`）対応**
   * iRIC v4 のインストーラは Python 実行環境として Miniconda を同梱していますが、Python/CGNS API 本体である `iriclib_v4` は標準 Python + CMake + SWIG でビルド可能な構造になっています。
   * `iric-cli` はローカルの iRIC v4 SDK（`sdk/c/bin`）および依存 DLL 群を動的に解決し、`uv` 仮想環境から直接 `import iric` できるようにします。
2. **GUI を介さないヘッドレス計算実行**
   * `prepost-gui` 本体には CLI モードがありませんが、ソルバーの実行自体は `Case1.cgn` を引数に外部プロセスを起動する疎結合な構造です。
   * CLI から条件検査・ソルバー実行を一貫して回せるようにします。
3. **AI エージェント向け `iric-skills` の足場**
   * 構造化出力（`--json`）とスクリプト実行可能な CLI を整備し、将来的に AI エージェントがパラメータ探索や計算ワークフローを自律的に回せるようにします。

---

## クイックスタート

### 前提条件
* Windows 環境に **iRIC v4** がインストールされていること（既定探索パス: `~/iRIC_v4`、または環境変数 `IRIC_ROOT` / `--iric-root` オプションで指定）
* [`uv`](https://docs.astral.sh/uv/) がインストールされていること

### セットアップと動作確認

```powershell
# 1. 仮想環境の作成と依存関係の同期（Python 3.12 + numpy + numba）
uv sync

# 2. SDK・DLL・import iric の接続診断
uv run iric-cli doctor

# 3. ローカルに導入されているソルバー一覧を表示
uv run iric-cli solvers

# 4. 検証用サンプルケースの作成（または既存 examples/naysmini/Case1.cgn の検査）
uv run iric-cli init-case examples\naysmini\Case1.cgn --solver NaysMini --set etime=0.05 --set tuk=0.01 --set dt=0.01
uv run iric-cli inspect examples\naysmini\Case1.cgn

# 5. 計算条件の確認・書き換え
uv run iric-cli cond-get examples\naysmini\Case1.cgn --solver NaysMini
uv run iric-cli cond-set examples\naysmini\Case1.cgn --solver NaysMini --set qp=0.06

# 6. 計算時間の事前試算（静的試算＋2点ショートラン実測外挿）
uv run iric-cli estimate Nays2DH examples\nays2dh\Case1.cgn --dry-steps 800

# 7. ヘッドレスでソルバーを実行し、計算結果サマリを JSON 抽出
uv run iric-cli run Nays2DH examples\nays2dh\Case1.cgn
uv run iric-cli result examples\nays2dh\Case1.cgn --json
```

全コマンドで `--json` オプションおよび `--iric-root <path>` オプションを利用できます。

### Nays2DH による計算時間予測 vs 実測ベンチマーク

`examples/nays2dh/Case1.cgn`（101×25 格子 / 2,400 セル、`dt=0.005`・`etime=80.0` = 16,000 ステップ）での実測比較：

* **事前予測 (`estimate --dry-steps 800`)**: 200 steps (`0.150s`)・800 steps (`0.376s`) から算出 → **6.093 秒**（安全率 1.3x 適用: **7.921 秒**）
* **本番実測 (`run Nays2DH`)**: **5.199 秒**（定常収束に伴い後半の反復が減るため、安全マージン内で高精度に一致）

> **Python ソルバーの `uv` 互換性について**
> ローカル導入されている公式 Python ソルバー（`NaysMini`, `EvaTRiP`, `RiTER_Xsec`）の依存を確認したところ、Miniconda の重い要因である `gdal` には依存しておらず、`numpy` と `numba` のみで `uv` 上で完結動作することを確認しています（`scipy` / `pandas` / `matplotlib` 等が必要な場合は `uv sync --extra science` で導入できます）。

---

## プロジェクト構成

```text
iric-cli/
├── pyproject.toml           # uv / hatchling パッケージ定義 (Python 3.12)
├── .python-version          # ABI 一致用バージョン固定 (3.12)
├── README.md
├── docs/
│   ├── architecture.md      # iRIC v4 内部調査結果とブリッジ設計
│   └── roadmap.md           # iriclib_v4 wheel化〜iric-cli〜iric-skills 構想
├── examples/
│   ├── nays2dh/
│   │   └── Case1.cgn        # Nays2DH 検証用サンプル CGNS（計算結果含む）
│   └── naysmini/
│       └── Case1.cgn        # NaysMini 検証用サンプル CGNS（計算結果含む）
├── skills/
│   └── iric-cli/
│       └── SKILL.md         # AI エージェント用スキル定義
└── src/
    └── iric_cli/
        ├── __init__.py
        ├── bridge.py        # SDK・DLL・ソルバー起動・実測時間計測ブリッジ
        ├── case_ops.py      # definition.xml 解析・CGNS 生成/条件/時間試算/結果抽出
        └── cli.py           # CLI エントリポイント
```

---

## ドキュメント

* [アーキテクチャ・iRIC v4 調査メモ](docs/architecture.md)
* [ロードマップ・OSS コントリビューション計画](docs/roadmap.md)
* [AI エージェント用スキル定義 (SKILL.md)](skills/iric-cli/SKILL.md)

## ライセンス

[MIT License](LICENSE)
