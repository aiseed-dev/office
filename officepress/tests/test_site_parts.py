# Tests of what the build makes from the other pages: the lines for search engines and social sites,
# the site map, the breadcrumbs, the table of contents, the articles before and after, the related
# articles, the Google tag, and the copy of a page. Run by tools/ci-officepress.sh. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_parts.py
import datetime
import json
import os
import re
import shutil
import sys
import tempfile
import xml.dom.minidom
from html.parser import HTMLParser

root = tempfile.mkdtemp(prefix="ow-parts-")
os.environ.update(HOME=root, USERPROFILE=root, GIT_CONFIG_GLOBAL=os.path.join(root, "gitconfig"), GIT_CONFIG_NOSYSTEM="1")

from officepress import _analytics as analytics  # noqa: E402
from officepress import _design as design  # noqa: E402
from officepress import _parts as made  # noqa: E402
from officepress import _plugins as plugins  # noqa: E402
from officepress import _related as related  # noqa: E402
from officepress import _sitecontent as content  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import _toc as toc  # noqa: E402
from officepress import site  # noqa: E402

NOW = datetime.datetime(2026, 12, 27, 9, 0)


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def write(folder, files):
    for rel, text in files.items():
        p = os.path.join(folder, *rel.split("/"))
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(text if isinstance(text, bytes) else text.encode("utf-8"))


def read(folder, rel):
    with open(os.path.join(folder, *rel.split("/")), encoding="utf-8") as f:
        return f.read()


def build(folder, name="out", **kw):
    out = os.path.join(root, name)
    shutil.rmtree(out, ignore_errors=True)
    r = site.build(folder, out, NOW, **kw)
    said = [w for w in r.warnings if not w.startswith("URL is not set")]
    check(not said and not r.broken_links, (said, r.broken_links))
    return out


def tag_of(html, name):
    m = re.search(rf'<meta (?:property|name)="{re.escape(name)}" content="([^"]*)">', html)
    return m.group(1) if m else None


SETTINGS = 'タイトル = "見本 & 店"\nURL = "https://example.jp/shop/"\n'
S = os.path.join(root, "site")
write(S, {
    "サイト.toml": SETTINGS,
    "画像/a.png": b"PNG-A", "画像/b.svg": "<svg/>", "画像/site.png": b"PNG-S",
    "記事/2026/2026-12-01-one.md": "---\ntitle: 一つ目 <1>\ndate: 2026-12-01\ncategory: [お知らせ]\ntags: [a, b]\n"
                                   "summary: 短い \"説明\"\nimage: ../../画像/a.png\n---\n本文の最初の段落。\n\n## 見出し\n\n文\n\n### 小さい **見出し**\n\n## 見出し\n\n[下](#見出し)\n",
    "記事/2026/2026-12-02-two.md": "---\ntitle: 二つ目\ndate: 2026-12-02\ncategory: [お知らせ]\ntags: [a]\n---\n二つ目の文。\n\n![絵](../../画像/b.svg)\n",
    "記事/2026/2026-12-03-three.md": "---\ntitle: 三つ目\ndate: 2026-12-03\ncategory: [お知らせ]\ntags: [a, b]\nimage: 画像/a.png\n---\n三つ目。\n",
    "記事/2026/2026-12-04-four.md": "---\ntitle: 四つ目\ndate: 2026-12-04\ncategory: [別]\n---\n四つ目。\n",
    "会社.md": "---\ntitle: 会社案内\n---\n会社。\n", "会社/沿革.md": "---\ntitle: 沿革\n---\n歴史。\n",
    "文書.adoc": "= 文書\n:toc:\n:description: 文書の説明\n\n前\n\n== 章\n\n文\n\n=== 節\n\n文\n",
})
before = {p: read(S, p) for p in ("記事/2026/2026-12-01-one.md", "文書.adoc")}

# ---- off: no plugin puts anything into the page
out = build(S)
one = read(out, "記事/2026/2026-12-01-one.html")
check('class="toc"' not in one and 'class="related"' not in one and "googletagmanager" not in one, "the plugins are off")

