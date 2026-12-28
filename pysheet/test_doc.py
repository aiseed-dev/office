# officework.doc(pysheet)の検査。Rust 側の tests/python_smoke.rs から呼ばれる。
# 手で回すなら:
#   cargo build -p pysheet
#   cp target/debug/lib_sheet.so pysheet/officework/_sheet.so
#   PYTHONPATH=pysheet python3 pysheet/test_doc.py
import os
import re
import sys
import tempfile
import zipfile

from officework import doc


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


HERE = os.path.dirname(os.path.abspath(__file__))

# --- An odt with tracked changes (made by LibreOffice, tools/odt_revision_samples.py) ---
ODT = os.environ.get("ODT", os.path.join(HERE, "..", "odt", "testdata", "changes-basic.odt"))


def odt_changes():
    d = doc.Doc.open(ODT)
    kinds = [(c.kind, c.author) for c in d.changes]
    check(kinds == [("deletion", "Aki Ito"), ("insertion", "Bo Kato"), ("deletion", "Bo Kato"), ("deletion", "Bo Kato")],
          f"odt の変更の一覧: {kinds}")
    check(d.changes[0].text == "quick " and d.changes[0].date is not None, f"odt の変更の中身: {d.changes[0]}")
    check(d.text.splitlines()[0] == "The brown and red fox ver the lazy dog.", f"odt の本文: {d.text!r}")
    check(d.original_text.splitlines()[0] == "The quick brown fox jumps over the lazy dog.", f"odt の元の文: {d.original_text!r}")
    with tempfile.TemporaryDirectory() as t:
        out = os.path.join(t, "out.docx")
        d.save(out)
        with zipfile.ZipFile(out) as z:
            x = z.read("word/document.xml").decode("utf-8")
        check(x.count("<w:del ") == 3 and x.count("<w:ins ") == 2, "odt の変更が docx に残らない")
        # An odt is written as an odt, with the changes (the same list when it is opened again)
        out_odt = os.path.join(t, "out.odt")
        d.save(out_odt)
        with zipfile.ZipFile(out_odt) as z:
            check(z.namelist()[0] == "mimetype" and z.read("mimetype") == b"application/vnd.oasis.opendocument.text",
                  "odt の mimetype が最初にない")
            c = z.read("content.xml").decode("utf-8")
        check(c.count("<text:changed-region") == 4, "odt の変更が odt に残らない")
        e = doc.Doc.open(out_odt)
        check([(x.kind, x.author, x.text) for x in e.changes] == [(x.kind, x.author, x.text) for x in d.changes],
              f"odt に保存した変更の一覧: {[(x.kind, x.author) for x in e.changes]}")
        check(e.text == d.text, "odt に保存した本文")
    check(d.accept_all_changes() == 4 and d.changes == [], "odt の変更をすべて承諾")
    d = doc.Doc.open(ODT)
    # 5: the deletion inside the other author's insertion comes back, and then the insertion goes
    check(d.reject_all_changes() == 5 and d.text.splitlines()[0] == "The quick brown fox jumps over the lazy dog.",
          "odt の変更をすべて拒否")


def odt_style_edit():
    # A style read from an odt can be changed; the file saved has the new definition and the
    # paragraphs on it do not repeat it (the app's set_style makes the same change)
    d = doc.Doc.open(ODT)
    st = d.styles["Text body"]
    st.font.size = 20
    st.font.bold = True
    d._d.set_style_look("Text body", color="112233", align="center", space_after=30)
    check(d._d.style_look("Text body").get("size") == 20, "odt のスタイルの大きさ")
    with tempfile.TemporaryDirectory() as t:
        out_odt = os.path.join(t, "style.odt")
        d.save(out_odt)
        with zipfile.ZipFile(out_odt) as z:
            styles = z.read("styles.xml").decode("utf-8")
            content = z.read("content.xml").decode("utf-8")
        i = styles.index('style:name="Text_20_body"')
        defn = styles[i:styles.index("</style:style>", i)]
        check('fo:font-size="20pt"' in defn and 'style:font-size-asian="20pt"' in defn, f"odt のスタイルの定義の大きさ: {defn}")
        check('fo:font-weight="bold"' in defn and 'fo:color="#112233"' in defn, f"odt のスタイルの定義の太さと色: {defn}")
        check('fo:text-align="center"' in defn and 'fo:margin-bottom="30pt"' in defn, f"odt のスタイルの定義の揃えと空き: {defn}")
        check("112233" not in content, "段落が値を繰り返している")
        e = doc.Doc.open(out_odt)
        check(e._d.style_look("Text body").get("size") == 20, "odt のスタイルが往復しない")
    # (A style of a docx stays closed)
    if os.path.exists(os.path.join(HERE, "..", "sample", "報告書.docx")):
        w = doc.Doc.open(os.path.join(HERE, "..", "sample", "報告書.docx"))
        name = next(n for _, n, k in w._d.styles if k == "paragraph")
        try:
            w._d.set_style_look(name, size=30)
        except ValueError:
            pass
        else:
            check(False, "docx のスタイルを変えられた")


if os.path.exists(ODT):
    odt_changes()
    print("odt tracked changes: ok")
    odt_style_edit()
    print("odt style edit: ok")
else:
    print(f"odt の見本({ODT})が無いので飛ばした", file=sys.stderr)


# 実物の docx。試験の材料はリポジトリの sample/(writer が読み書きしている物)
SAMPLE = os.environ.get("DOCX", os.path.join(HERE, "..", "sample", "報告書.docx"))

# --- 空の文書を作って往復する ------------------------------------------------
d = doc.Doc()
check(len(d) == 0, "作りたての文書に段落がある")
p = d.add_paragraph("ザボガードF F-02")
check(p.text == "ザボガードF F-02", "足した段落が読めない")
check(len(d) == 1, "足した段落が数に入らない")

with tempfile.TemporaryDirectory() as t:
    out = os.path.join(t, "round.docx")
    d.save(out)
    d2 = doc.Doc.open(out)
    check(d2[0].text == "ザボガードF F-02", "日本語が往復しない")

# ── The notes of a docx save: `unsupported` lists what the docx could not hold ──
# An odt with a section that is not shown (text:display="none") has nothing to show in a docx;
# the save says so, in the words of the notes the readers give
def odt_hidden_section_bytes(path):
    ns = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
          'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
          'xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"')
    content = (f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {ns} office:version="1.3">'
               '<office:automatic-styles/><office:body><office:text><text:p>shown</text:p>'
               '<text:section text:name="Hidden" text:display="none"><text:p>not shown</text:p></text:section>'
               '<text:p>after</text:p></office:text></office:body></office:document-content>')
    manifest = ('<?xml version="1.0"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" '
                'manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/>'
                '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>')
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/vnd.oasis.opendocument.text", compress_type=zipfile.ZIP_STORED)
        z.writestr("content.xml", content)
        z.writestr("META-INF/manifest.xml", manifest)


