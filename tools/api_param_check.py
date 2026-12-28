#!/usr/bin/env python3
"""Check that the calls written in the mapping table match the real ones.

    .venv/bin/python tools/api_param_check.py             # run the check
    .venv/bin/python tools/api_param_check.py --self-test # see that the check works

**Run this with a Python that has the packages installed.** openpyxl, python-docx,
officework and mcp are required. With a plain `python3` not a single receiver can be
imported, so the tool stops and reports that 48 receivers could not be imported.
Stopping instead of passing silently is the right behaviour, but you then have to go
looking for what to fix. CI runs `pip install` first and then uses `python3`.

The owner decided on 2026-08-25 that the parameters must be checked properly.

The `officework` column of the mapping table (`tools/api_coverage.py`) lists calls such as
`Doc.open(path)` and `d.replace(before, after)`. They are written by hand, so nobody
notices when they drift away from the real thing. This tool imports the calls that are
written down and checks them.

It looks at three things.

. whether the name really exists (is a row marked ✅ when `Doc.render` does not exist?)
. whether the number of arguments matches (does `d.replace(before, after)` take two?)
. whether the keyword names match (is there a `rows=` argument?)

Only the ✅ rows are checked. ✍, empty and ❌ mean there is no call yet, or there is
nothing to call. The upstream columns (python-docx / openpyxl) are checked as well when
they are filled in.

**The receiver letters are fixed.** `d` is Doc, `b` is Book, `p` is Paragraph,
`r` is Run, `c` is Cell, `s` is Sheet and `t` is Table.
"""
import ast
import importlib
import inspect
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).parent))
# **綴りの中身を見ます。** `.venv` に入れた写しは古いことがあります
# (2026-08-25 に実際、mcp.py の入っていない写しを見て「無い」と出しました)
sys.path.insert(0, str(ROOT / "pysheet"))
import api_coverage  # noqa: E402

# 受け取り手の字 → 引く先。**1つの字が2つを指すことがあります**。
# `c` は文書の表のセルにも、シートのセルにも使います。
# どちらかにあれば合っている、と見ます
RECEIVERS = {
    "d": [("officework.doc", "Doc")],
    "b": [("officework.sheet", "Book")],
    "p": [("officework.doc", "Paragraph")],
    "r": [("officework.doc", "Run")],
    "c": [("officework.sheet", "Cell"), ("officework.doc", "Cell")],
    "s": [("officework.sheet", "Sheet")],
    "t": [("officework.doc", "Table"), ("officework.sheet", "Table")],
    "ws": [("openpyxl.worksheet.worksheet", "Worksheet")],
    "wb": [("openpyxl.workbook", "Workbook")],
    "cell": [("docx.table", "_Cell")],
    "section": [("docx.section", "Section")],
    "mcp": [("officework", "mcp")],
}
# **実物を作ってから引くもの。**
# `Workbook.properties` のように `__init__` の中で足す属性は、
# クラスを引いても出てきません(2026-08-25 に8件これで誤って落ちました)
SAMPLES = {
    ("openpyxl.workbook", "Workbook"): lambda C: C(),
    ("openpyxl.worksheet.worksheet", "Worksheet"): lambda C: __import__(
        "openpyxl").Workbook().active,
}

# 名前で直に書いてあるもの
DIRECT = {
    "Doc": ("officework.doc", "Doc"),
    "Book": ("officework.sheet", "Book"),
    "docx.Document": ("docx", "Document"),
    "load_workbook": ("openpyxl", "load_workbook"),
    "Workbook": ("openpyxl", "Workbook"),
}

# 値の見本。字の意味は問わないので、数と名前だけ見ます
_value = re.compile(r"^[^=]+$")


# 引けなかった受け取り手。**黙って飛ばすと「全部合っています」と出ます**
# (2026-08-25 — officework が引けていないのに 88 行合格と出しました)
unchecked = set()


def look_up(name: str):
    """`officework.doc.Doc` のような名前を引く。無ければ None"""
    src_of = DIRECT.get(name)
    if src_of is None:
        return None
    return _actual(src_of)


def receiver(text: str):
    """その字が指す物を全部返す。どれか1つにあれば合っています"""
    return [x for x in (_actual(y) for y in RECEIVERS.get(text, [])) if x is not None]


