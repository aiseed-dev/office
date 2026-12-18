#!/usr/bin/env python3
"""**単体の `run()` にあって officework に無い仕掛けを数える**(2026-08-21)。

配るのは `officework` の1本です。`calc` と `writer` の単体は開発と試験の
道具として残っています。ところが**起動のときの仕掛けが単体の `run()` の
中に書いてある**と、配っているアプリでは動きません。

## この検査が見つけた実物

2026-08-21 に数えて、**2つ**見つかりました。どちらも実機で確かめています。

* **自動復旧の控え** — 表も文章も、控えを1つも取っていませんでした。
  書き替えて落ちると、打った分は全部失われます
* **式から呼ぶ Python の関数(UDF)** — `funcs/*.py` を読む所が
  呼ばれておらず、`=倍(A1)` が `#NAME?` になっていました

どちらも単体を起こせば動くので、開発中は気づけません。

## 直し方

`officework/src/main.rs` から呼ぶようにします。単体にしか要らない物
(開発用の旗など)は、下の `単体だけ` に理由を書いてください。

## 見方の限界

**字面で呼び出しの名前を拾うだけ**です。名前が同じでも別の物かもしれず、
名前が違っても同じ仕事をしているかもしれません。*これは思い出す仕掛けで、
証明ではありません* — 出てきた名前を人が見て、要るかどうかを決めます。

## 使い方

    python3 tools/unification_gap_check.py
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

# **単体にしか要らない物**。鍵は呼び出しの名前、値は理由。
unit_only = {
    "new": "画面を作る所。officework は 作る表() / 作る文書() で作る",
    "font_data": "書体の登録。officework は自分で登録している",
    "start": "受け口(rpc::start)。officework は自分の名前で1つ開く",
    "observe_keystrokes": "JO_KEYLOG を立てたときだけの開発用。配る形では動かない",
    "forget": "上の開発用と対",
    "quit": "終わり方。officework は自分の窓で決める",
    "request_quit": "同上",
    "commit": "終わる前の打ちかけの確定。officework は 書きかけの名前() で見る",
    "release_lock": "錠は Drop で外す(両方の画面が持っている)",
    "bind_ui_scale_keys": "officework は bind_ui_scale_keys_with で結ぶ(見ているタブの画面へ向ける)",
    "set_col_xlsx": "JO_SELFTEST を立てたときだけの画面の自己診断。開発用で、配る形では動かさない",
    "write_recover": "控えは officework の見張りが取る(2026-08-21 に移した)",
    # 言葉の部品(判定や小道具)は仕掛けではない
    "as_ref": "小道具", "as_secs": "小道具", "clamp": "小道具",
    "elapsed": "小道具", "is_ok": "小道具",
    "is_some": "小道具", "name": "小道具", "var": "小道具", "var_os": "小道具",
}

ignored = {"if", "match", "for", "while", "px", "size", "format", "Some", "None", "vec"}


def main_of(path: pathlib.Path, fn: str) -> str:
    s = path.read_text(encoding="utf-8")
    m = re.search(rf"^pub fn {fn}\(\) \{{\n", s, re.M)
    if not m:
        sys.exit(f"::error::{path} に {fn}() がありません(書き方が変わった?)")
    i, depth = m.end(), 1
    while i < len(s) and depth:
        if s[i] == "{":
            depth += 1
        elif s[i] == "}":
            depth -= 1
        i += 1
    return s[m.end() : i]


def call_re(s: str) -> set[str]:
    """呼び出しの名前。**`::` の最後の部分で比べます。**

    同じ物を `crate::py::start_udf_watch` と `calc::start_udf_watch` の
    ように別の道から呼ぶので、頭を付けたままだと別物に見えます。
    """
    # **説明の中の字は数えません。** 「after startup (ui::…)」のような説明の
    # 中の語が、呼び出しに見えていました(2026-10-17)
    code = "\n".join(re.sub(r"\s//.*$|^\s*//.*$", "", l) for l in s.split("\n"))
    out = {
        m.split("::")[-1]
        for m in re.findall(r"\b([a-zA-Z_:]*[a-z_]{3,})\s*\(", code)
    }
    return out_filter(out)


def out_filter(xs: set[str]) -> set[str]:
    return {x for x in xs if x not in ignored}


def main() -> int:
    calc = call_re(main_of(ROOT / "calc/src/lib.rs", "run"))
    writer = call_re(main_of(ROOT / "writer/src/lib.rs", "run"))
    office = call_re((ROOT / "officework/src/main.rs").read_text(encoding="utf-8"))

    # **読めなくなったら落ちる。** 静かに緑になるのが一番悪い
    if len(calc) < 20 or len(writer) < 20 or len(office) < 50:
        print(
            f"::error::呼び出しが拾えていません(表 {len(calc)} / 文章 {len(writer)} / "
            f"統合 {len(office)})。書き方が変わった?"
        )
        return 1

    rest = sorted((calc | writer) - office - set(unit_only))
    for x in rest:
        where_at = "/".join(n for n, s in (("表", calc), ("文章", writer)) if x in s)
        print(
            f"::error::{x} は {where_at} の run() にありますが、officework にはありません。"
            "配る形で動かない仕掛けかもしれません — officework から呼ぶか、"
            "tools/unification_gap_check.py の 単体だけ に理由を書いてください"
        )
    if rest:
        return 1

    remainder = sorted(set(unit_only) - (calc | writer))
    if remainder:
        print(
            f"::error::単体だけ に書いてあるのに、もう run() に無い物があります: "
            f"{remainder}。表から消してください"
        )
        return 1

    print(
        f"単体の run() の仕掛けは、全部 officework にもあります"
        f"(表 {len(calc)} / 文章 {len(writer)} を見て、単体だけと書いた物が {len(unit_only)})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