with tempfile.TemporaryDirectory() as t:
    src = os.path.join(t, "hidden.odt")
    odt_hidden_section_bytes(src)
    d = doc.Doc.open(src)
    check(d.unsupported == [], f"the odt reads without a note: {d.unsupported}")
    out = os.path.join(t, "hidden.docx")
    d.save(out)
    notes = [n for n, _ in d.unsupported] if d.unsupported and isinstance(d.unsupported[0], tuple) else list(d.unsupported)
    check(any("非表示のセクション" in str(n) and "保存で失われる" in str(n) for n in notes),
          f"a docx save lists what it dropped in unsupported: {d.unsupported}")
    # The text that is shown is in the docx, the hidden one is not
    with zipfile.ZipFile(out) as z:
        x = z.read("word/document.xml").decode("utf-8")
    check("shown" in x and "after" in x, "the text of the docx")
print("docx save notes: ok")

# ── Markdown: `Document.open("x.md")` and `doc.save("x.md")` (docs/design/markdown.ja.adoc) ──
MD_SRC = ("# 報告\n\n本文は **太字** と [リンク](http://example.com) を持つ。\n\n---\n\n"
          "1. 一つ目\n   - 入れ子\n2. 二つ目\n\n| 項目 | 金額 |\n| --- | ---: |\n| 机 | 12,000 |\n")
with tempfile.TemporaryDirectory() as t:
    src = os.path.join(t, "報告.md")
    with open(src, "w", encoding="utf-8") as f:
        f.write(MD_SRC)
    d = doc.Doc.open(src)
    check(d.unsupported == [], f"a Markdown file reads without a note: {d.unsupported}")
    check(d.paragraphs[0].text == "報告" and d.paragraphs[0].style == "heading1",
          f"the heading is a heading: {d.paragraphs[0].text!r} {d.paragraphs[0].style!r}")
    out = os.path.join(t, "out.md")
    d.save(out)
    with open(out, encoding="utf-8") as f:
        back = f.read()
    check(back == MD_SRC, f"the Markdown changes in the round trip: {back!r}")
    # An AI's Markdown report becomes a Word document: the heading is still a heading
    out_docx = os.path.join(t, "from_md.docx")
    d.save(out_docx)
    d_back = doc.Doc.open(out_docx)
    check(d_back.paragraphs[0].text == "報告" and d_back.paragraphs[0].style == "heading1",
          f"the heading of the Markdown is a heading in the docx: {d_back.paragraphs[0].text!r} {d_back.paragraphs[0].style!r}")
    check(len(d_back.tables) == 1, "the table of the Markdown is a table in the docx")
    # A docx (a new document with a colour) saved as Markdown lists what it could not hold
    d2 = doc.Doc()
    d2.add_paragraph("見出しの後の本文")
    d2.paragraphs[0].runs[0].color = "FF0000"
    out2 = os.path.join(t, "from_docx.md")
    d2.save(out2)
    notes = [n for n, _ in d2.unsupported]
    check(any("文字の色" in n for n in notes), f"a colour is listed when saved as Markdown: {d2.unsupported}")
    with open(out2, encoding="utf-8") as f:
        check("見出しの後の本文" in f.read(), "the text of the docx is in the Markdown")