def _resolve(name: str):
    """`officework.doc.Doc` を引く。

    **`officework.doc` は import できません。** 包みの中の属性であって、
    サブモジュールではないからです。import できる所まで import して、
    残りは属性で辿ります(2026-08-25 — ここを間違えて officework の
    88 行を1つも見ないまま「全部合っています」と出していました)。
    """
    section = name.split(".")
    item, i = None, 0
    for i in range(len(section), 0, -1):
        try:
            item = importlib.import_module(".".join(section[:i]))
            break
        except ImportError:
            continue
        except SystemExit as e:
            # 足りない物を告げて止まる包みがあります(officework.mcp は
            # `mcp` が無いと SystemExit します)。飲み込まずに控えます
            unchecked.add(f"{name} — {e}")
            return None
    if item is None:
        return None
    for member in section[i:]:
        item = getattr(item, member, None)
        if item is None:
            return None
    return item


def _actual(src_of):
    mod, attr = src_of
    C = _resolve(f"{mod}.{attr}")
    if C is None:
        return None
    make = SAMPLES.get(src_of)
    if make is None:
        return C
    try:
        return make(C)
    except Exception:
        return C        # 作れなければクラスのまま見ます


# 呼び方1つ。`受け手.名前(引数)` か `受け手.名前` の形
CALL = re.compile(r"^([A-Za-z_][\w.]*)\.(\w+)(\((.*)\))?$")


def split_at_py(form: str):
    """`A / B` で並べてあるものを1つずつに割る。

    `(col_span / v_merge) / s.merge_cells(…)` のように括弧の中に
    `/` が入ることがあるので、*括弧の外の `/`* だけで割ります。
    """
    out, depth, current = [], 0, ""
    for ch in form:
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth -= 1
        if ch == "/" and depth == 0:
            out.append(current)
            current = ""
        else:
            current += ch
    out.append(current)
    return [x.strip() for x in out if x.strip()]


def _assign_lhs(form: str) -> str:
    """括弧の外に `=` があれば、その左を返す。無ければそのまま"""
    depth = 0
    for i, ch in enumerate(form):
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth -= 1
        elif ch == "=" and depth == 0:
            if form[i:i + 2] == "==" or (i and form[i - 1] in "=<>!"):
                return form.strip()
            return form[:i].strip()
    return form.strip()


def count_up(args: str):
    """`前, 後` から (位置の数, キーワードの名前) を出す。

    `…` は「ここに何か入る」の印なので、数えません。
    """
    if args is None or not args.strip():
        return 0, []
    positions, keys = 0, []
    for x in args.split(","):
        x = x.strip()
        if not x or x == "…":
            continue
        m = re.match(r"^(\w+)=", x)
        if m:
            keys.append(m.group(1))
        else:
            positions += 1
    return positions, keys


def check(form: str, where_at: str, bad: list):
    for one_of in split_at_py(form):
        # 代入の左だけ見ます(`p.style = '箇条書き'` は p.style を見る)。
        # **括弧の外の `=` だけ**です。`d.render(値, rows=行)` の `=` は
        # キーワード引数なので、ここで切ると呼び方が壊れて素通りします
        left = _assign_lhs(one_of)
        if left.startswith("(") or left in ("—", ""):
            continue
        m = CALL.match(left)
        if not m:
            continue
        recv, member, _paren, args = m.groups()
        cands = [x for x in [look_up(recv)] if x is not None] or receiver(recv)
        if not cands:
            # **知らない字は控えます。** 飛ばした物を黙っていると、
            # 何も見ないまま「合っています」と出ます
            if recv in RECEIVERS or recv in DIRECT:
                unchecked.add(f"{recv}({where_at})")
            continue
        existed = [x for x in cands if hasattr(x, member)]
        if not existed:
            name = "・".join(sorted({_name(x) for x in cands}))
            bad.append((where_at, left, f"{recv}({name})に {member} がありません"))
            continue
        if args is None:
            continue        # 属性を読むだけ。数える物がありません
        # **どれか1つで通ればよい**ので、全部の言い分を集めてから決めます
        notes = [_arity_check(x, member, args, recv) for x in existed]
        if any(v is None for v in notes):
            continue
        bad.append((where_at, left, notes[0]))


