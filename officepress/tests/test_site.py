# Tests of the site build (`officepress`): a small site in a temporary folder.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site.py
import os
import shutil
import struct
import sys
import tempfile
import xml.etree.ElementTree as ET
import zlib

from officepress import site


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def png(w, h):
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d))
    raw = b"".join(b"\x00" + b"\xff\x00\x00" * w for _ in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


root = tempfile.mkdtemp(prefix="ow-site-")
src = os.path.join(root, "src")
os.makedirs(os.path.join(src, "img"))
os.makedirs(os.path.join(src, "memo"))


def put(rel, text):
    with open(os.path.join(src, rel), "w", encoding="utf-8") as f:
        f.write(text)


with open(os.path.join(src, "img", "a.png"), "wb") as f:
    f.write(png(40, 20))
put("サイト.toml",
    'タイトル = "試験サイト"\n説明 = "説明です"\nURL = "https://example.com/blog"\n'
    'ヘッダー = "ヘッダーの文"\nトップの記事数 = 5\n\n'
    '[メニュー]\nホーム = "index.html"\n記事一覧 = "archive.html"\n会社 = "about.md"\n')
put("first.md", "---\ntitle: 最初の記事\ndate: 2026-12-01\ncategory: [お知らせ, 技術]\n---\n"
                "最初の段落です。[次の記事](memo/second.adoc) へ。\n\n![図](img/a.png)\n\nもう一つ。\n")
put("memo/second.adoc", "= 二つ目の記事\n:date: 2026-12-10\n:category: 技術\n\n"
                        "二つ目の段落です。link:../first.md[最初]\n")
put("about.md", "---\ntitle: 会社について\n---\n会社の説明です。\n")
put("draft.md", "---\ntitle: 下書き\ndate: 2026-12-11\ndraft: true\n---\nまだ出さない。\n")
put("page.html", '<html><head><title>HTML のページ</title><meta name="date" content="2026-12-05">'
                 '<meta name="category" content="お知らせ"></head>'
                 '<body><h1>HTML のページ</h1><p>HTML の本文。<a href="about.md">会社</a></p></body></html>')

r = site.build(src)
out = os.path.join(src, "公開")
check(r.out == out, r.out)


def read(rel):
    with open(os.path.join(out, *rel.split("/")), "rb") as f:
        return f.read().decode("utf-8")


for rel in ("index.html", "archive.html", "feed.xml", "style.css", "first.html", "memo/second.html",
            "about.html", "page.html", "category/技術.html", "category/お知らせ.html", "img/a.png"):
    check(os.path.isfile(os.path.join(out, *rel.split("/"))), f"{rel} is missing")
check(not os.path.exists(os.path.join(out, "draft.html")), "a draft was built")
check(r.skipped_drafts == ["draft.md"], r.skipped_drafts)
check(r.articles == 3 and r.fixed_pages == 1, (r.articles, r.fixed_pages))
check(r.untitled == [], r.untitled)

# links to .md/.adoc are .html, and the pictures are copied
first = read("first.html")
check('href="memo/second.html"' in first, first)
check(".adoc" not in first and 'src="img/a.png"' in first, first)
check('href="../first.html"' in read("memo/second.html"), read("memo/second.html"))
check('href="about.html"' in read("page.html"), "html page link")
check(r.broken_links == [], r.broken_links)

# the common header and the menu are on every page, with links that fit the folder
for rel, up in (("first.html", ""), ("memo/second.html", "../"), ("about.html", ""), ("page.html", "")):
    text = read(rel)
    check("ヘッダーの文" in text and f'<a href="{up}archive.html">記事一覧</a>' in text, rel)
    check(f'<a href="{up}about.html">会社</a>' in text, rel)

# the page for an address without a page: its links start at the top of the site, at any depth
missing = read("404.html")
check('<base href="/blog/">' in missing and "ページが見つかりません" in missing and 'name="robots" content="noindex"' in missing, missing)
check(missing.index("<base") < missing.index("<link") and 'href="about.html"' in missing, "the base is before the links")
check("404.html" not in r.built and "404.html" not in read("feed.xml") + read("archive.html"), "it is not one of the pages")
check("404.html" in read(".site-files").split("\n"), "it is published")

# the lists: newest first, drafts absent, the first paragraph shown
index = read("index.html")
check(index.index("二つ目の記事") < index.index("HTML のページ") < index.index("最初の記事"), "order")
check("下書き" not in index and "最初の段落です。" in index, index)
check("会社について" not in index.split("<main>")[1], "a fixed page is in the list")
check("最初の記事" in read("category/お知らせ.html") and "二つ目の記事" not in read("category/お知らせ.html"),
      "category page")
check(read("archive.html").count("post-title") == 3, "archive")

# the RSS is XML and has absolute links, the newest date as lastBuildDate
feed = ET.fromstring(read("feed.xml").encode("utf-8"))
items = feed.findall("./channel/item")
check(len(items) == 3, len(items))
check(all(i.find("link").text.startswith("https://example.com/blog/") for i in items), "links")
check(items[0].find("link").text == "https://example.com/blog/memo/second.html", items[0].find("link").text)
check("10 Dec 2026" in feed.find("./channel/lastBuildDate").text, "lastBuildDate")


# a second build gives the same bytes
def snapshot():
    got = {}
    for d, _dirs, files in os.walk(out):
        for n in files:
            p = os.path.join(d, n)
            with open(p, "rb") as f:
                got[os.path.relpath(p, out)] = f.read()
    return got


one = snapshot()
site.build(src)
check(one == snapshot(), "the second build differs")
check(not any(b"officepress-site-" in v for v in one.values()), "a temporary path is in the output")

# a page that is removed or turned into a draft leaves the output
os.remove(os.path.join(src, "about.md"))
r2 = site.build(src)
check(not os.path.exists(os.path.join(out, "about.html")) and "about.html" in r2.removed, r2.removed)
check(("page.html", "about.md") in r2.broken_links, r2.broken_links)

# a line break of the text is <br>; code, HTML of the writer and the lines between blocks stay
BR = os.path.join(root, "breaks") if "root" in globals() else os.path.join(os.path.dirname(src), "breaks")
os.makedirs(BR)
with open(os.path.join(BR, "a.adoc"), "w", encoding="utf-8", newline="\n") as f:
    f.write("= A\n\none\nline +\ntwo\n\n. *a* +\nb\n\n----\nx\ny\n----\n\n++++\n<p>raw\n<b>q</b>\nmore</p>\n++++\n")
with open(os.path.join(BR, "m.md"), "w", encoding="utf-8", newline="\n") as f:
    f.write("---\ntitle: M\n---\n\np  \nq\\\nr\n\n<p>raw\ntext</p>\n\n| a |\n|---|\n| x<br>y |\n")
site.build(BR)
a, m = (open(os.path.join(BR, "公開", n), encoding="utf-8").read() for n in ("a.html", "m.html"))
check("<p>one line<br>\ntwo</p>" in a and "<li><strong>a</strong><br>\nb</li>" in a, a)
check(">x\ny</code>" in a and "<p>raw\n<b>q</b>\nmore</p>" in a and a.count("<br>") == 2, a)
check("<p>p<br>\nq<br>\nr</p>" in m and "<p>raw\ntext</p>" in m and "<td>x<br>\ny</td>" in m, m)

# the command
import subprocess
res = subprocess.run([sys.executable, "-m", "officepress", "build", src, "--out",
                      os.path.join(root, "o2")], capture_output=True, text=True)
check(res.returncode == 0 and os.path.isfile(os.path.join(root, "o2", "index.html")), res.stderr)
check(snapshot().get("index.html") == open(os.path.join(root, "o2", "index.html"), "rb").read(), "--out differs")

# ---- a design folder: templates with marks, an article list that repeats, assets copied
root2 = tempfile.mkdtemp(prefix="ow-site-d-")
src2 = os.path.join(root2, "src")
shutil.copytree(src, src2, ignore=shutil.ignore_patterns("公開"))
os.makedirs(os.path.join(src2, "デザイン", "img"))
with open(os.path.join(src2, "デザイン", "img", "logo.png"), "wb") as f:
    f.write(png(4, 4))
with open(os.path.join(src2, "デザイン", "theme.css"), "w", encoding="utf-8") as f:
    f.write("body { color: #123 }\n")
with open(os.path.join(src2, "about.md"), "w", encoding="utf-8") as f:
    f.write("---\ntitle: 会社について\n---\n会社の説明です。\n")
with open(os.path.join(src2, "デザイン", "ページ.html"), "w", encoding="utf-8") as f:
    f.write('<html lang="{言語}"><head><title>{窓の題名}</title><link rel="stylesheet" href="theme.css">'
            '<style>a{color:red}</style></head><body><img src="img/logo.png">'
            '<a href="index.html">{サイトの題名}</a><nav>{メニュー}</nav>'
            '<p>{日付}|{カテゴリー}</p>{本文}<ul>'
            '<li><a href="{記事.リンク}">{記事.題名}</a></li></ul><i>{ない印}</i></body></html>')
with open(os.path.join(src2, "デザイン", "トップ.html"), "w", encoding="utf-8") as f:
    f.write('<body><h1>{サイトの題名}</h1><div class="card"><b>{記事.題名}</b>'
            '<small>{記事.日付}</small></div></body>')
r3 = site.build(src2)
out2 = os.path.join(src2, "公開")


def read2(rel):
    with open(os.path.join(out2, *rel.split("/")), "rb") as f:
        return f.read().decode("utf-8")


check(r3.unknown_marks == ["デザイン/ページ.html: {ない印}"], r3.unknown_marks)
check("{ない印}" in read2("first.html"), "an unknown mark must stay as written")
check(os.path.isfile(os.path.join(out2, "theme.css")) and os.path.isfile(os.path.join(out2, "img", "logo.png")),
      "design files are not copied")
check(not os.path.exists(os.path.join(out2, "デザイン")), "the design folder itself was copied")
top = read2("index.html")
check(top.count('<div class="card">') == 3, top)      # the part around the mark repeats per article
check(top.index("二つ目の記事") < top.index("最初の記事"), "order of the repeated part")
check("{" not in top and "<h1>試験サイト</h1>" in top, top)
page2 = read2("memo/second.html")
check('href="../theme.css"' in page2 and 'src="../img/logo.png"' in page2 and 'href="../index.html"' in page2,
      page2)
check('<a href="../first.html">最初の記事</a>' in page2, page2)
check(page2.count("<li><a") == 3 and 'a{color:red}' in page2, page2)  # css braces are not marks
check('<nav><a href="../index.html">ホーム</a>' in page2 and "2026-12-10" in page2, page2)
check('href="../content.css"' not in page2 and not os.path.exists(os.path.join(out2, "style.css")), "css")
check("<title>二つ目の記事 - 試験サイト</title>" in page2, page2)
one = {}
for d, _dirs, files in os.walk(out2):
    for n in files:
        with open(os.path.join(d, n), "rb") as f:
            one[os.path.relpath(os.path.join(d, n), out2)] = f.read()
site.build(src2)
two = {}
for d, _dirs, files in os.walk(out2):
    for n in files:
        with open(os.path.join(d, n), "rb") as f:
            two[os.path.relpath(os.path.join(d, n), out2)] = f.read()
check(one == two, "builds with a design folder differ")
shutil.rmtree(root2, ignore_errors=True)

# ---- a `書式` folder is found by the pages of sub-folders, and nothing is written into the source
root3 = tempfile.mkdtemp(prefix="ow-site-f-")
src3 = os.path.join(root3, "src")
os.makedirs(os.path.join(src3, "書式"))
os.makedirs(os.path.join(src3, "memo", "deep"))
for rel in ("a.md", "memo/b.md", "memo/deep/c.md"):
    with open(os.path.join(src3, *rel.split("/")), "w", encoding="utf-8", newline="\n") as f:
        f.write("---\ntitle: x\n---\ntext\n")


def names(d):
    return sorted(os.path.relpath(os.path.join(r, n), d).replace(os.sep, "/") for r, ds, fs in os.walk(d) for n in ds + fs)


before = names(src3)
r4 = site.build(src3, os.path.join(root3, "out"))
check(names(src3) == before, set(names(src3)) - set(before))
check({"a.html", "memo/b.html", "memo/deep/c.html"} <= set(r4.built), r4.built)
stage = site._Stage(src3)
check(os.path.isdir(os.path.join(os.path.dirname(stage.path_of("memo/deep/c.md")), "書式")), "書式")
stage.close()
check(names(src3) == before, "removing the temporary folder removed source files")
shutil.rmtree(root3, ignore_errors=True)

# a build writes and removes only in its own folder: no "..", no folder whose name starts the same,
# nothing through a link
root4 = os.path.realpath(tempfile.mkdtemp(prefix="ow-site-w-"))
out4 = os.path.join(root4, "pub")
for d in ("pub", "pub-backup"):
    os.makedirs(os.path.join(root4, d))
for p in ("pub-backup/a.html", "b.html", "pub/old.html"):
    with open(os.path.join(root4, *p.split("/")), "w") as fh:
        fh.write("keep")
with open(os.path.join(out4, site.MANIFEST), "w", encoding="utf-8") as fh:
    fh.write("../pub-backup/a.html\n../b.html\nlink/a.html\nold.html\n")
try:
    os.symlink(os.path.join(root4, "pub-backup"), os.path.join(out4, "link"))
    linked = True
except OSError:          # Windows without the right
    linked = False
rep4 = site.Report()
files4 = {"../b.html": b"x", "/c.html": b"x", "d/../../e.html": b"x", "d/f.html": b"x"}
if linked:
    files4["link/new.html"] = b"x"
site._write(out4, files4, rep4)
with open(os.path.join(root4, "b.html")) as fh:
    check(fh.read() == "keep", "a file outside was written")
check(os.path.isfile(os.path.join(root4, "pub-backup", "a.html")), "a file outside was removed")
check(sorted(os.listdir(os.path.join(root4, "pub-backup"))) == ["a.html"] and not os.path.exists(os.path.join(root4, "e.html")), "outside")
check(list(files4) == ["d/f.html"] and len(rep4.warnings) == (4 if linked else 3) and rep4.removed == ["old.html"], (files4, rep4))
shutil.rmtree(root4, ignore_errors=True)

# 404.html of a site under a path, and a site that has a 404.html of its own
root5 = tempfile.mkdtemp(prefix="ow-404-")
with open(os.path.join(root5, "サイト.toml"), "w", encoding="utf-8", newline="\n") as f:
    f.write('タイトル = "Shop"\nURL = "https://www.example.jp/shop"\n言語 = "en"\n')
site.build(root5)
with open(os.path.join(root5, "公開", "404.html"), encoding="utf-8") as f:
    text = f.read()
check('<base href="/shop/">' in text and "Page not found" in text and '<a href="index.html">Home</a>' in text, text)
with open(os.path.join(root5, "404.md"), "w", encoding="utf-8", newline="\n") as f:
    f.write("---\ntitle: Nothing here\n---\nOurs\n")
r5 = site.build(root5)
with open(os.path.join(root5, "公開", "404.html"), encoding="utf-8") as f:
    check("Ours" in f.read() and "404.html" in r5.built, r5.built)
shutil.rmtree(root5, ignore_errors=True)

shutil.rmtree(root, ignore_errors=True)
print("ok")
