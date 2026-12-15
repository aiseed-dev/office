#!/usr/bin/env python3
"""Run every example with real openpyxl and with officework.openpyxl, then compare.

Each example (NN_name.py) is run twice in its own folder under --out
(default /mnt/hdd2/officework/openpyxl-rei): <out>/real/ and <out>/officework/.
Both outputs are opened with the real openpyxl and compared: cell values,
formulas, number formats, fonts, fills, borders, alignment, merges, widths and
heights, validations, conditional formats, tables, print settings, defined
names and charts. The officework output is also opened with officework to show
the calculated value of every formula and to write a PDF (Book.to_pdf) beside
the xlsx. Exit status is 1 when anything differs.

    .venv/bin/python examples/openpyxl/run_check.py [--out DIR] [NN ...]
"""
import argparse
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
RUNNER = (
    "import sys, runpy\n"
    "if sys.argv[1] == 'officework':\n"
    "    import officework.openpyxl as o; o.install()\n"
    "script = sys.argv[2]; sys.argv = [script, sys.argv[3]]\n"
    "runpy.run_path(script, run_name='__main__')\n"
)


def run(mode, script, folder):
    folder.mkdir(parents=True, exist_ok=True)
    r = subprocess.run([sys.executable, "-c", RUNNER, mode, str(script), str(folder)],
                       capture_output=True, text=True)
    return r.returncode == 0, (r.stderr.strip().splitlines() or [""])[-1]


def color(c):
    """Colour as a tuple; the alpha byte is ignored ('00' and 'FF' both mean opaque)."""
    if c is None:
        return None
    if c.type == "rgb":
        return ("rgb", str(c.rgb)[-6:], c.tint or 0)
    if c.type == "theme" and c.theme == 1 and not c.tint:
        return None  # the default text colour
    return (c.type, getattr(c, c.type, None), c.tint or 0)


def side(s):
    return (s.style, color(s.color)) if s is not None and s.style else None


def dump(path):
    import openpyxl
    wb = openpyxl.load_workbook(path)
    d = {}
    d["sheets"] = wb.sheetnames
    d["names"] = sorted((k, v.attr_text) for k, v in wb.defined_names.items())
    for ws in wb.worksheets:
        p = ws.title + "!"
        d[p + "sheet_names"] = sorted((k, v.attr_text) for k, v in ws.defined_names.items())
        for row in ws.iter_rows():
            for c in row:
                a = c.coordinate
                f = c.font
                if c.value is not None:
                    d[f"{p}{a} value"] = c.value
                d[f"{p}{a} fmt"] = c.number_format
                # An unset font name or size means the default (Calibri 11); not a difference.
                d[f"{p}{a} font"] = (None if f.name in (None, "Calibri") else f.name, f.sz or 11,
                                     bool(f.b), bool(f.i), f.u, color(f.color))
                d[f"{p}{a} fill"] = (c.fill.fill_type, color(c.fill.fgColor)) if c.fill.fill_type else None
                b = c.border
                d[f"{p}{a} border"] = (side(b.left), side(b.right), side(b.top), side(b.bottom))
                al = c.alignment
                d[f"{p}{a} align"] = (al.horizontal, al.vertical, bool(al.wrap_text),
                                      al.textRotation or 0, bool(al.shrink_to_fit), al.indent or 0)
        d[p + "merges"] = sorted(str(m) for m in ws.merged_cells.ranges)
        d[p + "widths"] = sorted((k, round(v.width, 1)) for k, v in ws.column_dimensions.items() if v.width)
        d[p + "heights"] = sorted((k, v.height) for k, v in ws.row_dimensions.items() if v.height)
        d[p + "validations"] = sorted(
            (v.type, v.operator, v.formula1, v.formula2, str(v.sqref), v.errorTitle, v.error,
             v.promptTitle, v.prompt, bool(v.allow_blank))
            for v in ws.data_validations.dataValidation)
        cf = []
        for rng, rules in ws.conditional_formatting._cf_rules.items():
            for r in rules:
                cf.append((str(rng.sqref), r.type, r.operator, tuple(r.formula or ()),
                           bool(r.dxf and r.dxf.fill), bool(r.dxf and r.dxf.font),
                           r.colorScale is not None))
        d[p + "condfmt"] = sorted(cf, key=repr)
        d[p + "tables"] = sorted((t.displayName, t.ref, t.tableStyleInfo.name if t.tableStyleInfo else None)
                                 for t in ws.tables.values())
        ps = ws.page_setup
        d[p + "page"] = (ps.orientation, ps.paperSize, ps.fitToWidth, ps.fitToHeight,
                         ps.scale, ws.sheet_properties.pageSetUpPr.fitToPage
                         if ws.sheet_properties.pageSetUpPr else None)
        d[p + "margins"] = tuple(round(x, 2) for x in (ws.page_margins.left, ws.page_margins.right,
                                                       ws.page_margins.top, ws.page_margins.bottom))
        d[p + "print"] = (ws.print_title_rows, ws.print_title_cols, ws.print_area,
                          ws.print_options.horizontalCentered)
        d[p + "freeze"] = ws.freeze_panes
        d[p + "header"] = (ws.oddHeader.left.text, ws.oddHeader.center.text, ws.oddHeader.right.text,
                           ws.oddFooter.left.text, ws.oddFooter.center.text, ws.oddFooter.right.text)
        d[p + "charts"] = sorted(type(ch).__name__ for ch in ws._charts)
    return d


