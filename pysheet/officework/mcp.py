"""officework を **MCP の道具**として差し出す(2026-08-15)。

**向きが逆になる。** これまでは officework が AI を呼んでいた。ここでは
**AI の側**(利用者が動かしている Claude Code / Claude Desktop / その他の
MCP の客)が officework を道具として使う。

    「いま開いている表の B 列を合計して、下に置いて」
    「申込書の氏名と住所を埋めて、PDF にして」

と利用者が自分の AI に言えば、その AI がここの道具を呼んで officework を
操ります。**表の道具と文書の道具があります**(文書の方は `doc_` で始まる)。

# なぜこの形か

1. **契約の話が消える。** 枠を使うのは利用者と、その人が選んだ AI の
   製品との間。officework は「ログインと枠を提供する」場面を持たない
2. **どの客からでも使える。** Claude Code でも Claude Desktop でも、
   MCP を話す物なら何でも
3. **薄い。** 芯は既にある — 表は AF_UNIX の受け口(ops の 52 命令)を
   持ち、`officework.app.sheet` がその橋。文章にも同じ受け口があります。
   ここはそれを道具の名前で包むだけ

# 使い方

    pip install "officework[mcp]"

客の設定に足す(Claude Code なら `claude mcp add`、Claude Desktop なら
設定ファイル):

    officework-mcp

**aiseed office が動いている必要がある。** 動いていなければ、そう言って
断ります(黙って空を返しません)。文書の道具を呼んだのに表が前に出て
いるときも、そう言います。

# 何を渡していないか

- **任意のコードを走らせる道具は置かない。** 「Python を実行」を1つ
  置けば何でもできてしまい、利用者が許した範囲を越える
- 触るのは**いま開いている物**だけ。ファイルを開く道具は置いていません
  — 何を開くかは人が aiseed office の側で決めます
- 保存は人が頼んだときだけ(`save`)。勝手に上書きしません
"""

from __future__ import annotations

import os

# **mcp は 2.0 で置き場と名前が変わりました。** `FastMCP` は
# `mcp.server.mcpserver.MCPServer` になっています。道具の付け方
# (`@…tool()`)も走らせ方(`.run()`)も同じなので、両方から探します。
# 見つからないときは、*入っていないのか古い/新しいのか*を分けて言います
try:
    from mcp.server.mcpserver import MCPServer as _Server      # mcp 2.x
except ModuleNotFoundError:
    try:
        from mcp.server.fastmcp import FastMCP as _Server      # mcp 1.x
    except ModuleNotFoundError as e:  # pragma: no cover - 入れていない人向け
        if e.name == "mcp":
            raise SystemExit(
                "MCP の口には mcp が要ります: pip install \"officework[mcp]\""
            ) from e
        raise SystemExit(
            "入っている mcp が合いません。1.x か 2.x を入れてください: "
            "pip install -U \"officework[mcp]\""
        ) from e

from . import calc as xw

mcp = _Server("officework")


def _book():
    """いま aiseed office に出ているブック。**動いていなければそう言う**"""
    try:
        return xw.Book.attach()
    except Exception as e:
        raise RuntimeError(
            f"aiseed office に繋がりません({e})。aiseed office でブックを開いてから使ってください"
        ) from e


def _sheet(name: str | None):
    wb = _book()
    return wb.sheets[name] if name else wb.sheets.active


@mcp.tool()
def book_info() -> dict:
    """The state of the workbook that is open now (name, path, list of sheets,
    selected range).

    **Call this first.** Do not write without knowing which sheet holds what.
    """
    wb = _book()
    return {
        "name": wb.name,
        "path": wb.fullname,
        "sheets": wb.sheet_names,
        "active": _sheet(None).name,
        "selection": wb.selection.address,
    }


@mcp.tool()
def used_range(sheet: str | None = None) -> str:
    """そのシートで**使われている範囲**の番地(例 `A1:F42`)。空なら `A1`"""
    return _sheet(sheet).used_range.address


@mcp.tool()
def read_range(a1: str, sheet: str | None = None) -> list:
    """範囲の値を読む(2次元の並びで返す)。

    `a1` は `A1` でも `A1:C9` でもよい。**大きすぎる範囲は避ける** —
    まず `used_range` で広さを見てから。
    """
    v = _sheet(sheet)[a1].value
    return v if isinstance(v, list) else [[v]]


@mcp.tool()
def read_formulas(a1: str, sheet: str | None = None) -> list:
    """範囲の**式**を読む(値ではなく `=SUM(...)` の方)。空欄は空の字"""
    v = _sheet(sheet)[a1].formula
    return v if isinstance(v, list) else [[v]]


