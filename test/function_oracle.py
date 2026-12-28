#!/usr/bin/env python3
"""関数の答えの表を作る。

function_cases.tsv の式を openpyxl で xlsx に並べ、LibreOffice を画面なしで
動かして計算させ、答えを function_answers.tsv に書く。

答えの正は「本家が実際に計算した値」で、人も AI もここに手を入れない。
いまの本家は LibreOffice。M365 が使えるようになったら、同じ xlsx を
Excel で開いて保存し、--kotae にそのファイルを渡せば Excel の答えに
差し替わる(道具は同じ、正だけ替える)。

使い方:
    python3 test/function_oracle.py            # 生成 → 計算 → function_answers.tsv
    python3 test/function_oracle.py --kotae 計算済み.xlsx   # 答えだけ吸い直す
    python3 test/function_oracle.py --excel    # Mac の Excel に式を打たせて計算(2026-09-08)
    python3 test/function_oracle.py --winvm    # Linux: Windows 11 の仮想マシンの Excel の答えで、追加の部分を置き替える
    python3 test/function_oracle.py --add      # 表に無い式だけ LibreOffice で計算して書き足す(既存の行は触らない)

--excel は、Excel を AppleScript で操り、**式を Excel 自身に打たせて**から
保存し、その xlsx から答えを吸います。openpyxl が書いた xlsx を Excel に
開かせる道は取りません — 2010 年以降の関数は XML の中で `_xlfn.` を頭に
付ける決まりがあり、付けずに書いた式が混ざると Excel は「壊れたファイル」と
見て、警告を止めた状態では開かないからです(2026-09-08 に実際に踏んだ)。
Excel が打った式は Excel 自身が正しい形で書くので、この問題が起きません。
"""

import datetime
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
CASES = HERE / "function_cases.tsv"
ANSWERS = HERE / "function_answers.tsv"


def load_cases():
    out = []
    for line in CASES.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        name, formula = line.split("\t", 1)
        out.append((name.strip(), formula.strip()))
    return out


def build_xlsx_plain(cases, path):
    """The same table as `build_xlsx`, written with the standard library only (no openpyxl)."""
    import zipfile
    from xml.sax.saxutils import escape

    def istr(ref, text):
        return f'<c r="{ref}" t="inlineStr"><is><t xml:space="preserve">{escape(text)}</t></is></c>'

    rows = []
    for i, (name, formula) in enumerate(cases, start=1):
        rows.append(
            f'<row r="{i}">{istr(f"A{i}", name)}{istr(f"B{i}", formula)}'
            f'<c r="C{i}"><f>{escape(formula[1:] if formula.startswith("=") else formula)}</f></c></row>'
        )
    sheet = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>'
        + "".join(rows)
        + "</sheetData></worksheet>"
    )
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(
            "[Content_Types].xml",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
            '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
            "</Types>",
        )
        z.writestr(
            "_rels/.rels",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/workbook.xml",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            '<sheets><sheet name="kotae" sheetId="1" r:id="rId1"/></sheets></workbook>',
        )
        z.writestr(
            "xl/_rels/workbook.xml.rels",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
            "</Relationships>",
        )
        z.writestr("xl/worksheets/sheet1.xml", sheet)


def suck_plain(path, cases):
    """Read column C of the first sheet with the standard library (no openpyxl)."""
    import re
    import zipfile
    import xml.etree.ElementTree as ET

    ns = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
    with zipfile.ZipFile(path) as z:
        shared = []
        if "xl/sharedStrings.xml" in z.namelist():
            for si in ET.fromstring(z.read("xl/sharedStrings.xml")).findall("m:si", ns):
                shared.append("".join(x.text or "" for x in si.iter("{%s}t" % ns["m"])))
        first = sorted(n for n in z.namelist() if re.fullmatch(r"xl/worksheets/sheet\d+\.xml", n))[0]
        root = ET.fromstring(z.read(first))
    vals = {}
    for c in root.iter("{%s}c" % ns["m"]):
        ref = c.get("r")
        if not ref.startswith("C"):
            continue
        v = c.find("m:v", ns)
        typ = c.get("t", "n")
        if typ == "inlineStr":
            txt = "".join(x.text or "" for x in c.iter("{%s}t" % ns["m"]))
        elif v is None:
            txt = ""
        elif typ == "s":
            txt = shared[int(v.text)]
        elif typ == "b":
            txt = "TRUE" if v.text == "1" else "FALSE"
        elif typ in ("str", "e"):
            txt = v.text or ""
        else:
            f = float(v.text)
            txt = str(int(f)) if f.is_integer() and "e" not in v.text.lower() and abs(f) < 1e15 else repr(f)
        vals[int(ref[1:])] = txt
    return [f"{name}\t{formula}\t{vals.get(i, '')}" for i, (name, formula) in enumerate(cases, start=1)]


