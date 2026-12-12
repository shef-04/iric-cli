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
# 1. 仮想環境の作成と依存関係の同期（Python 3.12 + numpy）
uv sync

# 2. SDK・DLL・import iric の接続診断
uv run iric-cli doctor

# 3. ローカルに導入されているソルバー一覧を表示
uv run iric-cli solvers

# 4. CGNS ファイルの概要を確認
uv run iric-cli inspect path\to\Case1.cgn

# 5. ヘッドレスでソルバーを実行（例: Nays2DH / NaysMini）
uv run iric-cli run Nays2DH path\to\Case1.cgn
```

全コマンドで `--json` オプション（`doctor` / `solvers` / `inspect`）および `--iric-root <path>` オプションを利用できます。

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
└── src/
    └── iric_cli/
        ├── __init__.py
        ├── bridge.py        # SDK・DLL・ソルバー解決ブリッジ
        └── cli.py           # CLI エントリポイント (doctor/solvers/inspect/run)
```

---

## ドキュメント

* [アーキテクチャ・iRIC v4 調査メモ](docs/architecture.md)
* [ロードマップ・OSS コントリビューション計画](docs/roadmap.md)

## ライセンス

[MIT License](LICENSE)