@mcp.tool()
def write_range(a1: str, values: list, sheet: str | None = None) -> str:
    """範囲に値を書く。`values` は2次元の並び(1行でも `[[...]]`)。

    **`=` で始まる字は式として入る。** 消したいセルには空の字を置く。
    書いた跡は calc の Ctrl+Z で戻せる。
    """
    if values and not isinstance(values[0], list):
        values = [values]
    _sheet(sheet)[a1].value = values
    return f"{a1} に {len(values)} 行を書きました"


@mcp.tool()
def set_format(
    a1: str,
    sheet: str | None = None,
    bold: bool | None = None,
    italic: bool | None = None,
    number_format: str | None = None,
    fill: str | None = None,
) -> str:
    """範囲に書式を掛ける。指定した物だけが変わる。

    - `number_format`: `#,##0` `¥#,##0` `0.00%` `yyyy/m/d` など
    - `fill`: `FFF2CC` のような RRGGBB。空の字で塗りを消す
    """
    r = _sheet(sheet)[a1]
    repaired = []
    if bold is not None:
        r.font.bold = bold
        repaired.append("太字")
    if italic is not None:
        r.font.italic = italic
        repaired.append("斜体")
    if number_format is not None:
        r.number_format = number_format
        repaired.append("表示形式")
    if fill is not None:
        r.color = fill or None
        repaired.append("塗り")
    if not repaired:
        return "何も指定されていません(bold / number_format などを渡してください)"
    return f"{a1} の {'・'.join(repaired)} を直しました"


@mcp.tool()
def autofit(a1: str | None = None, sheet: str | None = None) -> str:
    """列の幅を中身に合わせる。

    `a1` を省くと**そのシート全体**。範囲で絞るなら `A1:C9` のように
    セルまで書く(`A:C` のような列だけの指定は受けない)。
    """
    sh = _sheet(sheet)
    if a1:
        sh[a1].autofit()
        return f"{a1} の幅を合わせました"
    sh.autofit()
    return f"{sh.name} 全体の幅を合わせました"


@mcp.tool()
def save(path: str | None = None) -> str:
    """ブックを保存する。`path` を渡すとその名前で書き出す。

    **人が保存を頼んだときだけ呼ぶ。** 勝手に上書きしない。
    """
    wb = _book()
    wb.save(path) if path else wb.save()
    return f"保存しました: {path or wb.fullname or wb.name}"


# ---- 文書の道具(C-2。2026-08-21)-------------------------------------------
#
# ここまでは表だけでした。文章の受け口(text / set_text / fields / fill_one /
# to_pdf)は既にあるので、同じ作法で包みます。
#
# **道具の名前は doc_ で始めます。** 表の道具と並ぶので、AI が「いま表の
# 話か文書の話か」を取り違えないようにするためです。
#
# **任意のコードを走らせる道具は置きません**(上の決めと同じ)。


def _doc_call(cmd: str, target: str | None = None, **kw):
    """文書の受け口へ1つ送る。**繋がらない・相手が表なら、そう言う**

    `宛先` は「どのタブに送るか」で、`kw` の `path` とは別です
    (`to_pdf` の `path` は*書き出し先*なので、混ぜると壊れます)。
    """
    from . import OfficeworkError, app_name, call

    if target:
        kw["path"] = os.path.abspath(target)
    try:
        return call(app_name("writer"), cmd, **kw)
    except OfficeworkError as e:
        said = str(e)
        if "知らない動詞" in said:
            raise RuntimeError(
                "いま前に出ているのは表です。文書のタブを前に出すか、"
                "path で文書のファイルを指してください"
            ) from e
        raise RuntimeError(
            f"aiseed-office に繋がりません({said})。aiseed office を起動してから使ってください"
        ) from e


@mcp.tool()
def doc_info(path: str | None = None) -> dict:
    """The state of the **document** that is open now (path, whether it has
    unsaved changes, and which one of the open documents is in front).

    **Call this before touching a document.** If the spreadsheet is the one in
    front, you find that out here.
    """
    r = _doc_call("status", path)
    return {
        "path": r.get("path", ""),
        "dirty": r.get("dirty", False),
        "documents": r.get("docs", 1),
        "at": r.get("doc_at", 0),
        "status": r.get("status", ""),
    }


@mcp.tool()
def doc_text(path: str | None = None) -> str:
    """文書の**本文**を読む(いま見ている1枚ぶん)。

    `path` を渡すと、そのファイルを開いているタブから読みます。
    """
    return _doc_call("text", path).get("text", "")


@mcp.tool()
def doc_set_text(text: str, path: str | None = None) -> str:
    """文書の本文を**丸ごと入れ替える**。

    **消える物があります。** 入れ替えるのは本文で、書式やヘッダーは
    テンプレートの側に残ります。書き直す前に `doc_text` で今の中身を
    読んでください。書いた跡は aiseed office の Ctrl+Z で戻せます。
    """
    _doc_call("set_text", path, text=text)
    return f"本文を入れ替えました({len(text)} 字)"