# ---- search engines and social sites
base = "https://example.jp/shop/"
where = base + "%E8%A8%98%E4%BA%8B/2026/2026-12-01-one.html"
check(f'<link rel="canonical" href="{where}">' in one and tag_of(one, "og:url") == where, one[:1500])
check(tag_of(one, "og:type") == "article" and tag_of(one, "og:title") == "一つ目 &lt;1&gt;" and tag_of(one, "og:site_name") == "見本 &amp; 店", one[:1500])
check(tag_of(one, "og:description") == '短い &quot;説明&quot;' == tag_of(one, "description"), tag_of(one, "og:description"))
check(tag_of(one, "og:image") == base + "%E7%94%BB%E5%83%8F/a.png" and tag_of(one, "twitter:card") == "summary_large_image", tag_of(one, "og:image"))
check(tag_of(one, "article:published_time") == "2026-12-01T00:00:00+09:00" and tag_of(one, "og:locale") == "ja_JP", tag_of(one, "article:published_time"))
two, three, top = read(out, "記事/2026/2026-12-02-two.html"), read(out, "記事/2026/2026-12-03-three.html"), read(out, "index.html")
check(tag_of(two, "og:image") is None and tag_of(two, "twitter:card") == "summary", "social sites do not show an svg")
check(tag_of(three, "og:image") == tag_of(one, "og:image") and os.path.isfile(os.path.join(out, "画像", "a.png")), "a path from the top of the site")
check(tag_of(top, "og:type") == "website" and tag_of(top, "og:url") == base, "the front page")
check("短い" in top and "本文の最初の段落" not in top, "the summary is in the lists")
check(tag_of(read(out, "文書.html"), "og:description") == "文書の説明", "the description of an AsciiDoc page")
gone = read(out, "404.html")
check("canonical" not in gone and "og:" not in gone, "the page for a missing address is no page of the site")

sm = read(out, "sitemap.xml")
found = [n.firstChild.data for n in xml.dom.minidom.parseString(sm).getElementsByTagName("loc")]
check(base in found and where in found and not any("404" in u or "index.html" in u for u in found) and len(set(found)) == len(found), found)
check(not os.path.exists(os.path.join(out, "robots.txt")), "robots.txt is read at the top of a host only")

# Cloudflare Pages shows a page without .html, and a site at the top of its host has a robots.txt
write(S, {"サイト.toml": SETTINGS.replace("shop/", "") + '公開先 = "cloudflare"\nSNSの画像 = "画像/site.png"\n'})
out = build(S)
check(tag_of(read(out, "記事/2026/2026-12-01-one.html"), "og:url") == "https://example.jp/%E8%A8%98%E4%BA%8B/2026/2026-12-01-one", "without .html")
check(".html" not in read(out, "sitemap.xml") and "Sitemap: https://example.jp/sitemap.xml" in read(out, "robots.txt"), read(out, "robots.txt"))
check(tag_of(read(out, "index.html"), "og:image") == "https://example.jp/%E7%94%BB%E5%83%8F/site.png" and os.path.isfile(os.path.join(out, "画像", "site.png")), "the picture of the site")
write(S, {"デザイン/robots.txt": "User-agent: x\n"})
check(read(build(S), "robots.txt") == "User-agent: x\n", "the site's own robots.txt stays")
shutil.rmtree(os.path.join(S, "デザイン"))
write(S, {"サイト.toml": SETTINGS + "検索エンジンに載せる = false\n"})
out = build(S)
check(not os.path.exists(os.path.join(out, "sitemap.xml")) and "Disallow: /" in read(out, "robots.txt"), "not for search engines")
write(S, {"サイト.toml": 'タイトル = "見本"\n'})
out = build(S)
check("og:" not in read(out, "index.html") and "canonical" not in read(out, "index.html") and not os.path.exists(os.path.join(out, "sitemap.xml")), "no address")
write(S, {"サイト.toml": SETTINGS + 'SNSの画像 = "画像/none.png"\n'})
check(any("SNSの画像" in w for w in site.build(S, os.path.join(root, "x"), NOW).warnings), "a picture that is not there")
write(S, {"サイト.toml": SETTINGS})

# ---- the breadcrumbs, for readers and for search engines


def crumbs(html):
    m = re.search(r'<nav class="breadcrumb".*?</nav>', html, re.S)
    return made.plain(m.group(0)) if m else ""


out = build(S)
check(crumbs(one) == "ホーム › お知らせ › 一つ目 <1>" and crumbs(top) == "", crumbs(one))
check(crumbs(read(out, "会社/沿革.html")) == "ホーム › 会社案内 › 沿革" and 'href="../会社.html"' in read(out, "会社/沿革.html").replace("%E4%BC%9A%E7%A4%BE", "会社"), "under the page of its folder")
check(crumbs(read(out, "category/お知らせ.html")) == "ホーム › 記事一覧 › お知らせ" and crumbs(read(out, "archive.html")) == "ホーム › 記事一覧", crumbs(read(out, "category/お知らせ.html")))
data = json.loads(re.search(r'<script type="application/ld\+json">(.*?)</script>', one, re.S).group(1))
check([i["name"] for i in data["itemListElement"]] == ["ホーム", "お知らせ", "一つ目 <1>"] and data["itemListElement"][2]["item"] == where, data)