try:
    import openpyxl as _openpyxl  # noqa: F401
except ModuleNotFoundError:  # this PC has no openpyxl: fall back to the standard library
    _openpyxl = None


def build_xlsx(cases, path):
    if _openpyxl is None:
        return build_xlsx_plain(cases, path)
    from openpyxl import Workbook

    wb = Workbook()
    ws = wb.active
    ws.title = "kotae"
    for i, (name, formula) in enumerate(cases, start=1):
        ws.cell(row=i, column=1, value=name)
        # 式の字そのもの(答えと並べて読むため)
        ws.cell(row=i, column=2, value="'" + formula)
        ws.cell(row=i, column=3, value=formula)
    wb.save(path)


def compute(src, outdir):
    # LibreOffice の既定は「xlsx の式を読み直しても再計算しない」。
    # 専用のプロファイルに「常に再計算」を書いてから動かす
    prof = outdir / "profile"
    (prof / "user").mkdir(parents=True, exist_ok=True)
    (prof / "user/registrymodifications.xcu").write_text(
        '<?xml version="1.0"?>\n'
        '<oor:items xmlns:oor="http://openoffice.org/2001/registry">\n'
        ' <item oor:path="/org.openoffice.Office.Calc/Formula/Load">'
        '<prop oor:name="OOXMLRecalcMode" oor:op="fuse"><value>0</value></prop></item>\n'
        ' <item oor:path="/org.openoffice.Office.Calc/Formula/Load">'
        '<prop oor:name="ODFRecalcMode" oor:op="fuse"><value>0</value></prop></item>\n'
        "</oor:items>\n",
        encoding="utf-8",
    )
    # 出力は別の入れ物に(同じ場所だと入力と同じ名前になり、変換されない)
    target = outdir / "out"
    target.mkdir(exist_ok=True)
    r = subprocess.run(
        [
            "soffice",
            f"-env:UserInstallation=file://{prof}",
            "--headless",
            "--convert-to",
            "xlsx",
            "--outdir",
            str(target),
            str(src),
        ],
        capture_output=True,
        text=True,
        timeout=300,
    )
    out = target / (Path(src).stem + ".xlsx")
    if not out.exists():
        raise SystemExit(f"LibreOffice が書き出せませんでした: {r.stderr}")
    return out


def suck(path, cases):
    if _openpyxl is None:
        return suck_plain(path, cases)
    import datetime

    from openpyxl import load_workbook

    wb = load_workbook(path, data_only=True)
    ws = wb.active
    rows = []
    for i, (name, formula) in enumerate(cases, start=1):
        v = ws.cell(row=i, column=3).value
        if v is None:
            v = ""
        elif isinstance(v, bool):
            v = "TRUE" if v else "FALSE"
        elif isinstance(v, datetime.datetime):
            # 日付の表示形式が付くと openpyxl は datetime で返す。
            # 中身は通し番号(1899-12-30 起点)なので、数に戻して書く
            delta = v - datetime.datetime(1899, 12, 30)
            v = repr(delta.days + delta.seconds / 86400)
        elif isinstance(v, datetime.time):
            # 時刻の表示形式も同じ — 日の割合に戻す
            v = repr((v.hour * 3600 + v.minute * 60 + v.second) / 86400)
        elif isinstance(v, float):
            v = repr(v)
        rows.append(f"{name}\t{formula}\t{v}")
    return rows