@mcp.tool()
def doc_fields(path: str | None = None) -> list:
    """文書に埋め込んだ**記入欄**の名前を並べる(Word の入力コントロール)。

    本文に書いた `{{名前}}` は別の仕組みです — そちらは
    `doc_merge_fields` で見てください。
    """
    return _doc_call("fields", path).get("fields", [])


@mcp.tool()
def doc_merge_fields(path: str | None = None) -> list:
    """本文の**差し込みの穴**(`{{名前}}`)の名前を並べる。

    まだ埋まっていない穴だけが出ます。埋めるのは `doc_fill` です。

    表の中で行を増やす穴は、**列ごとではなく群の名前**で出ます
    (`明細.品名` ではなく `明細`)。群は行の並びを渡す仕掛けなので、
    いまの `doc_fill`(1つの名前に1つの字)では埋められません。
    """
    return _doc_call("merge_fields", path).get("merge_fields", [])


@mcp.tool()
def doc_fill(values: dict, path: str | None = None) -> str:
    """**差し込みの穴**(`{{名前}}`)に値を入れる。`values` は
    `{"穴の名前": "入れる字"}`。

    その名前の穴が無ければ入れません。**入らなかった名前と、まだ空いて
    いる穴をここで返します** — 黙って落としません。名前は
    `doc_merge_fields` で先に確かめられます。

    表の中で行を増やす群(明細など)はここでは埋められません。
    行の並びを渡す形が要るので、その道具はまだありません。

    名前の付いた記入欄(`doc_fields` で出る物)も、同じ辞書で埋められます。
    名前が穴でなく記入欄なら、記入欄に入れます。
    """
    if not values:
        return "入れる値がありません"
    # **先に穴の名前を見る。** `fill_one` の返す `unknown` は
    # *渡さなかった残りの穴*で、渡した名前が入ったかどうかではありません
    known = set(_doc_call("merge_fields", path).get("merge_fields", []))
    unknown = [str(n) for n in values if str(n) not in known]
    # 穴に無い名前は、記入欄(w:sdt)の名前かもしれない
    form_fields = set(_doc_call("fields", path).get("fields", [])) if unknown else set()
    field_names = [n for n in unknown if n in form_fields]
    unknown = [n for n in unknown if n not in form_fields]
    n_put = 0
    for field, answer in values.items():
        if str(field) in unknown:
            continue
        if str(field) in field_names:
            _doc_call("fill_field", path, name=str(field), value=str(answer))
        else:
            _doc_call("fill_one", path, name=str(field), value=str(answer))
        n_put += 1
    left = _doc_call("merge_fields", path).get("merge_fields", [])
    message = f"{n_put} 件を入れました"
    if field_names:
        message += f"(記入欄: {'・'.join(field_names)})"
    if unknown:
        message += f"。その名前の穴はありません: {'・'.join(unknown)}"
    if left:
        message += f"。まだ空いている穴: {'・'.join(left)}"
    return message


# ── 大きな表は polars の物として(2026-09-04)。セルで読ませず、名前の表を
# 型と先頭と SQL で触る。実体は calc の ops(pivot::table) ──


@mcp.tool()
def table_schema(table: str) -> dict:
    """名前の表(テーブル)の**列の名前と型**(number / text)と行の数。大きな表はまずこれ。

    表の名前は `book_info` か各シートの表の一覧で分かります。
    """
    from . import app_name, call

    r = call(app_name("calc"), "table_schema", table=table)
    return {"rows": r.get("rows", 0), "cols": r.get("cols", [])}


@mcp.tool()
def table_head(table: str, n: int = 5) -> list:
    """名前の表の**先頭 n 行**(見出しつき)。様子を見る用で、`n` は 50 まで。"""
    from . import app_name, call

    return call(app_name("calc"), "table_head", table=table, n=n).get("values", [])


@mcp.tool()
def table_query(table: str, sql: str, limit: int = 200) -> dict:
    """名前の表を **SQL** で絞る・集計する。`FROM` には表の名前を書きます。

        SELECT 品名, SUM(金額) AS 計 FROM 売上 GROUP BY 品名 ORDER BY 計 DESC

    返りは `values`(見出しつきの小さな表。`limit` 行まで)と `total`
    (絞った後の全行数)。数万行の表でも、返るのは答えの分だけです。
    """
    from . import app_name, call

    r = call(app_name("calc"), "table_query", table=table, sql=sql, limit=limit)
    return {"total": r.get("total", 0), "values": r.get("values", [])}


# ── ブロックの語彙(2026-09-04。docs/design/agent.ja.adoc「writer にも同じパネル」)──
# 本文の丸ごと(doc_text / doc_set_text)ではなく、ブロック(段落・見出し・表)の
# 番号で AsciiDoc の字を読み書きします。長い文書でも触る所だけ読めば済みます。
# エージェントのパネルと Python(officework.doc)も同じ名前です。


