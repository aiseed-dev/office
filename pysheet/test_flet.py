# officework.flet (the Sheet and Doc controls) and the DataFrame <-> Arrow IPC
# conversion they use. The window side is not needed: the calls to it are
# replaced by a fake that answers as the window does.
#
#   cd /tmp && python -P pysheet/test_flet.py      (-P: use the installed officework)
#
# Skipped (exit 0, says so) when flet is not installed.
import asyncio
import os
import sys

from officework import _sheet
from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


# ── the IPC bytes of a table, with no Flet at all ─────────────────────────
b = office_sheet.Book()
ws = b[0]
for r, (name, qty, price) in enumerate([("甲", 1, 1.5), ("乙", 2, 2.5), ("丙", 3, 3.5)], start=2):
    ws[f"A{r}"] = name
    ws[f"B{r}"] = qty
    ws[f"C{r}"] = price
ws["A1"], ws["B1"], ws["C1"] = "品名", "数量", "単価"
frame = ws.read_df(header=True)
data = _sheet.frame_to_ipc(frame)
check(isinstance(data, bytes) and len(data) > 0, "frame_to_ipc gives no bytes")
back = _sheet.frame_from_ipc(data)
check(back.shape == (3, 3), f"shape after IPC: {back.shape}")
check(back.columns == ["品名", "数量", "単価"], f"columns after IPC: {back.columns}")
b2 = office_sheet.Book()
rows_cols = b2[0].write_df(back, "B2")
check(rows_cols == (4, 3), f"written after IPC: {rows_cols}")
check(b2[0]["B2"].value == "品名" and b2[0]["C5"].value == 3 and b2[0]["D4"].value == 2.5, "cells after IPC")
try:
    _sheet.frame_from_ipc(b"not an arrow stream")
except ValueError:
    pass
else:
    check(False, "bytes that are not IPC were accepted")
try:
    _sheet.frame_to_ipc(42)
except TypeError:
    pass
else:
    check(False, "an object without __arrow_c_stream__ was accepted")

try:
    import flet  # noqa: F401
except ImportError:
    print("flet is not installed: the control checks are skipped")
    print("OK")
    sys.exit(0)

# The controls of the aiseed office window; `Doc` and `Sheet` of officework.flet hold them
from officework.flet import _EmbeddedDoc as Doc, _EmbeddedSheet as Sheet, _grid  # noqa: E402

# ── the controls' declarations ────────────────────────────────────────────
s = Sheet(src="orders.xlsx", sheet="受注", watch="A2:F500", expand=True)
d = Doc(src="memo.adoc")
check(Sheet.__name__ == "_EmbeddedSheet" and Doc.__name__ == "_EmbeddedDoc", "names")
check(s.show_headers and s.show_grid and not s.read_only and s.zoom == 1.0, "Sheet defaults")
check(d.pages and not d.read_only, "Doc defaults")
check(s.history is True and d.history is True, "history is kept by default")
check(Doc(history=False).history is False and Sheet(history=False).history is False, "history can be turned off")
check(d.on_warning is None and callable(Doc.get_warnings), "Doc has on_warning and get_warnings")
check(s.on_warning is None and not hasattr(Sheet, "get_warnings"), "Sheet has on_warning and no get_warnings")
s.before_update()
d.before_update()
check(os.path.isabs(s.src) and s.src.endswith("orders.xlsx"), f"src is not absolute: {s.src}")
check(os.path.isabs(d.src), f"Doc src is not absolute: {d.src}")
check(Sheet().src is None, "no src stays None")
check(_grid(3) == [[3]] and _grid([1, 2]) == [[1, 2]] and _grid([[1], [2]]) == [[1], [2]], "set values shape")
check(_grid([["=A1+1", None, True, "x"]]) == [["=A1+1", None, True, "x"]], "set values kinds")
check(_grid([[os.sep]])[0][0] == os.sep, "str stays")

# ── write_df / read_df against a fake window ──────────────────────────────
class FakeChannel:
    """The Python end of the data channel; `sent` is what the window would get"""

    def __init__(self):
        self.handler = None
        self.sent = []

    def on_bytes(self, h):
        self.handler = h

    def send(self, payload):
        self.sent.append(payload)