# ---- the headings and the table of contents
check(re.findall(r'<h[2-6] id="([^"]*)"', one) == ["見出し", "小さい-見出し", "見出し-1"], re.findall(r"<h[2-6][^>]*>", one))
doc = read(out, "文書.html")
check(doc.count('class="toc"') == 1 and doc.index("前</p>") < doc.index('class="toc"') < doc.index("<h2"), "`:toc:` of AsciiDoc needs no plugin")
plugins.set_plugin(S, "toc", True)
out = build(S)
one = read(out, "記事/2026/2026-12-01-one.html")
nav = re.search(r'<nav class="toc".*?</nav>', one, re.S).group(0)
check(re.findall(r'href="#([^"]*)">([^<]*)<', nav) == [("見出し", "見出し"), ("小さい-見出し", "小さい 見出し"), ("見出し-1", "見出し")], nav)
check('class="toc"' not in two and 'class="toc"' not in read(out, "会社.html"), "too few headings")
c = toc.load(S)
c.least = 4
toc.save(S, c)
check('class="toc"' not in read(build(S), "記事/2026/2026-12-01-one.html"), "fewer than the number")
c.least, c.articles = 1, False
toc.save(S, c)
check('class="toc"' not in read(build(S), "記事/2026/2026-12-01-one.html"), "not for articles")
write(S, {"記事/2026/2026-12-01-one.md": before["記事/2026/2026-12-01-one.md"].replace("---\n本文", "toc: true\n---\n本文"),
          "文書.adoc": before["文書.adoc"].replace(":toc:", ":toc: false")})
out = build(S)
check('class="toc"' in read(out, "記事/2026/2026-12-01-one.html") and 'class="toc"' not in read(out, "文書.html"), "what the page says comes first")
write(S, before)


class Balance(HTMLParser):
    def __init__(self):
        super().__init__()
        self.open, self.bad = [], []

    def handle_starttag(self, tag, attrs):
        self.open.append(tag)

    def handle_endtag(self, tag):
        self.bad += [] if self.open and self.open.pop() == tag else [tag]


for levels in ([2, 4, 4, 3, 2], [4, 3, 2, 2, 3], [2, 3, 4, 5, 6, 2], [3]):
    b = Balance()
    b.feed(made.contents([(n, f"h{i}", f"見出し{i}") for i, n in enumerate(levels)], "目次"))
    check(not b.open and not b.bad, (levels, b.open, b.bad))
check(made.contents([], "目次") == "", "no headings, no table")

# ---- the articles before and after, and the related articles
check("前の記事" not in one and "次の記事: 二つ目" in one, "the first article")
check("前の記事: 一つ目" in two and "次の記事: 三つ目" in two, "between")
check('class="post-nav"' not in read(out, "会社.html"), "a fixed page has none")
plugins.set_plugin(S, "related", True)
out = build(S)
m = re.search(r'<section class="related">.*?</section>', read(out, "記事/2026/2026-12-01-one.html"), re.S).group(0)
check(re.findall(r">([^<]*)</a>", m) == ["三つ目", "二つ目"], "the one with more of the same tags is first")
check('class="related"' not in read(out, "記事/2026/2026-12-04-four.html") and 'class="related"' not in read(out, "会社.html"), "nothing in common")
related.save(S, related.Related(True, 1))
check(re.search(r'<section class="related">.*?</section>', read(build(S), "記事/2026/2026-12-01-one.html"), re.S).group(0).count("<li>") == 1, "the number")

# ---- the Google tag
check(plugins.set_plugin(S, "analytics", True) is None and analytics.notes(S), "a word when there is no ID")
check("googletagmanager" not in read(build(S), "index.html"), "no ID, no tag")
for bad in ("UA-1234-5", 'G-1"><script>', "G-あいうえお"):
    try:
        analytics.save(S, analytics.Analytics(True, bad))
        check(False, bad)
    except ops.SiteError:
        pass