def excel_rows(cases, outdir):
    """Mac の Excel に式を打たせて計算させ、答えの行(name, 式, 答え)を返す。

    * 器のブック(名前と式の字だけ。式は入れない)を openpyxl で作り、
      **Finder 経由(`open -a`)で Excel に開かせます**。AppleScript の
      `open workbook` と `make new workbook` は、Excel が起動直後で窓を
      持たないときに -50 を返しました(2026-09-08 に実際に踏んだ)
    * 開くのは非同期なので、`workbooks` に名前が出るまで待ちます
    * 式は `set formula of range` で Excel 自身に打たせます。式の文字列の
      `"` は AppleScript の文字列の中では `\\"` にします
    * **答えは保存せずに、セルの値を AppleScript で読みます。** `save workbook as`
      は「保存した」と言いながらファイルを書かないことがありました
      (2026-09-08 に2回)。値は種類ごとに字にします — 論理値は TRUE / FALSE、
      日付は 1899-12-30 起点の通し番号、数は AppleScript の字(15 桁)
    """
    from openpyxl import Workbook

    src = outdir / "kansu_utsuwa.xlsx"
    wb = Workbook()
    ws = wb.active
    ws.title = "kotae"
    for i, (name, formula) in enumerate(cases, start=1):
        ws.cell(row=i, column=1, value=name)
        ws.cell(row=i, column=2, value="'" + formula)
    wb.save(src)

    def esc(t):
        return t.replace("\\", "\\\\").replace('"', '\\"')

    lines = [f'set formula of range "C{i}" of ws to "{esc(f)}"' for i, (_, f) in enumerate(cases, start=1)]
    body = "\n".join(lines)
    script = f'''with timeout of 900 seconds
tell application "Microsoft Excel"
    set display alerts to false
    set wb to missing value
    repeat 120 times
        try
            if (name of every workbook) contains "{src.name}" then set wb to workbook "{src.name}"
        end try
        if wb is not missing value then exit repeat
        delay 1
    end repeat
    if wb is missing value then error "Excel が {src.name} を開きませんでした"
    set ws to active sheet
    {body}
    calculate
    -- 財務の関数の答えは通貨の書式が付き、AppleScript が通貨(小数 4 桁)に
    -- 丸めて渡してくる。書式を標準に戻してから読む(2026-09-08)
    set number format of range ("C1:C" & {len(cases)}) of ws to "General"
    set epoch to current date
    set year of epoch to 1899
    set month of epoch to 12
    set day of epoch to 30
    set time of epoch to 0
    set outs to ""
    repeat with i from 1 to {len(cases)}
        set vv to value of range ("C" & i) of ws
        -- `class of vv is boolean` は Excel の辞書の語と衝突して構文エラーになる。
        -- 値そのもので判じ、日付は引き算ができるかで判じる
        if vv is true then
            set tt to "TRUE"
        else if vv is false then
            set tt to "FALSE"
        else
            try
                set tt to ((vv - epoch) / 86400) as text
            on error
                set tt to vv as text
            end try
        end if
        -- 区切りは改行でなく ASCII 31。空の答えが並ぶと改行では数が崩れる
        set outs to outs & tt & (ASCII character 31)
    end repeat
    close wb saving no
    outs
end tell
end timeout'''
    subprocess.run(["osascript", "-e", f'''tell application "Microsoft Excel"
    try
        close workbook "{src.name}" saving no
    end try
end tell'''], capture_output=True, text=True, timeout=120)
    subprocess.run(["open", "-a", "Microsoft Excel", str(src)], check=True)
    r = subprocess.run(["osascript", "-e", script], capture_output=True, text=True, timeout=1200)
    if r.returncode != 0:
        raise SystemExit(f"Excel が計算できませんでした: {r.stderr.strip()}")
    vals = r.stdout.rstrip("\n").split("\x1f")[:-1]
    if len(vals) != len(cases):
        raise SystemExit(f"答えの数が合いません: {len(vals)} / {len(cases)}")
    rows = []
    for (name, formula), v in zip(cases, vals):
        # AppleScript の数の字は "6.0" や "1.0E+3" の形。数に戻して repr に揃える。
        # 字の答え("00000111" など)は数に見えても触らない — 小数点も E も
        # 無い物は AppleScript の数ではない
        if v not in ("TRUE", "FALSE") and ("." in v or "E" in v.upper()):
            try:
                f = float(v)
                v = repr(int(f)) if f.is_integer() else repr(f)
            except ValueError:
                pass
        rows.append(f"{name}\t{formula}\t{v}")
    return rows


