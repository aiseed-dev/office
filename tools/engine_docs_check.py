#!/usr/bin/env python3
"""Check the documents published together with the engine (officework on PyPI).

    python3 tools/engine_docs_check.py           # check that everything is in place
    python3 tools/engine_docs_check.py --screen  # show where the screen words appear

The list is `docs/engine-docs.txt`. The files stayed in place when this list was made (2026-08-26),
but api-coverage, docx-xlsx-differences and manuscript-manual moved in 0.15.0; stubs remain at their old paths and are not listed.
This list is the only place that says what gets published.

There are four checks.

1. every path in the list exists
2. the Japanese and English pairs are complete (English is the original; PyPI readers
   read English)
3. the links in `pysheet/README.md` point at something in the list
4. how often screen words (ribbon, button, panel and so on) appear

Only check 4 never fails. The mapping table is looked up from the buttons on screen, so
those words belong there. The tool just counts them and prints the count, and a person
decides whether it has grown. `--screen` also prints where they appear.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST_FILE = ROOT / "docs/engine-docs.txt"

# 画面が要る話の目印。日本語と英語の両方を見ます
SCREEN_JA = ("リボン", "ボタン", "パネル", "ダイアログ", "右クリック")
SCREEN_EN = ("ribbon", "button", "panel", "dialog", "right-click")

# 数えない物。権利の表示は、画面の話ではなく出どころの話です
NOT_COUNTED = {"LICENSE", "NOTICE.md"}


def list_of_files() -> list:
    """The paths in the list. Lines starting with `#` and blank lines are notes"""
    out = []
    for line in LIST_FILE.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            out.append(line)
    return out


def pairs_of(paths: list) -> list:
    """日英の対の欠け。`docs/ja/x` に対する `docs/en/x` を見ます"""
    present = set(paths)
    bad = []
    for p in paths:
        if "/ja/" in p and p.replace("/ja/", "/en/") not in present:
            bad.append(f"{p} は一覧にありますが、英語版が一覧にありません")
        if "/en/" in p and p.replace("/en/", "/ja/") not in present:
            bad.append(f"{p} は一覧にありますが、日本語版が一覧にありません")
    return bad


# PyPI の頁が指してよい、一覧の外の物。**作る側の資料へ「リポジトリの中に
# あります」と断って案内する分**です(在庫台帳など)。読者を公開しない物へ
# 黙って送るのとは違うので、ここに名前を書いて許します
MAY_BE_OUTSIDE = {
    "docs/pysheet-compat.ja.adoc",   # 互換の在庫台帳。README が「in the repo」と断る
}


def pypi_no_link(paths: list) -> list:
    """Whether the docs/ paths the PyPI page points at are in the list.

    **A link outside the list sends readers to something that is not published.**
    Only files that are introduced with a note are allowed, through `MAY_BE_OUTSIDE`.
    """
    src = (ROOT / "pysheet/README.md").read_text(encoding="utf-8")
    present = set(paths) | MAY_BE_OUTSIDE
    bad = []
    for m in re.finditer(r"\]\(([^)]*docs/[^)#]+)", src):
        target = "docs/" + m.group(1).split("/docs/")[-1]
        if not (ROOT / target).exists():
            bad.append(f"pysheet/README.md が指している {target} がありません")
        elif target not in present:
            bad.append(f"pysheet/README.md が {target} を指していますが、一覧にありません")
    return bad


# **エンジンだけで使える冊子**。一覧から落ちたら気づくための控えです。
# 一覧を消しても検査が緑のままなら、見張っていることになりません
ENGINE_BOOKS = (
    "python-manual", "functions", "df-manual", "tutorial-word",
    "tutorial-calc", "docx-xlsx-differences", "api-coverage", "manuscript-manual",
)


# 一覧から落ちてはいけない物。PyPI の頁は公開の入り口そのものです
ALWAYS = ("pysheet/README.md", "LICENSE", "NOTICE.md")


def dropped_ones(paths: list) -> list:
    """一覧から落ちた冊子。**消しても緑にならないため**の見張りです"""
    present = set(paths)
    bad = [f"{p} が一覧から落ちています" for p in ALWAYS if p not in present]
    for n in ENGINE_BOOKS:
        for d in ("ja", "en"):
            p = f"docs/{d}/{n}.adoc"
            if (ROOT / p).exists() and p not in present:
                bad.append(f"{p} は実在しますが、一覧から落ちています")
    return bad


def screen_words(paths: list) -> dict:
    """画面の言葉が出る回数。**落としません** — 数えて出すだけです"""
    out = {}
    for p in paths:
        if pathlib.Path(p).name in NOT_COUNTED:
            continue
        t = (ROOT / p).read_text(encoding="utf-8")
        go = SCREEN_JA if "/ja/" in p else SCREEN_EN
        n = {w: len(re.findall(w, t, re.I)) for w in go}
        n = {k: v for k, v in n.items() if v}
        if n:
            out[p] = n
    return out


def main() -> int:
    paths = list_of_files()
    bad = [f"{p} がありません" for p in paths if not (ROOT / p).exists()]
    bad += pairs_of(paths)
    bad += pypi_no_link(paths)
    bad += dropped_ones(paths)

    if "--screen" in sys.argv:
        for p, n in screen_words(paths).items():
            print(f"{p}")
            t = (ROOT / p).read_text(encoding="utf-8").splitlines()
            go = SCREEN_JA if "/ja/" in p else SCREEN_EN
            for i, line in enumerate(t, 1):
                if any(re.search(w, line, re.I) for w in go):
                    print(f"  {i:5} {line.strip()[:100]}")
        return 0

    if bad:
        print(f"::error::エンジンと公開する文書の一覧が合っていません({len(bad)} 件)",
              file=sys.stderr)
        for w in bad:
            print(f"  {w}", file=sys.stderr)
        return 1

    n = len(screen_words(paths))
    print(f"エンジンと公開する文書 {len(paths)} 件、そろっています。"
          f"画面の言葉が出る冊子は {n} 件です(--screen で場所が出ます)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