@mcp.tool()
def doc_outline(path: str | None = None) -> dict:
    """文書の**地図**: 題と見出しの一覧(ブロックの番号つき)と、ブロックの数。

    長い文書はまずこれを呼び、触る所の番号を知ってから `doc_read_blocks` で
    読みます。番号は 0 から。
    """
    r = _doc_call("outline", path)
    return {"count": r.get("count", 0), "outline": r.get("outline", [])}


@mcp.tool()
def doc_read_blocks(start: int, end: int | None = None, path: str | None = None) -> list:
    """ブロック `start`〜`end`(両端を含む。`end` を省けば1つ)を **AsciiDoc の字**で読む。

    返りは `[{"index": 番号, "stamp": 照合の字, "adoc": 字}, …]`。`stamp` は
    書き替えの時に添えると、読んだ後に文書が変わっていたら断ってもらえます。
    一度に読むのは 30 個までにして、必要な所だけ読んでください。
    """
    kw = {"from": start}
    if end is not None:
        kw["to"] = end
    return _doc_call("read_blocks", path, **kw).get("blocks", [])


@mcp.tool()
def doc_replace_blocks(
    start: int, end: int, adoc: str, stamps: list | None = None, path: str | None = None
) -> str:
    """ブロック `start`〜`end`(両端を含む)を AsciiDoc の断片 `adoc` で**書き替える**。

    断片は何ブロックでもよい(空行で区切る)。`stamps` に読んだ時の照合の字を
    並べると、その間に文書が変わっていたら断ります。書いた跡は aiseed office の
    Ctrl+Z で戻せます。頭の属性(`:名前: 値`)は断片に書けません。
    """
    kw = {"from": start, "to": end, "adoc": adoc}
    if stamps:
        kw["stamps"] = ",".join(stamps)
    r = _doc_call("replace_blocks", path, **kw)
    return f"{r.get('replaced', 0)} ブロックを入れました"


@mcp.tool()
def doc_insert_blocks(at: int, adoc: str, path: str | None = None) -> str:
    """ブロック `at` の**前に**断片 `adoc` を差し込む。`at` がブロックの数と同じなら末尾に足す。"""
    r = _doc_call("insert_blocks", path, at=at, adoc=adoc)
    return f"{r.get('inserted', 0)} ブロックを差し込みました"


@mcp.tool()
def doc_delete_blocks(start: int, end: int | None = None, stamps: list | None = None, path: str | None = None) -> str:
    """ブロック `start`〜`end`(両端を含む)を**消す**。`stamps` は `doc_replace_blocks` と同じ。"""
    kw = {"from": start, "to": start if end is None else end}
    if stamps:
        kw["stamps"] = ",".join(stamps)
    r = _doc_call("delete_blocks", path, **kw)
    return f"{r.get('deleted', 0)} ブロックを消しました"


@mcp.tool()
def doc_find(text: str, path: str | None = None) -> list:
    """字 `text` を含むブロックを探す。返りは `[{"index": 番号, "around": 前後の字}, …]`。"""
    return _doc_call("find", path, text=text).get("hits", [])


@mcp.tool()
def doc_fill_fields(values: dict, path: str | None = None) -> dict:
    """名前の付いた**記入欄**(Word の入力コントロール)にまとめて入れる。
    `values` は `{"欄の名前": "入れる字"}`。無い名前は `missing` に返る。
    本文の `{{名前}}` の穴は `doc_fill` の方です。
    """
    rows = [[str(k), str(v)] for k, v in values.items()]
    r = _doc_call("fill_fields", path, values=rows)
    return {"filled": r.get("filled", 0), "missing": r.get("missing", [])}


@mcp.tool()
def doc_to_pdf(path: str) -> str:
    """いま前に出ている文書を PDF で書き出す。`path` は**書き出し先**。

    **宛先の指定ではありません** — 書き出すのは前に出ているタブです
    (`save` と同じ作法)。
    """
    _doc_call("to_pdf", None, path=os.path.abspath(path))
    return f"PDF を書きました: {os.path.abspath(path)}"


def main() -> None:
    """`officework-mcp` の入口(標準入出力で MCP を話す)。

    引数はありません。前は `--panel`(エージェントのパネルから起こされた印)で
    run_macro を足していましたが、パネルは MCP を渡さない形になりました
    (2026-09-08。Claude Code 自身の道具で文書のファイルを直し、表は Python で
    つなぐ)。任意のコードを走らせる道具は外の AI に置きません。
    """
    import sys

    args = sys.argv[1:]
    if args:
        print("officework-mcp: 知らない引数: " + " ".join(args), file=sys.stderr)
        sys.exit(2)
    mcp.run()



if __name__ == "__main__":
    main()