def compare(a, b):
    out = []
    for k in sorted(set(a) | set(b), key=str):
        va, vb = a.get(k, "<none>"), b.get(k, "<none>")
        if va != vb:
            out.append(f"{k}: real={va!r} officework={vb!r}")
    return out


def calculated(path):
    from officework import sheet
    import openpyxl
    wbf = openpyxl.load_workbook(path)
    book = sheet.Book.open(str(path))
    res = []
    for ws in wbf.worksheets:
        s = book[ws.title]
        for row in ws.iter_rows():
            for c in row:
                if isinstance(c.value, str) and c.value.startswith("="):
                    res.append(f"{ws.title}!{c.coordinate} {c.value} -> {s[c.coordinate].value!r}")
    return res


def make_pdf(path):
    """Lay the officework output out as for printing and save it beside the xlsx."""
    from officework import sheet
    pdf = path.with_suffix(".pdf")
    sheet.Book.open(str(path)).to_pdf(str(pdf))
    return pdf


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="/mnt/hdd2/officework/openpyxl-rei")
    ap.add_argument("only", nargs="*", help="example number prefixes, e.g. 03 05")
    args = ap.parse_args()
    out = Path(args.out)
    bad = 0
    for script in sorted(HERE.glob("[0-9][0-9]_*.py")):
        if args.only and script.name[:2] not in args.only:
            continue
        name = script.stem
        results = {}
        for mode, folder in (("real", out / "real"), ("officework", out / "officework")):
            ok, err = run(mode, script, folder)
            results[mode] = (ok, err)
        problems = []
        for mode in ("real", "officework"):
            if not results[mode][0]:
                problems.append(f"{mode} run failed: {results[mode][1]}")
        if not problems:
            try:
                problems = compare(dump(out / "real" / f"{name}.xlsx"),
                                   dump(out / "officework" / f"{name}.xlsx"))
            except Exception as e:  # noqa: BLE001
                problems = [f"compare failed: {type(e).__name__}: {e}"]
        if problems:
            bad += 1
            print(f"{name}: {len(problems)} differences")
            for p in problems:
                print("    " + p)
        else:
            print(f"{name}: same")
        if results["officework"][0]:
            try:
                for line in calculated(out / "officework" / f"{name}.xlsx"):
                    print("    calc " + line)
            except Exception as e:  # noqa: BLE001
                print(f"    calc failed: {type(e).__name__}: {e}")
            try:
                print(f"    pdf  {make_pdf(out / 'officework' / f'{name}.xlsx').name}")
            except Exception as e:  # noqa: BLE001
                print(f"    pdf failed: {type(e).__name__}: {e}")
    print(f"{bad} example(s) differ")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