def _name(item) -> str:
    return item.__name__ if isinstance(item, type) else type(item).__name__


def _arity_check(item, member: str, args: str, recv: str):
    """合っていれば None、ずれていれば理由の字を返す"""
    content = getattr(item, member)
    if not callable(content):
        return f"{member} は呼べません(属性です)"
    try:
        signature = inspect.signature(content)
    except (TypeError, ValueError):
        return None         # C で書いた物は署名が取れません
    positions, keys = count_up(args)
    accept, anything, key_name, required = 0, False, set(), 0
    for prm in signature.parameters.values():
        if prm.name == "self":
            continue
        if prm.kind in (prm.VAR_POSITIONAL, prm.VAR_KEYWORD):
            anything = True
        elif prm.kind is prm.KEYWORD_ONLY:
            key_name.add(prm.name)
        else:
            accept += 1
            key_name.add(prm.name)
            if prm.default is prm.empty:
                required += 1
    if anything:
        return None
    if positions > accept:
        return f"{positions} 個渡していますが、{member} が受けるのは {accept} 個です"
    if "…" not in args and positions + len(keys) < required:
        return f"{positions + len(keys)} 個渡していますが、{member} は {required} 個要ります"
    for k in keys:
        if k not in key_name:
            return f"{member} に {k}= という引数はありません"
    return None


def self_test() -> int:
    """**信じる前に、落ちる所を見る**(`ribbon_parse` と `api_coverage` と同じ作法)。

    表をわざと6通り崩して、この検査が言うことを確かめます。言わなくなったら、
    「呼び方は全部合っています」は何も見ていない字になります。

    表のファイルは触りません。崩した字を直に `check()` へ渡します。
    """
    BREAK_IT = [
        ("属性の綴り違い", "r.strikee"),
        ("呼び方の綴り違い", "d.replaceee(前, 後)"),
        ("引数が多い", "d.replace(前, 後, 余分)"),
        ("A / B の左が違う", "r.boldish / c.font"),
        ("A / B の右が違う", "r.bold / c.fontish"),
        ("代入の左が違う", "p.alignish = 'left'"),
    ]
    n_bad = []
    for case_name, form in BREAK_IT:
        bad = []
        check(form, "自己試験", bad)
        print(f"  {case_name}: {bad[0][2] if bad else '**何も言いません**'}")
        if not bad:
            n_bad.append(case_name)
    # 正しい字では黙ること(何にでも文句を言う検査も役に立ちません)
    bad = []
    for form in ("r.bold / c.font", "d.replace(前, 後)", "p.align = 'left'"):
        check(form, "自己試験", bad)
    print(f"  正しい字のとき: {bad or '何も言いません(正しい)'}")
    if n_bad or bad:
        print("::error::呼び方の検査が効いていません", file=sys.stderr)
        return 1
    print("呼び方の検査は6通りの崩し方すべてで落ちます")
    return 0


def main() -> int:
    if "--self-test" in sys.argv:
        return self_test()
    bad = []
    seen = 0
    for row in api_coverage.rows():
        if row.mark != "✅" or not row.ow:
            continue
        seen += 1
        check(row.ow, f"{row.tab}/{row.ja}", bad)
        for x in (row.pd, row.op):
            if x and x != "—":
                check(x, f"{row.tab}/{row.ja}", bad)
    if unchecked:
        print(f"**{len(unchecked)} 件の受け取り手が引けませんでした。**", file=sys.stderr)
        print("引けないまま通すと、何も見ないで「合っています」と出ます。"
              "足りない包みを入れてください。\n", file=sys.stderr)
        for x in sorted(unchecked):
            print(f"  {x}", file=sys.stderr)
        return 1
    if not bad:
        print(f"対応表の ✅ {seen} 行、呼び方は全部合っています")
        return 0
    print(f"**呼び方が {len(bad)} 箇所ずれています。**", file=sys.stderr)
    print("表を直すか、実物を作ってください"
          "(まだ無い物は ✅ ではなく空にします)。\n", file=sys.stderr)
    for where_at, writing, why in bad:
        print(f"  {where_at}", file=sys.stderr)
        print(f"      {writing} — {why}", file=sys.stderr)
    return 1


if __name__ == "__main__":
    sys.exit(main())