analytics.save(S, analytics.Analytics(True, " g-test123456 "))
check(analytics.load(S) == analytics.Analytics(True, "G-TEST123456") and not analytics.notes(S), analytics.load(S))
out = build(S)
for rel in ("index.html", "archive.html", "404.html", "記事/2026/2026-12-01-one.html", "会社/沿革.html"):
    h = read(out, rel)
    check(h.count("gtag/js?id=G-TEST123456") == 1 and h.count("gtag('config', \"G-TEST123456\")") == 1, rel)
    check(rel == "404.html" or re.search(r"<head>\s*<script async src=\"https://www\.googletagmanager\.com/", h), "right after <head>: " + rel)
r = ops.preview(S, None, os.path.join(root, "preview"), NOW)
check("googletagmanager" not in read(r["out"], "index.html"), "a preview is not counted")
write(S, {"プラグイン/Googleアナリティクス.toml": '使う = true\n測定ID = "x\\"><script>"\n'})
check("googletagmanager" not in read(build(S), "index.html") and analytics.notes(S), "an ID that cannot be read is not written")
analytics.save(S, analytics.Analytics(True, "G-TEST123456"))

# ---- the base designs have the places of all of these; a design without them still gets them
for name in design.BASES:
    design.use_design(S, name, True) if os.path.isdir(os.path.join(S, "デザイン")) else design.use_design(S, name)
    toc.save(S, toc.Toc(True, 3))
    out = build(S, name)
    h = read(out, "記事/2026/2026-12-01-one.html")
    for part in ('class="breadcrumb"', 'class="toc"', 'class="related"', 'class="post-nav"', 'class="featured"', "gtag/js?id=", 'property="og:title"'):
        check(h.count(part) == 1, (name, part, h.count(part)))
    check("{" not in re.sub(r"<(script|style).*?</\1>", "", h, flags=re.S), "no mark is left")
    check('src="../../%E7%94%BB%E5%83%8F/a.png"' in h, "the featured picture")
page = os.path.join(S, "デザイン", "ページ.html")
write(S, {"デザイン/ページ.html": '<!DOCTYPE html>\n<html><head><title>{題名}</title><meta property="og:title" content="mine">'
                                '<script async src="https://www.googletagmanager.com/gtag/js?id=G-OWN"></script></head><body>{本文}</body></html>\n'})
h = read(build(S), "記事/2026/2026-12-01-one.html")
check(h.count('class="toc"') == 1 and h.count('class="related"') == 1, "an older design gets the table and the related articles")
check(h.count("og:title") == 1 and "canonical" in h and h.count("gtag/js") == 1, "what the design writes is not written twice")
shutil.rmtree(os.path.join(S, "デザイン"))

# ---- a copy of a page
check([i["used_by"] for i in content.list_images(S) if i["path"] == "画像/a.png"] == [["記事/2026/2026-12-01-one.md", "記事/2026/2026-12-03-three.md"]], content.list_images(S))
day = datetime.datetime(2027, 1, 5)
a = content.duplicate_page(S, "記事/2026/2026-12-01-one.md", day)
check((a.path, a.title, a.draft, a.date, a.tags, a.summary) ==
      ("記事/2027/2027-01-05-一つ目-1.md", "一つ目 <1>", True, day, ["a", "b"], '短い "説明"'), a)
check(read(S, a.path).split("---\n", 2)[2] == before["記事/2026/2026-12-01-one.md"].split("---\n", 2)[2], "the text is the same")
check(read(S, "記事/2026/2026-12-01-one.md") == before["記事/2026/2026-12-01-one.md"], "the first page is not changed")
b = content.duplicate_page(S, "記事/2026/2026-12-01-one.md", day)
check(b.path == "記事/2027/2027-01-05-一つ目-1-2.md", b.path)
write(S, {"記事/2026/2026-12-05-five.md": "---\ntitle: five\ndate: 2026-12-05\n---\n[one](2026-12-01-one.md)\n"})
check(content.duplicate_page(S, "記事/2026/2026-12-05-five.md", day).path == "記事/2026/2027-01-05-five.md", "a link that would break keeps it beside the first page")
names = [content.duplicate_page(S, "会社.md").path, content.duplicate_page(S, "会社.md").path, content.duplicate_page(S, "会社-2.md").path]
check(names == ["会社-2.md", "会社-3.md", "会社-4.md"] and ops._read_info(S, "会社-2.md").draft, names)
write(S, {"記事/2026/2026-12-06-six.adoc": "= 六\n:date: 2026-12-06\n:draft: false\n\n文\n",
          "記事/2026/2026-12-07-seven.html": '<html><head><title>七</title><meta name="date" content="2026-12-07"></head><body><p>文</p></body></html>\n'})