def lo_rows(cases):
    """Answers of LibreOffice for `cases` (rows of name, formula, answer)."""
    tmp = Path(tempfile.mkdtemp(prefix="kansu_"))
    src = tmp / "kansu_moto.xlsx"
    build_xlsx(cases, src)
    done = compute(src, tmp)
    rows = suck(done, cases)
    # 2010年以降の関数は xlsx の中では `_xlfn.` を頭に付けて書く決まり。
    # 付けずに #NAME? になった式へ機械的に付けて、もう1周だけ試す
    remaining = [
        (i, (name, formula.replace(name + "(", "_xlfn." + name + "(")))
        for i, ((name, formula), row) in enumerate(zip(cases, rows))
        if row.endswith("\t#NAME?")
    ]
    if remaining:
        src2 = tmp / "kansu_xlfn.xlsx"
        build_xlsx([c for _, c in remaining], src2)
        done2 = compute(src2, tmp)
        for (i, (name, _)), row2 in zip(remaining, suck(done2, [c for _, c in remaining])):
            v = row2.split("\t")[2]
            if v != "#NAME?":
                # 表に載せる式は元の書き方のまま(答えだけ差し替え)
                rows[i] = f"{name}\t{cases[i][1]}\t{v}"
    return rows


def known_cases():
    """(name, formula) pairs that already have a row in function_answers.tsv."""
    out = set()
    for line in ANSWERS.read_text(encoding="utf-8").splitlines():
        if line.strip() and not line.startswith("#"):
            parts = line.split("\t")
            if len(parts) >= 2:
                out.add((parts[0].strip(), parts[1].strip()))
    return out


def add_rows(cases, rows, who):
    """Append rows for cases that are not in the table yet; the old rows stay as they are."""
    with ANSWERS.open("a", encoding="utf-8") as f:
        f.write(f"# --- 追加({who}。続きの行だけ。上の行は書き換えません) ---\n")
        f.write("\n".join(rows) + "\n")


def winvm_rows(cases, timeout=900, sign_in_limit=900, date1904=False):
    """Answers of Excel in the Windows 11 VM (Linux): (rows, Excel version text).

    Excel types the formulas itself (tools/winvm/kansu_excel.ps1 sets
    Range.Formula and reads the cell values), like `--excel` does on the Mac.
    The VM handling is the one of tools/winvm_pdf.py: a VM that is off is
    started, the tool waits for somebody to sign in to Windows (it never signs
    in), and Windows is shut down afterwards. A VM that was already running is
    left running. Excel is closed the normal way; it is never killed.
    """
    import time

    sys.path.insert(0, str(HERE.parent / "tools"))
    import winvm_pdf as w

    root = w.ROOT
    started = False
    try:
        if not w.running():
            w.start_vm()
            started = True
            w.wait_for_sign_in(sign_in_limit)
        else:
            user = w.ps_ok("(Get-CimInstance Win32_ComputerSystem).UserName").strip()
            if not user:
                w.wait_for_sign_in(sign_in_limit)
        user = w.ps_ok("(Get-CimInstance Win32_ComputerSystem).UserName").strip()
        if not user:
            raise w.VmError("nobody is signed in to Windows; sign in first")
        busy = w.office_running()
        if busy:
            raise w.VmError(f"Word or Excel is already running ({busy}); close it first")
        w.ps_ok(f"New-Item -ItemType Directory -Force {root}\\in,{root}\\out | Out-Null; "
                f"Remove-Item -Force {root}\\in\\*,{root}\\out\\*,{root}\\done.txt -ErrorAction SilentlyContinue; $true")
        for name in ("kansu_excel.ps1", "close.ps1"):
            w.put_script(name)
        text = "\n".join(f"{n}\t{f}" for n, f in cases) + "\n"
        w.put(text.encode("utf-8"), f"{root}\\in\\cases.tsv")
        since = w.ps_ok("Get-Date -Format s").strip()
        task, task_close = "officework-kansu", "officework-kansu-close"
        w.register(task, "kansu_excel.ps1", f"-Root {root}" + (" -Date1904" if date1904 else ""), user)
        w.register(task_close, "close.ps1", f"-Root {root} -Since {since}", user)
        try:
            w.ps_ok(f"Start-ScheduledTask -TaskName '{task}'")
            t0 = time.time()
            done = False
            while time.time() - t0 < timeout:
                time.sleep(3)
                if w.ps_ok(f"Test-Path {root}\\done.txt").strip() == "True":
                    done = True
                    break
            if not done:
                print(f"Excel did not finish in {timeout}s; closing it", file=sys.stderr)
                w.ps_ok(f"Start-ScheduledTask -TaskName '{task_close}'; Start-Sleep 15")
            for _ in range(45):
                left = w.ps_ok("@(Get-Process EXCEL -ErrorAction SilentlyContinue | "
                               f"Where-Object {{ $_.StartTime -ge [datetime]::Parse('{since}') }} | "
                               "ForEach-Object { $_.ProcessName + ' ' + $_.Id }) -join ', '").strip()
                if not left:
                    break
                time.sleep(2)
            if left:
                raise w.VmError(f"Excel is still running in Windows ({left}); it was not killed. Close it there")
            print(w.ps_ok(f"Get-Content -Encoding UTF8 {root}\\log.txt"), end="", file=sys.stderr)
            raw = w.get(f"{root}\\out\\kansu.tsv").decode("utf-8-sig")
            version = w.get(f"{root}\\out\\version.txt").decode("utf-8-sig").strip()
        finally:
            w.ps(f"Unregister-ScheduledTask -TaskName '{task}' -Confirm:$false -ErrorAction SilentlyContinue; "
                 f"Unregister-ScheduledTask -TaskName '{task_close}' -Confirm:$false -ErrorAction SilentlyContinue")
    finally:
        if started:
            try:
                if not w.office_running():
                    w.shut_down()
            except w.VmError as e:
                print(f"winvm: {e}", file=sys.stderr)
    got = {}
    for line in raw.splitlines():
        parts = line.split("\t", 2)
        if len(parts) == 3:
            got[int(parts[0])] = (parts[1], parts[2])
    rows = []
    for i, (name, formula) in enumerate(cases):
        kind, val = got.get(i, ("empty", ""))
        if kind == "number":
            f = float(val)
            val = str(int(f)) if f.is_integer() and abs(f) < 1e15 else repr(f)
        rows.append(f"{name}\t{formula}\t{val}")
    return rows, version


