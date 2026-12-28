#!/usr/bin/env python3
"""画面の文言の鍵の門番。

アプリの `ui::t!("…")` / `ui::tf!("…", …)` から**鍵**を全部抽出し、
鍵の正本 `ui/i18n/keys.json` と突き合わせる。

    python3 ui/gen_i18n.py            # 検査(足りない鍵・余った鍵で止まる)
    python3 ui/gen_i18n.py --missing  # 正本に無い鍵を出す

**鍵は英語です**(2026-08-26 の移行)。日本語は `ui/i18n/ja.json` の訳に
なりました。新しい文言を足したら `python3 ui/gen_lang.py --todo` で
正本に足し、各言語の訳を書いてから生成し直します。
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# **両方のアプリと ui の全部屋を見る**(試験は除く)。
#
# 前は writer だけ main.rs を名指ししていた。writer も途中まで部屋割り
# されていて、cmds.rs・io.rs・view.rs の 187 句を門番が見ていなかった。
# 見ていない鍵の訳は「使われていない訳」に数えられる — つまり門番が
# **生きている訳 135 句を消せ**と言っていた(2026-08-10 に気づいた)。
# 部屋が増えたら足す、ではなく、**glob で全部見る**
#
# **クレートが増えたときも同じ穴が開く**(2026-08-19)。`officework` と
# `face` が後からできたのに、この一覧は3つのままだった。officework の
# 「フォルダを選ぶ画面」の題と face のファイル一覧の札(フォルダ・文書・
# 見た目・様式)が**門番の目の外**にあり、13言語で日本語のまま出ていた。
# 画面の字を持つクレートは全部ここに入れる
SOURCES = sorted(
    p
    for d in ("calc/src", "writer/src", "ui/src", "face/src", "officework/src")
    for p in (ROOT / d).rglob("*.rs")
    if p.name != "tests.rs"
)
# **鍵の正本**(2026-08-26 の移行)。前は lang/src/i18n_en.rs の
# 「日本語の鍵 → 英語」の表でした。鍵が英語になったので、対の表という物が
# 要らなくなり、鍵の一覧だけが残りました
KEYS = ROOT / "ui/i18n/keys.json"


def literal_at(src, i):
    j = i + 1
    while j < len(src):
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == '"':
            return j + 1, src[i:j + 1]
        j += 1
    raise ValueError("unterminated literal")


def strip_tests(src):
    """試験モジュールだけを抜く。**その先の本文は残す。**

    前は最初の `#[cfg(test)]` から**後ろを全部捨てて**いた。1枚のファイルの
    途中に試験モジュールがあると、**その下の本番コードが門番の目に入らない**。
    2026-08-11、`calc/src/py.rs` がまさにその形で、2509 行目の試験より下に
    あった 7 句が**ずっと未訳のまま見えていなかった**(部屋割りで試験が
    外に出て初めて現れた)。

    括弧を数えて塊ごと抜く。`#[cfg(test)] mod tests;`(宣言だけ)は
    そのまま残す — 中身は別のファイルにある
    """
    out = []
    i = 0
    while True:
        cut = src.find("#[cfg(test)]", i)
        if cut < 0:
            out.append(src[i:])
            return "".join(out)
        out.append(src[i:cut])
        j = src.find("{", cut)
        semi = src.find(";", cut)
        if j < 0 or (0 <= semi < j):
            # `mod tests;` の宣言。ここでは何も抜かない
            i = semi + 1 if semi >= 0 else cut + 12
            continue
        depth = 0
        k = j
        while k < len(src):
            if src[k] == "{":
                depth += 1
            elif src[k] == "}":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        i = k + 1


def keys_from(path):
    src = open(path, encoding="utf-8").read()
    src = strip_tests(src)
    # `face` は `ui` に依存しない(絵を描かない層)ので、`lang::i18n::tr(…)` と
    # 直に呼ぶ。前置きを揃えてから走査する — 揃えないと face の札が
    # 見えないままになる。**lang/tests/i18n_consistency.rs の走査と揃えること**
    # **`trf` を先に**(`tr(` を先に直すと `trf(` は素通りする)
    src = src.replace("lang::i18n::trf(", "ui::tf!(")
    src = src.replace("lang::i18n::tr(", "ui::t!(")
    out = []
    # `ui::item!("…")` は一覧の項の鍵(訳すのは見出しだけ)。t!/tf! と同じ鍵。
    # **lang/tests/i18n_consistency.rs の走査と揃えること** — 片方だけ知っていると、
    # 生きている訳を「使われていない」と数えて消せと言い出す(2026-08-10 の一敗)
    # `crate::t!` は ui クレート自身の中の書き方(自分を ui:: と呼べない)。
    # lang/tests/i18n_consistency.rs の走査と揃えること(あちらは置き換えで実装)
    for m in re.finditer(r"(?:ui|crate)::(?:tf?|item)!\(\s*", src):
        j = m.end()
        if j < len(src) and src[j] == '"':
            _, lit = literal_at(src, j)
            out.append(lit)
    # writer/src/rib.rs names some labels by key in its item tables, as
    # `Some("co_editing_mode")`; they are translated at run time, so they are uses.
    if str(path).endswith("writer/src/rib.rs"):
        for m in re.finditer(r'Some\("([a-z][a-z0-9_]*)"\)', src):
            out.append('"' + m.group(1) + '"')
    return out


def table_pairs():
    """鍵の正本を(鍵のリテラル, 種類)で取り出す。

    **鍵を読む道はここ1本にしてください。** 正規表現で読み直すと、行末の
    `\\` で継いだ行が見えません。2026-08-26 に `tools/flip_i18n.py` が
    まさにそれで、19 句を読み落としたまま「取りこぼし 0」と出していました。
    """
    rows = json.loads(KEYS.read_text(encoding="utf-8"))
    return [(escape(r["key"]), r["kind"]) for r in rows if r["kind"] == "msg"]


def escape(s):
    """実行時の文字列 → ソースのリテラルの姿(比べる側と揃える)"""
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def table_keys():
    """鍵の一覧を、ソースのリテラルの姿で"""
    return [k for k, _ in table_pairs()]


def unescape(lit):
    """リテラルを**実行時の文字列**に。行継続(行末の `\\`)も畳む。

    **字面で比べると重複が見えない。** 同じ文を、片方は1行で、片方は
    行末の `\\` で継いで書ける。ソースでは別物でも実行時は同じ鍵なので、
    `HashMap` に畳んだとき**片方の訳が画面に出なくなる**。
    2026-08-11 に 13 の表すべてで3件ずつ見つかった
    """
    s = lit[1:-1] if lit.startswith('"') else lit
    out, i = [], 0
    while i < len(s):
        if s[i] == "\\" and i + 1 < len(s):
            c = s[i + 1]
            if c == "\n":  # 行継続。続く字下げも食う
                i += 2
                while i < len(s) and s[i] in " \t":
                    i += 1
                continue
            out.append({"n": "\n", "t": "\t", "r": "\r"}.get(c, c))
            i += 2
        else:
            out.append(s[i])
            i += 1
    return "".join(out)


def main():
    # **突き合わせは実行時の文字列、印字はソースのリテラル。**
    # 比べるほうを崩さないと重複が見えず、印字するほうを崩すと
    # 骨組みが貼り付けられなくなる(2026-08-11 に後者をやった)
    lit_of = {}
    for p in SOURCES:
        for k in keys_from(p):
            lit_of.setdefault(unescape(k), k)
    used_set = dict.fromkeys(lit_of)  # 順を保った一意化
    table = [unescape(k) for k in table_keys()]
    table_set = set(table)

    missing = [k for k in used_set if k not in table_set]
    extra = [k for k in table_set if k not in used_set]
    dup = {k for k in table if table.count(k) > 1}

    if "--missing" in sys.argv:
        for k in missing:
            print(f"    ({lit_of[k]}, \"\"),")
        return

    ok = True
    if missing:
        ok = False
        print(f"未訳の鍵が {len(missing)} 個(--missing で骨組みを出せます)")
    if extra:
        ok = False
        print(f"使われていない訳が {len(extra)} 個:")
        for k in sorted(extra)[:20]:
            print(f"  {k}")
    if dup:
        ok = False
        print(f"重複した鍵が {len(dup)} 個: {sorted(dup)[:5]}")
    if not ok:
        sys.exit(1)
    print(f"OK: {len(used_set)} 句すべてに訳がある")


if __name__ == "__main__":
    main()