for rel in ("記事/2026/2026-12-06-six.adoc", "記事/2026/2026-12-07-seven.html"):
    c = content.duplicate_page(S, rel, day)
    check(c.draft and c.date == day and c.path.startswith("記事/2027/2027-01-05-"), c)
build(S)

# ---- the summary and the featured picture in the head of an article
art = ops.set_article_meta(S, "記事/2026/2026-12-04-four.md", summary="概要: 一行\n二行", image="../../画像/a.png")
check((art.summary, art.image) == ("概要: 一行 二行", "../../画像/a.png"), art)
check(content.image_file(S, art.path, art.image) == os.path.join(S, "画像", "a.png"), "the file of the picture")
sizes = {b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x03\x84\0\0\x01\xf4": (900, 500), b"GIF89a\x20\x03\x58\x02": (800, 600), b"text": (0, 0), b"\xff\xd8\xff": (0, 0),
         b"\xff\xd8\xff\xe0\0\x04ab\xff\xc0\0\x11\x08\x01\xf4\x03\x84": (900, 500),
         b"RIFF\0\0\0\0WEBPVP8X" + bytes(8) + b"\x83\x03\0\xf3\x01\0": (900, 500)}
check(all(content.picture_size(d) == size for d, size in sizes.items()), [content.picture_size(d) for d in sizes])
art = ops.set_article_meta(S, art.path, summary="", image="")
check((art.summary, art.image) == ("", "") and read(S, art.path) == "---\ntitle: 四つ目\ndate: 2026-12-04\ncategory: [別]\n---\n四つ目。\n", read(S, art.path))

# ---------------------------------------------------------------- the pictures in the body

P = os.path.join(root, "pictures")
png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x03\x20\0\0\x01\x90\x08\x02\0\0\0"
size = ' width="800" height="400" style="height:auto"'
write(P, {"画像/a.png": png, "画像/b c.png": png, "画像/s.svg": '<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>',
          "記事/a.md": "---\ntitle: a\ndate: 2026-12-01\n---\n行 ![小さい](../画像/b%20c.png) の中\n\n![地図 *の* \"図\"](../画像/a.png \"題\")\n\n![](../画像/a.png)\n\n"
                       "[![押す](../画像/a.png)](https://example.com)\n\n![印](../画像/s.svg)\n\n![外](https://example.com/x.png)\n\n| 表 |\n|---|\n| ![中](../画像/a.png) |\n\n"
                       "`image:../画像/a.png[字]` と image:x.png[字]\n\n```\n![符号](../画像/a.png)\n```\n\n![最後](../画像/a.png)\n",
          "記事/b.adoc": "= b\n:date: 2026-12-02\n\n行 image:../画像/a.png[小さい] の中\n\nimage::../画像/a.png[地図,300]\n\nimage::../画像/a.png[width=200,alt=\"図, 2\"]\n\nimage::../画像/s.svg[]\n"})
out = build(P)
h = read(out, "記事/a.html")
for want in (f'<p>行 <img src="../画像/b%20c.png" alt="小さい"{size}> の中</p>', f'<p><img src="../画像/a.png" alt="地図 の &quot;図&quot;"{size}></p>',
             f'<p><img src="../画像/a.png" alt=""{size}></p>', f'<a href="https://example.com"><img src="../画像/a.png" alt="押す"{size}></a>',
             '<p><img src="../画像/s.svg" alt="印"></p>', '<p><img src="https://example.com/x.png" alt="外"></p>', f'<td><img src="../画像/a.png" alt="中"{size}></td>',
             "<code>image:../画像/a.png[字]</code> と image:x.png[字]", "![符号](../画像/a.png)", f'<p><img src="../画像/a.png" alt="最後"{size}></p>'):
    check(want in h, (want, h))
h = read(out, "記事/b.html")
for want in (f'行 <img src="../画像/a.png" alt="小さい"{size}> の中', f'<img src="../画像/a.png" alt="地図"{size}>', f'<img src="../画像/a.png" alt="図, 2"{size}>', '<p><img src="../画像/s.svg" alt=""></p>'):
    check(want in h, (want, h))
check("mm;" not in h and "[図" not in h, h)
check(os.path.isfile(os.path.join(out, "画像", "b c.png")), "a picture inside a line is published")

shutil.rmtree(root, ignore_errors=True)
print("site parts: ok")