def main():
    cases = load_cases()
    if len(sys.argv) > 1 and sys.argv[1] == "--add":
        # Cases that have no row yet are calculated by LibreOffice and appended.
        # The rows that are there (Excel on the Mac, 2026-09-08) are never touched.
        have = known_cases()
        new = [c for c in cases if c not in have]
        if not new:
            print("no new cases")
            return
        add_rows(new, lo_rows(new), "LibreOffice、2026-11-25。仮の答え。Excel で取り直す")
        print(f"{len(new)} rows appended (LibreOffice)")
        return
    if len(sys.argv) > 1 and sys.argv[1] == "--winvm":
        # Replace the provisional LibreOffice rows (the part after the marker line)
        # by the answers of Excel in the Windows VM. The rows above stay as they are.
        marker = "# --- 追加("
        text = ANSWERS.read_text(encoding="utf-8")
        head = text.split(marker)[0]
        have = set()
        for line in head.splitlines():
            if line.strip() and not line.startswith("#"):
                parts = line.split("\t")
                if len(parts) >= 2:
                    have.add((parts[0].strip(), parts[1].strip()))
        new = [c for c in cases if c not in have]
        rows, version = winvm_rows(new)
        ANSWERS.write_text(
            head + f"# --- 追加(Excel、Windows 11 の仮想マシン、{version}、{datetime.date.today()}。続きの行だけ) ---\n" + "\n".join(rows) + "\n",
            encoding="utf-8",
        )
        print(f"{len(rows)} rows written ({version})")
        return
    if len(sys.argv) > 1 and sys.argv[1] == "--excel":
        tmp = Path(tempfile.mkdtemp(prefix="kansu_", dir=str(Path.home() / "Documents")))
        rows = excel_rows(cases, tmp)
        ANSWERS.write_text(
            "# 関数の答えの表(機械が計算した物 — 手で直さない)。\n"
            "# 作り直し: python3 test/function_oracle.py --excel。正はいま Excel(Mac、2026-09-08)。\n"
            + "\n".join(rows) + "\n",
            encoding="utf-8",
        )
        print(f"{len(rows)} 行を Excel の答えで書きました → {ANSWERS}")
        return
    if len(sys.argv) > 2 and sys.argv[1] == "--kotae":
        done = Path(sys.argv[2])
        rows = suck(done, cases)
    else:
        rows = lo_rows(cases)
    ANSWERS.write_text(
        "# 関数の答えの表(機械が計算した物 — 手で直さない)。\n"
        "# 作り直し: python3 test/function_oracle.py。正はいま LibreOffice。\n"
        + "\n".join(rows)
        + "\n",
        encoding="utf-8",
    )
    print(f"{ANSWERS.name}: {len(rows)} 件")


if __name__ == "__main__":
    main()