# Pictures named by a path are loaded from the folder of the file; front matter is kept
import struct, zlib
def _png(w, h):
    raw = b"".join(b"\x00" + bytes([40, 120, 200]) * w for _ in range(h))
    def ch(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    return b"\x89PNG\r\n\x1a\n" + ch(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + ch(b"IDAT", zlib.compress(raw)) + ch(b"IEND", b"")
with tempfile.TemporaryDirectory() as t:
    os.makedirs(os.path.join(t, "img"))
    with open(os.path.join(t, "img", "x.png"), "wb") as f:
        f.write(_png(60, 30))
    src = os.path.join(t, "pic.md")
    md = "---\ntitle: \"Report: July\"\nauthor: Sato\ntags:\n  - a\n---\n\nText.\n\n![a](img/x.png)\n\n![b](img/none.png)\n\n![c](https://example.com/c.png)\n"
    with open(src, "w", encoding="utf-8") as f:
        f.write(md)
    d = doc.Doc.open(src)
    notes = [n for n, _ in d.unsupported]
    check(len(notes) == 2 and any("none.png" in n for n in notes) and any("Web の絵は読み込みません" in n for n in notes),
          f"the pictures that could not be loaded are listed: {d.unsupported}")
    out = os.path.join(t, "out.md")
    d.save(out)
    with open(out, encoding="utf-8") as f:
        back = f.read()
    check(back == md, f"front matter and picture paths survive: {back!r}")
    out_docx = os.path.join(t, "pic.docx")
    d.save(out_docx)
    with zipfile.ZipFile(out_docx) as z:
        media = [n for n in z.namelist() if n.startswith("word/media/")]
    check(len(media) == 1, f"the loaded picture is embedded in the docx: {media}")
    out_odt = os.path.join(t, "pic.odt")
    d.save(out_odt)
    with zipfile.ZipFile(out_odt) as z:
        pics = [n for n in z.namelist() if n.startswith("Pictures/")]
    check(len(pics) == 1, f"the loaded picture is embedded in the odt: {pics}")
# Where the pictures are loaded from: `images="folder"` refuses a path that leaves the folder
with tempfile.TemporaryDirectory() as t:
    os.makedirs(os.path.join(t, "docs"))
    with open(os.path.join(t, "up.png"), "wb") as f:
        f.write(_png(60, 30))
    src = os.path.join(t, "docs", "up.md")
    with open(src, "w", encoding="utf-8") as f:
        f.write("![a](../up.png)\n")
    d = doc.Doc.open(src)
    check(d.unsupported == [], f"by default a picture outside the folder is loaded: {d.unsupported}")
    d = doc.Doc.open(src, images="computer")
    check(d.unsupported == [], f"images='computer' loads it: {d.unsupported}")
    d = doc.Doc.open(src, images="folder")
    notes = [n for n, _ in d.unsupported]
    check(len(notes) == 1 and "up.png" in notes[0] and "文書のフォルダーの外" in notes[0],
          f"images='folder' refuses it: {d.unsupported}")
    try:
        doc.Doc.open(src, images="internet")
        check(False, "a wrong word for images must raise")
    except ValueError as e:
        check(all(w in str(e) for w in ("folder", "computer", "network", "web")), f"the words are named: {e}")
    # "web": a picture at this machine is refused before any connection (no network is needed),
    # and the other pictures still load
    web_src = os.path.join(t, "docs", "web.md")
    with open(web_src, "w", encoding="utf-8") as f:
        f.write("![a](../up.png)\n\n![b](http://127.0.0.1:9/b.png)\n\n![c](https://localhost/c.png)\n")
    d = doc.Doc.open(web_src, images="web")
    notes = [n for n, _ in d.unsupported]
    check(len(notes) == 2 and all("リンクローカル" in n for n in notes), f"images='web' refuses this machine: {d.unsupported}")
    check("127.0.0.1" in notes[0] and "localhost" in notes[1], f"each note names its address: {notes}")
    d = doc.Doc.open(web_src)
    notes = [n for n, _ in d.unsupported]
    check(len(notes) == 2 and all("Web の絵は読み込みません" in n and "画像を読み込む場所" in n for n in notes),
          f"without 'web' no address is fetched: {d.unsupported}")
print("markdown picture places: ok")
print("markdown pictures: ok")
print("markdown: ok")

# --- 実物を読む --------------------------------------------------------------
if not os.path.exists(SAMPLE):
    print(f"実物の docx({SAMPLE})が無いので飛ばした", file=sys.stderr)
    print("OK")
    sys.exit(0)

d = doc.Doc.open(SAMPLE)
check(d.unsupported == [], f"読めなかった部品がある: {d.unsupported}")
check(len(d) > 0, "実物の段落が読めない")
check(len(d.paragraphs) == len(d), "paragraphs と len が食い違う")
check(d[0].text != "", "1段落目が空")
try:
    d[9999]
    check(False, "a paragraph that is not there")
except IndexError as e:
    check("段落はは" not in str(e) and ": 9999" in str(e), f"message: {e}")
check(d[-1] is not None and d[-1].text == d.paragraphs[-1].text, "負の添字が効かない")
check(d.text.count("\n") == len(d) - 1, "本文が段落の数だけ改行で繋がっていない")

# --- 表(表・行・セルの3階建て)----------------------------------------------
check(len(d.tables) > 0, "実物の表が読めない")
t0 = d.tables[0]
rows, cols = t0.shape
check(rows > 0 and cols > 0, f"表の大きさが取れない: {t0.shape}")
check(len(t0) == rows, "len(表) が行数でない")
check(len(t0[0]) > 0, "行に列が無い")
head = t0[0][0].text
check(head != "", "セルが空")
check(t0.values()[0][0] == head, "values() と [行][列] が食い違う")

# --- text の代入: 段落の性質は据え置き、run は先頭の書式を継ぐ ----------------
# 見出しに代入しても見出しのまま(帳票の様式が壊れないのが存在理由)
head_i = next((i for i, p in enumerate(d.paragraphs) if p.style.startswith("heading")), None)
check(head_i is not None, "見出しが1つも読めていない")
hp = d[head_i]
style_before, align_before = hp.style, hp.align
was_bold = hp.runs[0].bold if hp.runs else False
hp.text = "差し替えた見出し"
check(hp.text == "差し替えた見出し", "代入した字が読み戻せない")
check(hp.style == style_before, f"代入で段落の役目が変わった: {hp.style}")
check(hp.align == align_before, "代入で行の寄せが変わった")
check(len(hp.runs) == 1, "代入で run が1本にまとまっていない")
check(hp.runs[0].bold == was_bold, "代入で先頭 run の書式を継いでいない")
try:
    hp.text = "改行を\n入れる"
    check(False, "段落に改行を黙って入れた")
except ValueError:
    pass

# --- replace: run の切れ目を残す(差し込みの本筋)-----------------------------
d = doc.Doc.open(SAMPLE)
needle = d[0].text[:3]
check(len(d.find(needle)) > 0, f"find が実物で何も拾わない: {needle!r}")
runs_before = len(d[0].runs)
n = d.replace(needle, "○" * len(needle))
check(n > 0, "replace が実物で1つも置き換えない")
check(len(d[0].runs) == runs_before, "replace で run の数が変わった(書式の分かれ目が消えた)")
check(d.replace("この字は入っていないはず", "x") == 0, "無い字を置き換えたことになっている")

# --- セルへの代入 ------------------------------------------------------------
d = doc.Doc.open(SAMPLE)
c = d.tables[0][1][0]
c.text = "2026-08-10"
check(c.text == "2026-08-10", "セルへの代入が読み戻せない")
check(d.tables[0][1][0].paragraphs[0].in_table, "セルの中の段落が in_table でない")

# --- 保存: 原本を正として、変えた所だけ書き戻す -------------------------------
# **これが売り文句の土台。** python-docx は理解できない部品を書き直してしまう
with zipfile.ZipFile(SAMPLE) as z:
    parts_before = set(z.namelist())

d = doc.Doc.open(SAMPLE)
first_before = d[0].text
d.replace("業務", "作業")
with tempfile.TemporaryDirectory() as t:
    out = os.path.join(t, "差込.docx")
    d.save(out)
    with zipfile.ZipFile(out) as z:
        parts_after = set(z.namelist())
    lost = parts_before - parts_after
    check(not lost, f"保存で原本の部品が消えた: {sorted(lost)}")

    d3 = doc.Doc.open(out)
    check(d3.unsupported == [], f"保存した物が読み直せない: {d3.unsupported}")
    check(len(d3) == len(d), "保存で段落の数が変わった")
    check(len(d3.tables) == len(d.tables), "保存で表が消えた")
    check(d3[0].text == first_before.replace("業務", "作業"), "差し込んだ字が保存されない")
    check(d3.tables[0].values() == d.tables[0].values(), "保存で表の中身が変わった")

# ── to_pdf は save(".pdf") と同じ道 ────────────────────────────────
# 名前を分けたのは、PDF だけの指定を足す置き場を作るためです
# (2026-08-30 発注者)。中身が分かれてしまわないよう、同じ PDF が
# 出ることをここで見ます。
with tempfile.TemporaryDirectory() as t:
    d = doc.Doc(lang="ja")
    d.add_paragraph("見本の文書です")
    d.add_paragraph("2段落目")
    a, b = os.path.join(t, "a.pdf"), os.path.join(t, "b.pdf")
    d.save(a)
    result = d.to_pdf(b)
    check(open(a, "rb").read() == open(b, "rb").read(),
          "to_pdf が save('.pdf') と違う PDF を出した")
    check(result == b, f"to_pdf の返りが保存先でない: {result}")

    # 名前を省くと、開いたファイルの名前の .pdf
    docx = os.path.join(t, "報告.docx")
    d.save(docx)
    p = doc.Doc.open(docx).to_pdf()
    check(p == os.path.join(t, "報告.pdf"), f"省いたときの名前が違う: {p}")
    check(os.path.exists(p), "省いたときに書かれていない")

# ── 節の用紙は docx にも全部書く ──────────────────────────────────
# 前は途中の節の sectPr が空で、余白も書き替えた辺しか入らず、
# 開いたソフトの既定(英語圏の Word なら Letter)になっていました
# (2026-08-30)。
with tempfile.TemporaryDirectory() as t:
    d = doc.Doc(lang="ja")
    d.add_paragraph("1節")
    s = d.add_section()
    s.page_width, s.page_height = 254 * 36000, 180 * 36000
    s.left_margin = 30 * 36000
    d.add_paragraph("2節")
    out = os.path.join(t, "節.docx")
    d.save(out)
    with zipfile.ZipFile(out) as z:
        x = z.read("word/document.xml").decode("utf-8")
    sects = re.findall(r"<w:sectPr.*?</w:sectPr>|<w:sectPr[^>]*/>", x, re.S)
    check(len(sects) == 2, f"節が2つでない: {len(sects)}")
    for i, sx in enumerate(sects):
        check("w:pgSz" in sx, f"節{i + 1}に紙の大きさが無い")
        for side in ("w:top", "w:right", "w:bottom", "w:left"):
            check(side in sx, f"節{i + 1}に {side} の余白が無い")
    check('w:orient="landscape"' in sects[1], "横長の節に向きの印が無い")
    check('w:w="11906"' in sects[0], f"1節目が A4 でない: {sects[0]}")

# ── 段落のスタイルは日本語の別名と heading4〜9・tof も受ける ─────────────
# 手引きが `p.style = '箇条書き'` と書いているのに断っていました
d = doc.Doc()
p = d.add_paragraph("一")
p.style = "箇条書き"
check(p.style == "List Bullet", f"箇条書きが List Bullet にならない: {p.style}")
p = d.add_paragraph("二")
p.style = "番号付き"
check(p.style == "List Number", f"番号付きが List Number にならない: {p.style}")
for name in ("heading4", "heading9", "tof", "toc2", "見出し5"):
    p = d.add_paragraph(name)
    p.style = name
    yomi = {"見出し5": "heading5"}.get(name, name)
    check(p.style == yomi, f"{name} を受けない: {p.style}")

# ── add_section("continuous") の始め方は新しい節に付く ────────────────
# 前は1つ前の節に付いて見えました(python-docx は新しい節に付けます)
d = doc.Doc()
d.add_paragraph("1節")
s2 = d.add_section("continuous")
d.add_paragraph("2節")
check(d.sections[0].start_type == "new_page", f"1節目が {d.sections[0].start_type}")
check(s2.start_type == "continuous", f"足した節が {s2.start_type}")
check(d.sections[-1].start_type == "continuous", "末尾の節に始め方が付かない")
s3 = d.add_section()
check(s3.start_type == "new_page" and d.sections[1].start_type == "continuous",
      "3節目を足すと2節目の始め方が変わる")
with tempfile.TemporaryDirectory() as t:
    out = os.path.join(t, "節.docx")
    d.save(out)
    with zipfile.ZipFile(out) as z:
        x = z.read("word/document.xml").decode("utf-8")
    sects = re.findall(r"<w:sectPr.*?</w:sectPr>|<w:sectPr[^>]*/>", x, re.S)
    check(len(sects) == 3, f"節が3つでない: {len(sects)}")
    # docx の w:type は「その sectPr で終わる節の始め方」です(Word と同じ)。
    # 2節目が continuous なので、印は2つ目の sectPr に付きます
    check('w:val="continuous"' in sects[1], "continuous の印が2節目の sectPr に無い")
    check('w:val="continuous"' not in sects[2], "末尾の節に continuous が残る")
    d2 = doc.Doc(out)
    check([s.start_type for s in d2.sections] == ["new_page", "continuous", "new_page"],
          f"読み直した始め方が違う: {[s.start_type for s in d2.sections]}")

# ── 差し込み(render)と記入欄(fill)、ページ数 ────────────────────────
d = doc.Doc()
d.add_paragraph("宛先 {{宛名}} 様 合計 {{合計}} 円")
r = d.render({"宛名": "サンプル商事株式会社", "合計": 1440000})
check(d.paragraphs[0].text == "宛先 サンプル商事株式会社 様 合計 1440000 円",
      f"render で差し込めない: {d.paragraphs[0].text}")
try:
    d.fill("無い欄", "x")
    check(False, "無い記入欄に fill が黙って成功する")
except KeyError:
    pass
check(d.page_count() == 1, f"1枚の文書のページ数が {d.page_count()}")
for i in range(80):
    d.add_paragraph("行 %d" % i)
check(d.page_count() >= 2, f"80 行の文書のページ数が {d.page_count()}")

print("OK")

# --- ブロックの語彙(2026-09-04): 番号で AsciiDoc の字を読み書きする -----------
with tempfile.TemporaryDirectory() as td:
    src = "= 報告\n\n== 概況\n\n受注は3件。\n\n|===\n|件名 |金額\n|外壁 |640,200\n|===\n\n== 予定\n\n8月に着手。\n"
    p = os.path.join(td, "報告.adoc")
    with open(p, "w", encoding="utf-8") as f:
        f.write(src)
    d = doc.Doc(p)
    check(d.adoc() == src, "adoc を開いて adoc で返すと同じ字にならない")
    check(d.block_count == 6, f"ブロックの数が違う: {d.block_count}")
    o = d.outline()
    check([(i, lv, t) for i, lv, t in o] == [(0, 0, "報告"), (1, 1, "概況"), (4, 1, "予定")], f"地図が違う: {o}")
    b = d.blocks(2, 3)
    check(b[0][2] == "受注は3件。\n" and b[1][2].startswith("|==="), f"ブロックが読めない: {b}")
    stamp = b[0][1]
    check(d.replace_blocks(2, 2, "受注は4件。\n\n* 外壁\n", stamps=[stamp]) == 2, "書き替えの数が違う")
    check(d.find_blocks("外壁")[0][0] == 3, f"探せない: {d.find_blocks('外壁')}")
    try:
        d.replace_blocks(2, 2, "x\n", stamps=[stamp])
        check(False, "古い照合の字を断らない")
    except ValueError as e:
        check("変わっています" in str(e), f"断りの文が違う: {e}")
    check(d.insert_blocks(d.block_count, "終わり。\n") == 1, "末尾に足せない")
    check(d.delete_blocks(1, 3) == 3, "消せない")
    check([t for _, _, t in d.outline()] == ["報告", "予定"], f"消した後の地図が違う: {d.outline()}")
    out = os.path.join(td, "out.adoc")
    d.save(out)
    with open(out, encoding="utf-8") as f:
        back = f.read()
    # 消したのは 1〜3(概況・受注・箇条書き)なので、題の次に表が来る
    check(back.startswith("= 報告\n\n|===\n") and "== 予定" in back and back.endswith("終わり。\n"), f"adoc で保存できない: {back!r}")
    # docx から開いた物も adoc で読める
    dd = doc.Doc(SAMPLE)
    check(dd.block_count > 0 and len(dd.blocks(0)[0][2]) > 0, "docx の文書をブロックで読めない")
print("block API: ok")

# A document form filled from a data book, with the marks of sheet forms
with tempfile.TemporaryDirectory() as t:
    from officework import sheet
    import warnings
    data_path = os.path.join(t, "d.sheet.adoc")
    with open(data_path, "w", encoding="utf-8") as f:
        f.write("= データ\n\n.基本\n|===\n|届出日 |2019-05-01\n|氏名 |山田 太郎\n|送達場所 |勤務先\n|===\n")
    form = doc.Doc()
    form.add_paragraph("令和{届出日.和暦年}年{届出日.月}月　氏名　{氏名}")
    form.add_paragraph("{送達場所=住所}住所　{送達場所=勤務先}勤務先")
    form.add_paragraph("電話　{電話}")
    with warnings.catch_warnings(record=True) as w:
        warnings.simplefilter("always")
        filled = doc.Doc.fill_form(form, sheet.Book.open(data_path))
    texts = [p.text for p in filled.paragraphs]
    check(texts[0] == "令和元年5月　氏名　山田 太郎", f"様式の差し込み: {texts[0]!r}")
    check(texts[1] == "□住所　■勤務先", f"チェックボックス: {texts[1]!r}")
    check(texts[2] == "電話　", f"答えの無い印が残った: {texts[2]!r}")
    check(filled.missing == ["電話"] and any("電話" in str(x.message) for x in w), f"missing: {filled.missing}")
    # The draw list names the fields where their answers were set
    dl = filled.draw_list()
    fs = {f["name"]: f for f in dl["pages"][0]["fields"]}
    check(set(fs) >= {"届出日", "氏名", "送達場所", "電話"}, f"文書の欄: {sorted(fs)}")
    check(fs["送達場所"]["kind"] == "choice" and fs["送達場所"]["options"] == ["住所", "勤務先"], f"チェックボックスの欄: {fs['送達場所']}")
    check(fs["氏名"]["rect"][0] > fs["届出日"]["rect"][0], "氏名の四角が日付より左にある")
    check(dl["missing"] == ["電話"], "描画一覧に missing が無い")
    # A choice in running text is circled by a shape on its page
    form2 = doc.Doc()
    form2.add_paragraph("地方・簡易の別　{地方・簡易:地方・簡易}")
    data2 = os.path.join(t, "d2.sheet.adoc")
    with open(data2, "w", encoding="utf-8") as f:
        f.write("= データ\n\n.基本\n|===\n|地方・簡易 |簡易\n|===\n")
    c2 = doc.Doc.fill_form(form2, sheet.Book.open(data2)).draw_list()
    plain2 = doc.Doc.fill_form(form2, sheet.Book.open(data_path)).draw_list()
    count = lambda x: sum(1 for it in x["pages"][0]["items"] if it["type"] in ("line", "path"))
    check(count(c2) > count(plain2), "文の中の選択肢に丸が無い")
    # Rows a document form has no room for go on to a 別紙
    form3 = doc.Doc()
    t3 = form3.add_table(rows=1, cols=2)
    t3.cell(0, 0).text = "{経歴.1.年}"
    t3.cell(0, 1).text = "{経歴.1.内容}"
    data3 = os.path.join(t, "d3.sheet.adoc")
    with open(data3, "w", encoding="utf-8") as f:
        f.write("= データ\n\n.経歴\n|===\n|年 |内容\n\n|2009 |入学\n|2013 |卒業\n|2013 |入社\n|===\n")
    b3 = doc.Doc.fill_form(form3, sheet.Book.open(data3))
    check(b3.overflow == [("経歴", 2, 3)], f"別紙に回った表: {b3.overflow}")
    texts3 = " ".join(p.text for p in b3.paragraphs)
    check("別紙" in texts3 and "経歴（続き）" in texts3, f"別紙の見出しが無い: {texts3}")
    f3 = [f["name"] for pg in b3.draw_list()["pages"] for f in pg["fields"]]
    check("経歴.3.内容" in f3, f"別紙の欄が無い: {f3}")
print("fill_form: ok")

# --- 変更履歴のある docx は変更履歴を付けたまま保存する(2026-10-31)---------------
# 変更履歴(ECMA-376 17.13.5)は模型に持つ。本文は変更をすべて承諾した姿(挿入は入り、
# 削除は入らない)。保存は変更を、書いた人と日時もそのままで書き戻す
if os.path.exists(SAMPLE):
    def document_xml(path):
        with zipfile.ZipFile(path) as z:
            return z.read("word/document.xml").decode("utf-8")

    with tempfile.TemporaryDirectory() as t:
        tracked = os.path.join(t, "tracked.docx")
        with zipfile.ZipFile(SAMPLE) as zip_in, zipfile.ZipFile(tracked, "w") as zout:
            for item in zip_in.infolist():
                data = zip_in.read(item.filename)
                if item.filename == "word/document.xml":
                    x = data.decode("utf-8")
                    at = x.index("</w:p>")
                    x = (x[:at] + '<w:ins w:id="9001" w:author="t" w:date="2026-10-31T00:00:00Z"><w:r><w:t>追加の字</w:t></w:r></w:ins>'
                         '<w:del w:id="9002" w:author="u" w:date="2026-10-31T01:00:00Z"><w:r><w:delText>消えた字</w:delText></w:r></w:del>' + x[at:])
                    data = x.encode("utf-8")
                zout.writestr(item, data)
        d = doc.Doc.open(tracked)
        check("追加の字" in d.text and "消えた字" not in d.text, "変更履歴のある文書が確定後の姿で読めない")
        out = os.path.join(t, "out.docx")
        d.save(out)
        xml = document_xml(out)
        check('w:author="t" w:date="2026-10-31T00:00:00Z"' in xml and "<w:ins " in xml, f"挿入が戻らない: {xml[:200]}")
        check('w:author="u" w:date="2026-10-31T01:00:00Z"' in xml and "消えた字</w:delText>" in xml, "削除が戻らない")
        # 開き直しても同じ本文で、もう一度保存しても残る
        d2 = doc.Doc.open(out)
        check(d2.text == d.text, "開き直すと本文が変わる")
        d2.save(out)
        check("消えた字</w:delText>" in document_xml(out), "2回保存すると削除が消える")
        # 本文を直した後の保存でも、削除された字は残る
        p = d2.paragraphs[0]
        p.text = p.text + "!"
        d2.save(out)
        xml = document_xml(out)
        check("消えた字</w:delText>" in xml and "!" in xml, "本文を直すと削除が消える")
        # 元のファイルへの上書きもできる
        d.save(tracked)
        check("消えた字</w:delText>" in document_xml(tracked), "上書きで削除が消える")
        # docx 以外への書き出しは今までどおり
        d.save(os.path.join(t, "out.adoc"))
        check(os.path.exists(os.path.join(t, "out.adoc")), "adoc に書き出せない")
        # 変更履歴の無い文書は変更履歴を書かない
        d3 = doc.Doc.open(SAMPLE)
        d3.save(out)
        check("<w:ins " not in document_xml(out) and "<w:del " not in document_xml(out), "変更履歴の無い文書に変更履歴が出る")
print("tracked changes: ok")

# --- フィールドは update_fields で計算し直す(開く・保存では計算し直さない)---------------
# Euro-Office と同じ。PAGEREF の結果は、ファイルにある "99" のまま保存され、
# update_fields() を呼んだときだけページ番号になる
with tempfile.TemporaryDirectory() as t:
    base = os.path.join(t, "base.docx")
    d = doc.Doc()
    d.add_paragraph("見出し")
    d.add_paragraph("参照: ")
    d.save(base)
    stale = os.path.join(t, "stale.docx")
    with zipfile.ZipFile(base) as zip_in, zipfile.ZipFile(stale, "w") as zout:
        for item in zip_in.infolist():
            data = zip_in.read(item.filename)
            if item.filename == "word/document.xml":
                x = data.decode("utf-8")
                # bookmark the first paragraph, and put a stale PAGEREF in the second
                x = x.replace("<w:r>", '<w:bookmarkStart w:id="1" w:name="h1"/><w:r>', 1)
                at = x.index("</w:p>")
                x = x[:at] + '<w:bookmarkEnd w:id="1"/>' + x[at:]
                at = x.rindex("</w:p>")
                x = x[:at] + ('<w:fldSimple w:instr=" PAGEREF h1 \\h "><w:r><w:t>99</w:t></w:r></w:fldSimple>') + x[at:]
                data = x.encode("utf-8")
            zout.writestr(item, data)
    d = doc.Doc.open(stale)
    check(d[1].text.endswith("99"), f"ファイルの結果を読めない: {d[1].text!r}")
    resaved = os.path.join(t, "resaved.docx")
    d.save(resaved)
    check("99" in zipfile.ZipFile(resaved).read("word/document.xml").decode("utf-8"), "保存で結果が計算し直された")
    n = d.update_fields()
    check(n == 1, f"update_fields の返り値が {n}")
    check(d[1].text.endswith("1") and not d[1].text.endswith("99"), f"ページ番号にならない: {d[1].text!r}")
    check(d.update_fields() == 0, "2回目も変わった")
print("update_fields: ok")

# --- 変更履歴を承諾・拒否する(2026-11-04。Euro-Office の動きに合わせる)--------------
with tempfile.TemporaryDirectory() as t:
    src = os.path.join(t, "tracked.docx")
    base = os.path.join(t, "base.docx")
    d0 = doc.Doc()
    d0.add_paragraph("Before after")
    d0.save(base)
    with zipfile.ZipFile(base) as zip_in, zipfile.ZipFile(src, "w") as zout:
        for item in zip_in.infolist():
            data = zip_in.read(item.filename)
            if item.filename == "word/document.xml":
                x = data.decode("utf-8")
                at = x.index("</w:p>")
                x = (x[:at] + '<w:ins w:id="9001" w:author="Aki" w:date="2026-10-30T09:00:00Z"><w:r><w:t> new</w:t></w:r></w:ins>'
                     '<w:del w:id="9002" w:author="Bo" w:date="2026-10-31T01:02:03Z"><w:r><w:delText> old</w:delText></w:r></w:del>' + x[at:])
                data = x.encode("utf-8")
            zout.writestr(item, data)

    def xml_of(path):
        with zipfile.ZipFile(path) as z:
            return z.read("word/document.xml").decode("utf-8")

    d = doc.Doc.open(src)
    ch = d.changes
    check([(c.kind, c.author, c.text) for c in ch] == [("insertion", "Aki", " new"), ("deletion", "Bo", " old")]
          or [(c.kind, c.author, c.text) for c in ch] == [("deletion", "Bo", " old"), ("insertion", "Aki", " new")],
          f"変更の一覧: {ch}")
    check(ch[0].date is not None and ch[0].date.startswith("2026-10-"), f"日時: {ch[0].date}")
    check(d.text == "Before after new" and d.original_text == "Before after old", f"{d.text!r} / {d.original_text!r}")
    check(d.text == "Before after new", "original_text が文書を変えた")
    # Reject one change, then the list is out of date
    ins = [c for c in d.changes if c.kind == "insertion"][0]
    stale = d.changes
    check(ins.reject() == 1 and d.text == "Before after", f"挿入を拒否: {d.text!r}")
    try:
        stale[0].accept()
        check(False, "古い一覧の変更を承諾できてしまった")
    except RuntimeError:
        pass
    check([c.kind for c in d.changes] == ["deletion"], "残りの変更")
    check(d.accept_all_changes() == 1 and d.changes == [], "すべて承諾")
    out = os.path.join(t, "out.docx")
    d.save(out)
    x = xml_of(out)
    check("<w:ins " not in x and "<w:del " not in x and "delText" not in x, "承諾した後の保存に変更履歴が残る")
    # Reject everything
    d = doc.Doc.open(src)
    check(d.reject_all_changes() == 2 and d.text == "Before after old", f"すべて拒否: {d.text!r}")
    d.save(out)
    x = xml_of(out)
    check("<w:ins " not in x and "<w:del " not in x and "old" in x, "拒否した後の保存")

# --- odt: fill-in fields, macros noted, format_blocks ----------------------------
import shutil
import subprocess
import tempfile
import zipfile

_BODY = ('<text:user-field-decls><text:user-field-decl office:value-type="string" office:string-value="旧社名" text:name="会社名"/></text:user-field-decls>'
         '<text:p>宛先: <text:text-input text:description="氏名">山田</text:text-input> 様</text:p>'
         '<text:p><text:user-field-get text:name="会社名">旧社名</text:user-field-get>と<text:user-field-get text:name="会社名">旧社名</text:user-field-get></text:p>')


def _make_odt(path, extra=None):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/vnd.oasis.opendocument.text")
        z.writestr("content.xml", '<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
                   'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text>' + _BODY + '</office:text></office:body></office:document-content>')
        for n, t in (extra or {}).items():
            z.writestr(n, t)


with tempfile.TemporaryDirectory() as td:
    src = os.path.join(td, "f.odt")
    _make_odt(src)
    od = doc.Doc.open(src)
    check(od.fields() == [("氏名", "山田"), ("会社名", "旧社名")], f"odt fields: {od.fields()}")
    check(od.fill("氏名", "田中") == 1 and od.fill("会社名", "新社名") == 1, "odt fill counts")
    try:
        od.fill("無い", "x")
    except KeyError:
        pass
    else:
        check(False, "odt fill of an unknown name did not raise KeyError")
    out = os.path.join(td, "g.odt")
    od.save(out)
    exe = shutil.which("soffice")
    if exe:
        subprocess.run([exe, f"-env:UserInstallation=file://{td}/lo", "--headless", "--convert-to", "txt:Text", "--outdir", td, out], capture_output=True, timeout=180)
    # A soffice that is present but cannot convert here (a runner without a
    # display or a usable profile) is skipped like a missing one
    if exe and os.path.exists(os.path.join(td, "g.txt")):
        txt = open(os.path.join(td, "g.txt"), encoding="utf-8-sig").read()
        check("田中" in txt and "新社名と新社名" in txt and "山田" not in txt, f"LibreOffice shows: {txt!r}")
    else:
        print("NOTE: soffice is missing or did not convert: the LibreOffice check of odt fill was skipped", file=sys.stderr)
    # macros are noted on open and on save
    _make_odt(os.path.join(td, "m.odt"), {"Scripts/python/a.py": "def f(): pass"})
    om = doc.Doc.open(os.path.join(td, "m.odt"))
    check(any("マクロ" in n for n, _ in om.unsupported), f"odt macros not noted: {om.unsupported}")
    om.save(os.path.join(td, "m2.odt"))
    with zipfile.ZipFile(os.path.join(td, "m2.odt")) as z:
        check(not any(n.startswith("Scripts/") for n in z.namelist()), "macros were carried over")
    # format_blocks: look that AsciiDoc cannot say
    nd = doc.Doc()
    nd.insert_blocks(0, "一つ目\n\n二つ目\n")
    check(nd.format_blocks(0, 0, color="FF0000", size=16, align="center", bold=True) == 1, "format_blocks count")
    p0 = nd.paragraphs[0]
    check(p0.align == "center" and p0.runs[0].color == "FF0000" and p0.runs[0].size_pt == 16 and p0.runs[0].bold, "format_blocks look")
    check(nd.paragraphs[1].align is None and nd.paragraphs[1].runs[0].color is None, "format_blocks touched another block")
    nd.format_blocks(0, color=None)
    check(nd.paragraphs[0].runs[0].color is None, "None did not take the colour away")
    try:
        nd.format_blocks(0, 0, colour="x")
    except TypeError:
        pass
    else:
        check(False, "an unknown look was accepted")

print("accept/reject changes: ok")

# VBA is kept when saving to a macro-enabled extension, byte for byte, and never run
def _add_vba(src, dst, main_old, main_new, part, rels_part, rels_old):
    blob = bytes(range(256)) * 3
    with zipfile.ZipFile(src) as zi, zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as zip_out:
        for n in zi.namelist():
            data = zi.read(n)
            if n == "[Content_Types].xml":
                data = data.decode().replace(main_old, main_new).replace(
                    "</Types>", '<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>').encode()
            if n == rels_part:
                data = data.decode().replace(
                    "</Relationships>",
                    '<Relationship Id="rIdVba" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>').encode()
            zip_out.writestr(n, data)
        zip_out.writestr(part, blob)
    return blob

with tempfile.TemporaryDirectory() as td:
    base = os.path.join(td, "base.docx")
    nd = doc.Doc()
    nd.insert_blocks(0, "本文\n")
    nd.save(base)
    docm = os.path.join(td, "a.docm")
    blob = _add_vba(base, docm,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
        "application/vnd.ms-word.document.macroEnabled.main+xml",
        "word/vbaProject.bin", "word/_rels/document.xml.rels", "")
    d1 = doc.Doc.open(docm)
    check(any("マクロ" in n for n, _ in d1.unsupported), f"docm macros not noted: {d1.unsupported}")
    d1.insert_blocks(1, "追加\n")
    d1.save(os.path.join(td, "b.docm"))
    with zipfile.ZipFile(os.path.join(td, "b.docm")) as z:
        check(z.read("word/vbaProject.bin") == blob, "docm saved as docm lost or changed vbaProject.bin")
        check("macroEnabled.main+xml" in z.read("[Content_Types].xml").decode(), "docm lost the macro-enabled type")
        check("vbaProject" in z.read("word/_rels/document.xml.rels").decode(), "docm lost the project relationship")
    d1.save(os.path.join(td, "c.docx"))
    with zipfile.ZipFile(os.path.join(td, "c.docx")) as z:
        check("word/vbaProject.bin" not in z.namelist(), "docm saved as docx carried the project")
        check("macroEnabled" not in z.read("[Content_Types].xml").decode(), "docx got the macro-enabled type")
print("vba kept for docm: ok")

# --- Dates on comments ---
import datetime as _dt

with tempfile.TemporaryDirectory() as td:
    nd = doc.Doc()
    nd.insert_blocks(0, "本文\n\n二つ目\n")
    p0 = nd.paragraphs[0]
    p0.add_comment("x", "甲")
    p0.add_comment("y", "乙", date=_dt.datetime(2026, 12, 5, 9, 5))
    p0.add_comment("z", "丙", date="2024-12-17T10:45:00Z")
    nd.paragraphs[1].add_comment("w", "丁", date=_dt.datetime(2026, 12, 5, 9, 5, tzinfo=_dt.timezone.utc))
    check(len(nd.comments) == 4, f"document-level comments: {nd.comments}")
    for ext in ("docx", "odt"):
        out = os.path.join(td, "c." + ext)
        nd.save(out)
        back = doc.Doc.open(out)
        cs = back.paragraphs[0].comments
        check(len(cs) == 3, f"{ext}: comments after reopening: {cs}")
        a, t = cs[0]
        check((a, t) == ("甲", "x"), f"{ext}: a comment still unpacks as (author, text)")
        check(isinstance(cs[0].date, _dt.datetime) and abs((_dt.datetime.now() - cs[0].date).total_seconds()) < 180,
              f"{ext}: no date or a wrong one: {cs[0].date}")
        check(cs[1].date == _dt.datetime(2026, 12, 5, 9, 5), f"{ext}: {cs[1].date}")
        check(cs[2].date == _dt.datetime(2024, 12, 17, 10, 45), f"{ext}: {cs[2].date}")
        check(len(back.comments) == 4 and back.comments[3].author == "丁", f"{ext}: d.comments: {back.comments}")
        if ext == "docx":
            with zipfile.ZipFile(out) as z:
                x = z.read("word/comments.xml").decode("utf-8")
            check('w:date="2026-12-05T09:05:00Z"' in x and 'w:date="2024-12-17T10:45:00Z"' in x, x)
        else:
            with zipfile.ZipFile(out) as z:
                x = z.read("content.xml").decode("utf-8")
            check("<dc:date>2026-12-05T09:05:00</dc:date>" in x and "<dc:date>2024-12-17T10:45:00</dc:date>" in x, x)
print("comment dates: ok")


# --- Formats (書式): the name in the head, the variants, and html / pdf / adoc ---
def _formats():
    old_home = os.environ.get("HOME")
    with tempfile.TemporaryDirectory() as td:
        # The shared formats live under HOME, so give this test its own
        os.environ["HOME"] = os.path.join(td, "home")
        try:
            work = os.path.join(td, "work")
            os.makedirs(os.path.join(work, "書式"))
            big = "[文書]\n大きさ = 20\n"
            with open(os.path.join(work, "書式", "通知文.toml"), "w", encoding="utf-8") as f:
                f.write(big)

            # formats() names the base formats, with the variants that exist
            check(doc.formats(work) == {"標準": [], "通知文": []}, f"formats: {doc.formats(work)}")
            check(doc.shared_formats() == [], f"shared: {doc.shared_formats()}")

            # make_variant: a whole copy, refused when it exists
            web = doc.make_variant(work, "通知文", "web")
            check(web.endswith("通知文-web.toml") and "可変" in open(web, encoding="utf-8").read(), f"web variant: {web}")
            pr = doc.make_variant(work, "通知文", "print")
            check(pr.endswith("通知文-印刷.toml"), f"print variant: {pr}")
            try:
                doc.make_variant(work, "通知文", "web")
                check(False, "an existing variant was overwritten")
            except ValueError:
                pass
            check(doc.formats(work)["通知文"] == ["web", "print"], f"variants: {doc.formats(work)}")

            # copy_format takes the variants and refuses an existing name
            made = doc.copy_format(work, "通知文", "報告書")
            check(len(made) == 3 and doc.formats(work)["報告書"] == ["web", "print"], f"copy: {made}")
            try:
                doc.copy_format(work, "通知文", "報告書")
                check(False, "copy_format overwrote")
            except ValueError:
                pass

            # The name in the head of an adoc
            p = os.path.join(work, "通知.adoc")
            with open(p, "w", encoding="utf-8") as f:
                f.write("= 通知\n:lang: en\n\n本文です。\n")
            d = doc.Doc.open(p)
            check(d.format is None, f"no name: {d.format}")
            d.format = "通知文"
            check(d.format == "通知文", "set the name")
            d.save(p)
            check(":書式: 通知文\n" in open(p, encoding="utf-8").read(), "the name is written to the head")
            d = doc.Doc.open(p)
            check(d.format == "通知文", "the name is read again")

            # html: the web variant and the language of the document
            h = os.path.join(work, "通知.html")
            d.save(h)
            html = open(h, encoding="utf-8").read()
            check('<html lang="en">' in html, "html lang follows :lang:")
            check("max-width:42em" in html, "the web variant (width 可変) is used")
            d.format = "報告書-無い"
            d.save(h)
            check("max-width:42em" not in open(h, encoding="utf-8").read(), "a format that is not there falls back to the default")
            d.format = None
            check(d.format is None, "clear the name")
            d.save(p)
            check("書式" not in open(p, encoding="utf-8").read(), "the name is removed from the head")

            # pdf: the print variant is used (a larger size gives more pages than the default)
            long_text = "= 長い\n\n" + "\n\n".join("段落 %d の本文です。" % i for i in range(60)) + "\n"
            lp = os.path.join(work, "長い.adoc")
            with open(lp, "w", encoding="utf-8") as f:
                f.write(long_text)
            out_a = os.path.join(work, "a.pdf")
            doc.Doc.open(lp).save(out_a)
            d = doc.Doc.open(lp)
            d.format = "通知文"
            out_b = os.path.join(work, "b.pdf")
            d.save(out_b)
            check(open(out_b, "rb").read().startswith(b"%PDF") and open(out_a, "rb").read() != open(out_b, "rb").read(),
                  "the print variant changes the pdf")

            # Markdown: the name is in the front matter
            m = os.path.join(work, "メモ.md")
            with open(m, "w", encoding="utf-8") as f:
                f.write("---\nauthor: 山田\n---\n\n本文です。\n")
            d = doc.Doc.open(m)
            check(d.format is None, "md without a name")
            d.format = "通知文"
            d.save(m)
            text = open(m, encoding="utf-8").read()
            check("書式: 通知文" in text and "author: 山田" in text, f"md front matter: {text!r}")
            check(doc.Doc.open(m).format == "通知文", "md name is read")
            d = doc.Doc.open(m)
            d.format = None
            d.save(m)
            text = open(m, encoding="utf-8").read()
            check("書式" not in text and "author: 山田" in text, f"md name removed, other key kept: {text!r}")
            m2 = os.path.join(work, "素.md")
            with open(m2, "w", encoding="utf-8") as f:
                f.write("本文です。\n")
            d = doc.Doc.open(m2)
            d.format = "通知文"
            d.save(m2)
            d = doc.Doc.open(m2)
            d.format = None
            d.save(m2)
            check(open(m2, encoding="utf-8").read().strip() == "本文です。", "the front matter goes with the last line")

            # docx -> adoc + format
            src = os.path.join(work, "元.docx")
            nd = doc.Doc()
            nd.insert_blocks(0, "= 題\n\n本文\n")
            nd.save(src)
            out_adoc = os.path.join(work, "元.adoc")
            toml = doc.Doc.open(src).save_adoc(out_adoc)
            check(toml.endswith(os.path.join("書式", "元.toml")) and os.path.isfile(toml), f"save_adoc format: {toml}")
            check(":書式: 元\n" in open(out_adoc, encoding="utf-8").read(), "save_adoc names the format")
            # The same name again gets a number, so the first format is not changed
            toml2 = doc.Doc.open(src).save_adoc(out_adoc)
            check(toml2.endswith("元-2.toml"), f"save_adoc second: {toml2}")
        finally:
            if old_home is None:
                os.environ.pop("HOME", None)
            else:
                os.environ["HOME"] = old_home


_formats()
print("formats: ok")


def _kinsoku_level():
    d = doc.Doc()
    check(d.kinsoku_level == "high", f"a new document is high: {d.kinsoku_level}")
    d.kinsoku_level = "standard"
    check(d.kinsoku_level == "standard", "set standard")
    try:
        d.kinsoku_level = "low"
        check(False, "a wrong level is refused")
    except ValueError:
        pass
    d.kinsoku_level = "high"
    with tempfile.TemporaryDirectory() as t:
        out = os.path.join(t, "k.docx")
        d.save(out)
        with zipfile.ZipFile(out) as z:
            check("<w:strictFirstAndLastChars/>" in z.read("word/settings.xml").decode(), "high is saved in settings.xml")
        check(doc.Doc.open(out).kinsoku_level == "high", "high is read back")
        d.kinsoku_level = "standard"
        d.save(out)
        with zipfile.ZipFile(out) as z:
            st = z.read("word/settings.xml").decode() if "word/settings.xml" in z.namelist() else ""
            check("strictFirstAndLastChars" not in st, "standard writes nothing")
        check(doc.Doc.open(out).kinsoku_level == "standard", "standard is read back")


_kinsoku_level()
print("kinsoku_level: ok")


def _header_with_a_table():
    """A header that holds a table: its paragraphs are edited, and the table stays where it is"""
    w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
    para = lambda t: f"<w:p><w:r><w:t>{t}</w:t></w:r></w:p>"
    table = f'<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:tcPr/>{para("cell")}</w:tc></w:tr></w:tbl>'
    with tempfile.TemporaryDirectory() as t:
        src, made, out = (os.path.join(t, n) for n in ("a.docx", "b.docx", "c.docx"))
        d = doc.Doc()
        d.header = "x"
        d.save(src)
        with zipfile.ZipFile(src) as z, zipfile.ZipFile(made, "w") as o:
            part = next(n for n in z.namelist() if n.startswith("word/") and b"<w:hdr" in z.read(n))
            for n in z.namelist():
                o.writestr(n, f'<w:hdr xmlns:w="{w}">{para("one")}{table}{para("two")}</w:hdr>' if n == part else z.read(n))
        d = doc.Doc.open(made)
        check(d.header == "one\ntwo", f"the paragraphs beside the table: {d.header!r}")
        d.header = "one\nchanged"
        d.save(out)
        with zipfile.ZipFile(out) as z:
            x = z.read(part).decode()
        at = [x.find(s) for s in (">one<", "<w:tbl>", ">cell<", "</w:tbl>", ">changed<")]
        check(-1 not in at and at == sorted(at), f"the table stays between them: {at}")


_header_with_a_table()
print("header with a table: ok")
