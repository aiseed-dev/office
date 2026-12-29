# Tests of the lists of folders, the languages of a site, the patterns, the files that are published as
# they are, and the blocks of AsciiDoc that the engine leaves out.
# Run by tools/ci-officepress.sh. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_sections.py
import os
import re
import shutil
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-sections-")
os.environ.update(HOME=root, USERPROFILE=root, GIT_CONFIG_GLOBAL=os.path.join(root, "gitconfig"), GIT_CONFIG_NOSYSTEM="1")

from officepress import _adoc as adoc  # noqa: E402
from officepress import _design as design  # noqa: E402
from officepress import _menus as menus  # noqa: E402
from officepress import _sitecontent as content  # noqa: E402
from officepress import site  # noqa: E402

S = os.path.join(root, "s")


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def put(rel, text):
    path = os.path.join(S, *rel.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(text if isinstance(text, bytes) else text.encode("utf-8"))


def source(rel):
    with open(os.path.join(S, *rel.split("/")), "rb") as f:
        return f.read().decode("utf-8")


def out(rel):
    return source("公開/" + rel)


def order(html, *words):
    places = [html.find(w) for w in words]
    return -1 not in places and places == sorted(places)


SETTINGS = '''タイトル = "扉"
説明 = "扉の話"
URL = "https://www.example.jp/"
公開先 = "cloudflare"

[一覧.guide]
タイトル = "解説"
説明 = "順に説明します。"
並べ方 = "順番"

[一覧.blog]
タイトル = "ブログ"
'''
ENGLISH = '''
[一覧."en/guide"]
タイトル = "Guide"
並べ方 = "順番"

[言語.en]
タイトル = "Door"
日付の書式 = "%d/%m/%Y"

[言語.en.メニュー]
"Home" = "en/index.html"
"Guide" = "en/guide/index.html"
'''


def article(title, date, order="", body="本文です。"):
    return f"---\ntitle: {title}\ndate: {date}\n" + (f"order: {order}\n" if order else "") + f"category: [規格]\n---\n{body}\n"


# -- the list of a folder

put("サイト.toml", SETTINGS)
put("guide/first/index.md", article("一つ目", "2026-01-05", "1", "[二つ目へ](../second.md)と[一覧へ](../index.html)と[全部](../../archive.html)。"))
put("guide/second.md", article("二つ目", "2026-03-05", "2"))
put("guide/third.md", article("三つ目", "2026-02-05", "3"))
put("blog/old.md", article("前の話", "2026-01-01"))
put("blog/new.md", article("今の話", "2026-04-01"))
put("記事/news.md", article("お知らせ", "2026-05-01"))
r = site.build(S)
check(not r.warnings and not r.broken_links, (r.warnings, r.broken_links))
guide, blog = out("guide/index.html"), out("blog/index.html")
check(order(guide, "<h1>解説", "<p>順に説明します。", "一つ目", "二つ目", "三つ目") and "今の話" not in guide, "the order of the numbers")
check(order(blog, "今の話", "前の話") and "一つ目" not in blog, "the newest first")
check('href="../guide/index.html"' in blog, "the list is in the menu")
page = out("guide/second.html")
around = page[page.index('class="post-nav"'):]
check(order(around, "一つ目", "三つ目") and "お知らせ" not in around, "before and after are those of the list")
crumbs = page[page.index('class="breadcrumb"'):]
check(order(crumbs[:crumbs.index("</nav>")], "index.html", "解説", "二つ目"), "the way to the page")
check("https://www.example.jp/guide/</loc>" in out("sitemap.xml"), out("sitemap.xml"))
check("languages" not in re.sub(r"<style.*?</style>", "", page, flags=re.S), "one language: no links to others")
check({"label": "解説", "link": "guide/index.html"} in menus.menu_choices(S)["pages"], "the choices of the menu screen")
put("guide/index.md", "---\ntitle: 自分で書いた一覧\n---\n本文\n")
r = site.build(S)
check(any("guide/index.html comes from a page" in w for w in r.warnings) and "自分で書いた一覧" in out("guide/index.html"), r.warnings)
os.remove(os.path.join(S, "guide", "index.md"))
put("サイト.toml", SETTINGS + '\n[一覧.none]\n[一覧."../x"]\n[一覧.guide2]\n並べ方 = "名前"\n色 = "赤"\n')
said = "\n".join(site.build(S).warnings)
check(all(w in said for w in ("一覧.none: there is no page", "一覧.../x: this folder cannot", "並べ方 '名前'", "unknown key 色")), said)

# -- two languages

put("サイト.toml", SETTINGS + ENGLISH)
put("about.md", "---\ntitle: 会社案内\n---\n本文\n")
put("en/guide/first/index.md", article("First", "2026-01-05", "1", "[Second](../second.md)"))
put("en/guide/second.md", article("Second", "2026-03-05", "2"))
r = site.build(S)
check(not r.warnings and not r.broken_links, (r.warnings, r.broken_links))
ja, en = out("guide/second.html"), out("en/guide/second.html")
check('<html lang="ja"' in ja and '<html lang="en"' in en, "the language of the page")
check('hreflang="en" href="https://www.example.jp/en/guide/second"' in ja and 'hreflang="ja" href="https://www.example.jp/guide/second"' in en
      and 'hreflang="x-default" href="https://www.example.jp/guide/second"' in en, "the versions for search engines")
check('<a href="../en/guide/second.html" lang="en" hreflang="en">English</a>' in ja and '<a href="../../guide/second.html" lang="ja" hreflang="ja">日本語</a>' in en, "the links")
check('<a href="en/index.html" lang="en"' in out("about.html") and 'hreflang="en" href=' not in out("about.html").split("<body")[0], "no English page: its front page, and nothing for search engines")
check("05/03/2026" in en and "Door" in en and "2026-03-05" in ja, "the words of the language")
check("二つ目" not in out("en/index.html") + out("en/archive.html") + out("en/feed.xml") and "Second" in out("en/feed.xml"), "the English lists")
check(not re.search("First|Second", out("index.html") + out("archive.html") + out("feed.xml") + out("guide/index.html")), "the Japanese lists")
check(order(out("en/guide/index.html"), "First", "Second") and 'lang="en"' in out("en/404.html"), "the list and the 404 page")
check("404" not in out("sitemap.xml") and "en/404.html" not in r.built, "404.html is not a page")
for name in ("blog", "company", "docs"):
    if os.path.isdir(os.path.join(S, "デザイン")):
        shutil.rmtree(os.path.join(S, "デザイン"))
    design.use_design(S, name)
    r = site.build(S)
    text = re.sub(r"<(style|script|head).*?</\1>|<[^>]+>|日本語", " ", "".join(out("en/" + n) for n in ("index.html", "archive.html", "guide/index.html", "guide/second.html", "category/規格.html")), flags=re.S)
    check(set(re.findall("[ぁ-んァ-ヶー一-龥]+", text)) <= {"本文です", "規格"} and "新着記事" not in out("en/index.html"), (name, set(re.findall("[ぁ-んァ-ヶー一-龥]+", text))))
    check(name == "company" or "カテゴリー</h2>" in out("guide/second.html"), "the Japanese pages keep theirs")
    check(not r.warnings and 'class="languages"' in out("en/guide/second.html") and re.search(r'<a class="(site-name|brand|side-name)" href="../index.html">Door</a>', out("en/guide/second.html")), (name, r.warnings))
put("デザイン/ページ.html", source("デザイン/ページ.html").replace("{本文}", "<p>\n電話</p><b>電話番号</b>{本文}"))
put("サイト.toml", SETTINGS + ENGLISH + '\n[言語.en.文言]\n"電話" = "Call <us>"\n"カテゴリー" = "Topics"\n')
r = site.build(S)
page = out("en/guide/second.html")
check(not r.warnings and "<p>\nCall &lt;us&gt;</p><b>電話番号</b>" in page and "Topics</h2>" in page and "\n電話</p>" in out("guide/second.html"), (r.warnings, page))
put("サイト.toml", SETTINGS + ENGLISH)
for n in os.listdir(os.path.join(S, "デザイン")):
    if n.endswith(".html"):
        put("デザイン/" + n, source("デザイン/" + n).replace("{言語の切り替え}", ""))
check(any("has no place for the links" in w for w in site.build(S).warnings), "a design without the links")
shutil.rmtree(os.path.join(S, "デザイン"))
put("サイト.toml", SETTINGS + ENGLISH + '\n[言語.fr]\n[言語.ja]\n[言語."日本"]\n')
said = "\n".join(site.build(S).warnings)
check(all(w in said for w in ("言語.fr: there is no page", "言語.ja: this is the language", "is not a language code")), said)
put("サイト.toml", SETTINGS + ENGLISH)

# -- a page in the other language

put("画像/a.png", b"\x89PNG")
put("guide/third.md", article("三つ目", "2026-02-05", "3", "[二](second.md)と[新](../blog/new.md#x)と![絵](../画像/a.png)と`[新](../blog/new.md)`と[外](https://example.com/a.md)と[全部](../archive.html)"))
check(content.translations(S, "guide/third.md") == {"en": ""} and content.translations(S, "en/guide/second.md") == {"ja": "guide/second.md"}, "the versions")
a = content.add_translation(S, "guide/third.md", "en")
text = source("en/guide/third.md")
check(a.path == "en/guide/third.md" and a.draft and a.title == "三つ目", a)
check("[二](second.md)と[新](../../blog/new.md#x)と![絵](../../画像/a.png)と`[新](../blog/new.md)`と[外](https://example.com/a.md)と[全部](../archive.html)" in text and out("en/archive.html"), text)
put("en/guide/third.md", text.replace("三つ目", "Third"))
check(content.add_translation(S, "guide/third.md", "en").title == "Third", "a page that is there is not changed")
for path, code, words in (("guide/third.md", "fr", "no language fr"), ("guide/third.md", "ja", "already"), ("guide/none.md", "en", "no such page")):
    try:
        content.add_translation(S, path, code)
        check(False, words)
    except site.SiteError as e:
        check(words in str(e), e)
put("en/only.adoc", "= Only\n:date: 2026-06-01\n\nimage::../画像/a.png[]\n")
check(content.add_translation(S, "en/only.adoc", "ja").path == "only.adoc" and "image::画像/a.png[]" in source("only.adoc")
      and ":draft: true" in source("only.adoc"), source("only.adoc"))
os.remove(os.path.join(S, "only.adoc"))

# -- files that are published as they are

put("静的ファイル/js/a.js", "let a = 1 < 2;\n")
put("静的ファイル/tool/index.html", "<p>道具</p>")
put("静的ファイル/_headers", "/*\n")
put("静的ファイル/.well-known/x.txt", "x")
put("静的ファイル/.env", "SECRET=1")
put("静的ファイル/sub/.git/config", "x")
put("静的ファイル/about.html", "<p>別</p>")
with open(os.path.join(root, "outside.txt"), "w") as f:
    f.write("outside")
try:
    os.symlink(os.path.join(root, "outside.txt"), os.path.join(S, "静的ファイル", "leak.txt"))
except OSError:          # Windows without the right to make links
    pass
put("blog/new.md", article("今の話", "2026-04-01", body="[道具](../tool/index.html)と[道具](../tool/)と[無い](../tool/none.html)"))
r = site.build(S)
check(out("js/a.js") == "let a = 1 < 2;\n" and out("tool/index.html") == "<p>道具</p>" and out("_headers") and out(".well-known/x.txt") == "x", "as they are")
there = {os.path.relpath(os.path.join(d, n), os.path.join(S, "公開")).replace(os.sep, "/") for d, _s, ns in os.walk(os.path.join(S, "公開")) for n in ns}
check(not {".env", "sub/.git/config", "leak.txt"} & there, sorted(there))
check(len(r.broken_links) == 1 and "none.html" in str(r.broken_links), r.broken_links)
check(any("静的ファイル/about.html replaces" in w for w in r.warnings) and out("about.html") == "<p>別</p>", r.warnings)
shutil.rmtree(os.path.join(S, "静的ファイル"))
put("blog/new.md", article("今の話", "2026-04-01"))

# -- patterns

put("パターン/流れ.html", '<figure class="zu"><img src="画像/a.png" alt=""><a href="guide/second.md">次</a></figure>\n')
put("guide/third.md", article("三つ目", "2026-02-05", "3", "前\n\n【パターン 流れ】\n\n後\n\n【パターン 無い】\n\n```\n【パターン 流れ】\n```"))
r = site.build(S)
page = out("guide/third.html")
check(page.count('<figure class="zu"><img src="../%E7%94%BB%E5%83%8F/a.png" alt=""><a href="second.html">次</a></figure>') == 1, page)
check("【パターン 無い】" in page and any("パターン「無い」がありません" in w for w in r.warnings) and page.count("【パターン 流れ】") == 1, r.warnings)
check(not any("パターン/" in b for b in r.built), r.built)
put("guide/third.md", article("三つ目", "2026-02-05", "3", "【パターン ../outside】\n\n【パターン ../../outside】\n"))
for place in (S, root):
    with open(os.path.join(place, "outside.html"), "w") as f:
        f.write("<figure>x</figure>")
check("<figure" not in (site.build(S) and out("guide/third.html")), "a name does not leave the folder")

# -- AsciiDoc: roles, videos, diagrams

put("guide/third.adoc", """= 三つ目
:date: 2026-02-05

[.box.wide]
--
一つ目の段落

* 項目
--

[.lead]
大事な文です。

.説明
video::../movie/a.mp4[poster=../画像/a.png,opts="loop,muted"]

video::abc-123[youtube,start=10]

[source,mermaid]
----
graph TD; A-->B
----

----
[.box]
video::x.mp4[]
----
""")
os.remove(os.path.join(S, "guide", "third.md"))
put("movie/a.mp4", b"mp4")
r = site.build(S)
page = out("guide/third.html")
body = page[page.index("一つ目の段落") - 80:]
check(re.search(r'<div class="box wide">\s*<p>一つ目の段落</p>\s*<ul>.*?</ul>\s*</div>', body, re.S), body[:600])
check(re.search(r'<p class="[^"]*\blead\b[^"]*">大事な文です。', page), "the role of a paragraph")
check('<video src="../movie/a.mp4" poster="../画像/a.png"' in page and " loop muted controls" in page and out("movie/a.mp4") == "mp4", "the video")
check("https://www.youtube-nocookie.com/embed/abc-123?rel=0&amp;start=10" in page, "youtube")
check('<pre class="mermaid">graph TD; A--&gt;B</pre>' in page and page.count("video::x.mp4[]") == 1, "the diagram, and code as it is")
check(not r.broken_links, r.broken_links)
plain = "= 題\n\n本文 [.x]#印# です。\n\n====\n例\n====\n"
check(adoc.for_the_engine(plain) == plain, "a page without these is not changed")

shutil.rmtree(root)
print("site sections: ok")
