# Tests of the site build (`officework.site`): a small site in a temporary folder.
# Run by tests/python_smoke.rs. By hand:
#   .venv/bin/python pysheet/test_site.py
import os
import shutil
import struct
import sys
import tempfile
import xml.etree.ElementTree as ET
import zlib

from officework import site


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
check(not any(b"officework-site-" in v for v in one.values()), "a temporary path is in the output")

# a page that is removed or turned into a draft leaves the output
os.remove(os.path.join(src, "about.md"))
r2 = site.build(src)
check(not os.path.exists(os.path.join(out, "about.html")) and "about.html" in r2.removed, r2.removed)
check(("page.html", "about.md") in r2.broken_links, r2.broken_links)

# the command
import subprocess
res = subprocess.run([sys.executable, "-m", "officework.site", "build", src, "--out",
                      os.path.join(root, "o2")], capture_output=True, text=True)
check(res.returncode == 0 and os.path.isfile(os.path.join(root, "o2", "index.html")), res.stderr)
check(snapshot().get("index.html") == open(os.path.join(root, "o2", "index.html"), "rb").read(), "--out differs")

shutil.rmtree(root, ignore_errors=True)
print("ok")