async def main():
    sh = Sheet()
    ch = FakeChannel()
    # the window's side of a sheet: a book that write_df fills and read_df reads
    window = office_sheet.Book()
    calls = []

    async def invoke(name, args=None, timeout=None):
        calls.append((name, args))
        if name == "write_df":
            payload = ch.sent.pop(0)
            check(len(payload) == args["size"], "write_df: size does not match the bytes sent first")
            r, c = window[0].write_df(_sheet.frame_from_ipc(payload), args["at"], args["header"])
            return {"rows": r, "cols": c}
        if name == "read_df":
            out = _sheet.frame_to_ipc(window[0].read_df(args["range"], args["header"]))
            ch.handler(out)  # the bytes come before the answer
            return {"size": len(out)}
        raise AssertionError(name)

    sh._invoke_method = invoke

    # called before the window opened the channel: waits for it
    async def late_open():
        await asyncio.sleep(0.05)
        class E:
            channel_name = "arrow"
            channel_id = 7
        sh.get_data_channel = lambda i: ch
        sh._on_channel(E())

    asyncio.ensure_future(late_open())
    import polars as pl
    df = pl.DataFrame({"品名": ["甲", "乙", "丙"], "数量": [1, 2, 3], "単価": [1.5, 2.5, 3.5]})
    got = await sh.write_df(df, "A1")
    check(got == (4, 3), f"write_df returned {got}")
    check(window[0]["A3"].value == "乙" and window[0]["C4"].value == 3.5, "cells written")
    back = await sh.read_df("A1:C4")
    check(back.equals(df), f"read_df differs: {back}")
    check(await sh.read_df() is not None, "read_df of the used range")
    check([c[0] for c in calls] == ["write_df", "read_df", "read_df"], f"calls: {calls}")
    check(calls[0][1] == {"at": "A1", "header": True, "size": calls[0][1]["size"]}, f"write_df args: {calls[0]}")
    check(calls[1][1] == {"range": "A1:C4", "header": True}, f"read_df args: {calls[1]}")

    # a read_df whose bytes did not arrive is an error, not a wrong table
    async def silent(name, args=None, timeout=None):
        return {"size": 10}

    sh._invoke_method = silent
    try:
        await sh.read_df("A1")
    except RuntimeError:
        pass
    else:
        check(False, "read_df accepted an answer without the bytes")

    # set / get / save pass the arguments through
    seen = []

    async def spy(name, args=None, timeout=None):
        seen.append((name, args))
        return 1

    sh._invoke_method = spy
    await sh.set("B2", [[1, "=A1"]])
    await sh.get("B2:C2")
    await sh.save("out.xlsx")
    await sh.save()
    check(seen[0] == ("set", {"range": "B2", "values": [[1, "=A1"]]}), f"set: {seen[0]}")
    check(seen[1] == ("get", {"range": "B2:C2"}), f"get: {seen[1]}")
    check(os.path.isabs(seen[2][1]["path"]) and seen[3][1]["path"] is None, f"save: {seen[2:]}")

    doc = Doc()
    doc._invoke_method = spy
    await doc.set_adoc("= T\n")
    await doc.get_adoc()
    check(seen[4] == ("set_adoc", {"text": "= T\n"}) and seen[5] == ("get_adoc", {}), f"doc calls: {seen[4:]}")
    # get_warnings and save pass through; on_warning is sent by the window after a save, not by these calls
    await doc.get_warnings()
    await doc.save("out.txt")
    check(seen[6] == ("get_warnings", {}), f"get_warnings: {seen[6]}")
    check(seen[7][0] == "save" and os.path.isabs(seen[7][1]["path"]), f"doc save: {seen[7]}")


    # numpy: write_array turns the buffer into rows for `set`; read_array turns `get` back
    sh2 = Sheet()
    seen2 = []

    async def spy2(name, args=None, timeout=None):
        seen2.append((name, args))
        if name == "get":
            return [[1, 2], [3, 4]] if args["range"] == "A1:B2" else [[1.5, True], [None, "x"]]
        return 1

    sh2._invoke_method = spy2
    check(await sh2.write_array([[1, 2], [3, 4]], "B2") == (2, 2), "write_array of a list of lists")
    check(seen2[0] == ("set", {"range": "B2", "values": [[1, 2], [3, 4]]}), f"write_array: {seen2[0]}")
    import array
    check(await sh2.write_array(array.array("d", [1.5, 2.5, 3.5]), "D1") == (3, 1), "a one-dimensional buffer is a column")
    check(seen2[1][1]["values"] == [[1.5], [2.5], [3.5]], f"column: {seen2[1]}")
    try:
        import numpy as np
    except ImportError:
        np = None
        print("NOTE: numpy is not installed: write_array/read_array are checked without it", file=sys.stderr)
    if np is not None:
        a = np.arange(6, dtype="int64").reshape(2, 3)
        check(await sh2.write_array(a, "A1") == (2, 3) and seen2[-1][1]["values"] == [[0, 1, 2], [3, 4, 5]], "write_array of an int64 matrix")
        check(await sh2.write_array(np.array([True, False]), "A1") == (2, 1) and seen2[-1][1]["values"] == [[True], [False]], "bool column")
        check(await sh2.write_array(np.array(["a", "b"], dtype=object), "A1") == (2, 1) and seen2[-1][1]["values"] == [["a"], ["b"]], "text column")
        got = await sh2.read_array("A1:B2")
        check(got.dtype == np.int64 and got.tolist() == [[1, 2], [3, 4]], f"read_array int64: {got!r}")
        got = await sh2.read_array("A9:B10")
        check(got.dtype == object and got.tolist() == [[1.5, True], [None, "x"]], f"read_array mixed: {got!r}")
    else:
        check(await sh2.read_array("A1:B2") == [[1, 2], [3, 4]], "read_array without numpy is the rows")

    # the block API of the document: the answers are the writer's, parsed
    import json as _json
    doc2 = Doc()
    lines = []
    at_cursor = 1

    async def window_rpc(name, args=None, timeout=None):
        check(name == "rpc", f"the block API goes through one method, not {name}")
        req = _json.loads(args["line"])
        lines.append(req)
        answers = {
            "status": {"ok": True, "blocks": 3},
            "outline": {"ok": True, "outline": [{"index": 0, "level": 0, "text": "題"}, {"index": 2, "level": 1, "text": "見出し"}]},
            "read_blocks": {"ok": True, "blocks": [{"index": 1, "stamp": "ab12cd34", "adoc": "本文\n"}]},
            "find": {"ok": True, "hits": [{"index": 1, "around": "…本文…"}]},
            "replace_blocks": {"ok": True, "replaced": 2},
            "insert_blocks": {"ok": True, "inserted": 1},
            "delete_blocks": {"ok": True, "deleted": 1},
            "fields": {"ok": True, "values": [{"name": "氏名", "value": "山田"}]},
            "cursor_block": {"ok": True, "block": at_cursor},
        }
        if req["cmd"] == "fill_fields":
            return _json.dumps({"ok": True, "filled": 1 if req["values"][0][0] == "氏名" else 0})
        return _json.dumps(answers[req["cmd"]], ensure_ascii=False)

    doc2._invoke_method = window_rpc
    check(await doc2.block_count() == 3, "block_count")
    check(await doc2.outline() == [(0, 0, "題"), (2, 1, "見出し")], "outline")
    check(await doc2.blocks(1) == [(1, "ab12cd34", "本文\n")], "blocks")
    check(lines[-1] == {"cmd": "read_blocks", "from": 1, "to": 1}, f"blocks line: {lines[-1]}")
    check(await doc2.find_blocks("本文") == [(1, "…本文…")], "find_blocks")
    check(await doc2.replace_blocks(1, 1, "新\n", stamps=["ab12cd34"]) == 2, "replace_blocks")
    check(lines[-1] == {"cmd": "replace_blocks", "from": 1, "to": 1, "adoc": "新\n", "stamps": "ab12cd34"}, f"replace line: {lines[-1]}")
    check(await doc2.insert_blocks(3, "終\n") == 1 and lines[-1] == {"cmd": "insert_blocks", "at": 3, "adoc": "終\n"}, "insert_blocks")
    check(await doc2.cursor_block() == 1, "cursor_block")
    check(await doc2.insert_at_cursor("次\n") == 1 and lines[-1] == {"cmd": "insert_blocks", "at": 2, "adoc": "次\n"},
          f"insert_at_cursor: {lines[-1]}")
    at_cursor = 2  # the cursor in the last of three blocks: at the end
    check(await doc2.insert_at_cursor("次\n") == 1 and lines[-1]["at"] == 3, f"insert_at_cursor, last: {lines[-1]}")
    check(await doc2.delete_blocks(2) == 1 and lines[-1] == {"cmd": "delete_blocks", "from": 2, "to": 2}, "delete_blocks")
    check(await doc2.fields() == [("氏名", "山田")], "fields")
    check(await doc2.fill("氏名", "田中") == 1, "fill")
    try:
        await doc2.fill("無い", "x")
    except KeyError:
        pass
    else:
        check(False, "fill of a name no field has did not stop with KeyError")

    # an error the window answers is raised, not returned
    async def failing(name, args=None, timeout=None):
        return _json.dumps({"err": "to=9 は範囲の外です"})

    doc2._invoke_method = failing
    try:
        await doc2.delete_blocks(9)
    except RuntimeError as e:
        check("範囲の外" in str(e), f"the window's reason: {e}")
    else:
        check(False, "an error answer was returned")


asyncio.run(main())
print("OK")
