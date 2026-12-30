# Tests of the base designs, the description for AI, the design check and the preview.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_design.py
import argparse
import inspect
import json
import os
import re
import shutil
import sys
import tempfile

from officepress import _design as design
from officepress import site


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


root = tempfile.mkdtemp(prefix="ow-design-")


def new_site(name):
    d = os.path.join(root, name)
    os.makedirs(d)
    return d


def put(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def get(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def tree(folder):
    out = {}
    for dp, dn, fn in os.walk(folder):
        for n in dn + fn:
            p = os.path.join(dp, n)
            st = os.stat(p)
            out[os.path.relpath(p, folder)] = (st.st_size, st.st_mtime_ns)
    return out


# ---- the list of base designs
infos = design.list_designs()
check([i.name for i in infos] == ["blog", "company", "docs"], infos)
check(all(i.title and i.summary and design.DESIGN_NOTES in i.files and "ページ.html" in i.files for i in infos), infos)

# ---- every base design: copied, checked without a problem, built without a warning
for info in infos:
    s = new_site("use-" + info.name)
    put(os.path.join(s, "my-article.md"), "---\ntitle: 自分の記事\ndate: 2026-01-01\n---\n本文\n")
    before = tree(s)
    files = design.use_design(s, info.name)
    check(sorted(files) == sorted(info.files), (files, info.files))
    for fn in site.DESIGN_FILES.values():
        check(os.path.isfile(os.path.join(s, "デザイン", fn)), fn)
    check(os.path.isfile(os.path.join(s, "デザイン", design.DESIGN_NOTES)), "notes")
    check(os.path.isfile(os.path.join(s, "デザイン", "style.css")), "css")
    # the check and the preview read the folder only
    after_use = tree(s)
    rep = design.check_design(s)
    check(rep.ok, str(rep))
    check(rep.files and not rep.missing and not rep.unknown_marks and not rep.broken_links and not rep.warnings, rep)
    out = os.path.join(root, "prev-" + info.name)
    pv = design.preview_design(s, out)
    check(not pv.warnings and not pv.unknown_marks and not pv.broken_links, pv)
    check(set(pv.pages) >= {"top", "archive", "category", "article", "fixed page"}, pv.pages)
    check(all(os.path.isfile(p) for p in pv.pages.values()), pv.pages)
    check(tree(s) == after_use, "the check or the preview changed the site folder")
    check(not os.path.exists(os.path.join(s, "公開")), "a build output was made in the site folder")
    check("my-article" not in " ".join(pv.built), "the folder's own article was built into the preview")
    check(not os.path.exists(os.path.join(out, design.DESIGN_NOTES)), "the notes were published")
    check(os.path.isfile(os.path.join(out, "style.css")) and os.path.isfile(os.path.join(out, "content.css")), pv.built)
    top = get(pv.top)
    check("{" not in top and "サンプルサイト" in top and "年末年始の営業日について" in top, top[:300])
    page = get(pv.pages["article"])
    check('href="../../style.css"' in page and "<table" in page, "an article in a sub-folder")
    check("年末年始の営業日について" in get(os.path.join(out, "archive.html")), "archive")
    missing = get(os.path.join(out, "404.html"))
    check("ページが見つかりません" in missing and "<base href=" in missing and "{" not in missing.split("<body")[1], missing)
    # the template shows the same pages with the real builder: every kind is its own template
    cat = get(pv.pages["category"])
    check("カテゴリー" in cat, "category page")
    # no network: nothing in the design points to another host (except plain links)
    for fn in os.listdir(os.path.join(s, "デザイン")):
        if fn.endswith((".html", ".css")):
            body = get(os.path.join(s, "デザイン", fn))
            check(not re.search(r"""(src|href)=["']https?://|url\(\s*["']?https?://|@import""", body), fn)
    shutil.rmtree(out)
    # an existing design is not overwritten
    try:
        design.use_design(s, "blog")
        check(False, "use_design overwrote a design folder")
    except design.DesignError as e:
        check("already" in str(e), e)
    check(tree(s) == after_use, "a refused use_design changed the folder")
    check(len(design.use_design(s, info.name, overwrite=True)) == len(files), "overwrite")

# an empty デザイン/ may be filled; an unknown name and a missing folder are errors
s = new_site("empty-design")
os.makedirs(os.path.join(s, "デザイン"))
check(design.use_design(s, "docs"), "empty folder")
for bad in (lambda: design.use_design(s, "nothing", overwrite=True),
            lambda: design.use_design(os.path.join(root, "no-such"), "blog")):
    try:
        bad()
        check(False, "no error")
    except (design.DesignError, NotADirectoryError):
        pass
# files that are not the design's are left alone when the design is put over it
put(os.path.join(s, "デザイン", "logo.svg"), "<svg/>")
design.use_design(s, "company", overwrite=True)
check(os.path.isfile(os.path.join(s, "デザイン", "logo.svg")), "overwrite removed another file")


# ---- the check finds the faults
def broken_site(name, files):
    d = new_site(name)
    design.use_design(d, "blog")
    for rel, text in files.items():
        if text is None:
            os.remove(os.path.join(d, "デザイン", rel))
        else:
            put(os.path.join(d, "デザイン", rel), text)
    return d


page_text = get(os.path.join(root, "use-blog", "デザイン", "ページ.html"))
# an unknown mark and an unknown item of a group
d = broken_site("unknown", {"ページ.html": page_text.replace("{日付}", "{ない印}").replace("{新着.日付}", "{新着.ない項目}")})
r = design.check_design(d)
check(not r.ok and "デザイン/ページ.html: {ない印}" in r.unknown_marks and "デザイン/ページ.html: {新着.ない項目}" in r.unknown_marks,
      r.unknown_marks)
# a missing file
d = broken_site("missing", {"ページ.html": None})
r = design.check_design(d)
check(not r.ok and r.missing == ["デザイン/ページ.html"], r.missing)
d = new_site("no-design")
r = design.check_design(d)
check(not r.ok and not r.exists and r.missing, r)
# a link that goes nowhere: in a template, in a style element, in a css file
d = broken_site("links", {
    "ページ.html": page_text.replace('href="style.css"', 'href="no-such.css"').replace("</head>",
                   '<style>.a { background: url(img/no.png) }</style>\n<link rel="icon" href="logo.png">\n</head>'),
    "style.css": "body { background: url(img/missing.png); }\n@import 'other.css';\n.ok { background: url(data:image/png;base64,AA==) }\n",
})
r = design.check_design(d)
links = {tuple(x) for x in r.broken_links}
check(("ページ.html", "no-such.css") in links and ("ページ.html", "img/no.png") in links
      and ("ページ.html", "logo.png") in links and ("style.css", "img/missing.png") in links
      and ("style.css", "other.css") in links and len(links) == 5, links)
# a file of the design folder that exists, and a page of the site, are not broken
put(os.path.join(d, "デザイン", "logo.png"), "x")
put(os.path.join(d, "デザイン", "style.css"), "body { background: url(logo.png); }\n")
put(os.path.join(d, "about.md"), "---\ntitle: 会社\n---\n本文\n")
put(os.path.join(d, "デザイン", "ページ.html"), page_text.replace("</body>", '<a href="about.md">会社</a><a href="about.html">会社</a>'
    '<img src="logo.png"><a href="https://example.com/x">外</a><a href="#top">上</a><a href="mailto:a@example.com">m</a></body>'))
r = design.check_design(d)
check(not r.broken_links and not r.external, (r.broken_links, r.external))
# what needs the network
d = broken_site("net", {"ページ.html": page_text.replace("</head>",
                '<link rel="stylesheet" href="https://cdn.example.com/a.css">\n'
                '<script src="//cdn.example.com/a.js"></script>\n</head>'),
                "style.css": "@import url(https://fonts.example.com/a.css);\n"})
r = design.check_design(d)
check(not r.ok and {tuple(x) for x in r.external} == {("ページ.html", "https://cdn.example.com/a.css"),
                                                      ("ページ.html", "//cdn.example.com/a.js"),
                                                      ("style.css", "https://fonts.example.com/a.css")}, r.external)
# a repeated mark outside any element that can repeat; two groups in one element; a part that holds the page
d = broken_site("repeat", {"トップ.html": "<body><p>{記事.題名}</p><ul><li>{記事.題名} {カテゴリー一覧.名前}</li></ul>"
                           "<div><main><h1>x</h1><ul><li>{メニュー.ラベル}</li></ul>{本文}</main></div></body>"})
r = design.check_design(d)
check(any("{記事.題名}" in b and "not inside" in b for b in r.bad_repeats), r.bad_repeats)
# the last group of the element wins; the mark of the other group is unknown (the builder says the same)
check(r.unknown_marks == ["デザイン/トップ.html: {記事.題名}"], r.unknown_marks)
check(not r.ok, r)
d = broken_site("huge", {"トップ.html": "<body><div class=\"all\"><header>x</header><p>{記事.題名}</p>{本文}</div></body>"})
r = design.check_design(d)
check(any("whole" in b for b in r.bad_repeats), r.bad_repeats)
# a html file with another name is never used
d = broken_site("unused", {"index.html": "<p>x</p>"})
r = design.check_design(d)
check(any(u.startswith("index.html") for u in r.unused), r.unused)
# marks inside style and script are not marks
d = broken_site("raw", {"ページ.html": page_text.replace("</head>", "<style>a{b}</style><script>var x = {y};</script></head>")})
r = design.check_design(d)
check(r.ok, str(r))

# what a page of another site made into a template gets wrong: a picture and a text that repeat apart, a link in a link,
# a page without its body, a picture in a variable that a style sheet of another folder uses
card = '<div class="card"{0}><div>{{記事.画像}}</div>\n<!-- x --><div><a href="{{記事.リンク}}">{{記事.題名}}</a></div></div>'
d = broken_site("cards", {"トップ.html": card.format("")})
r = design.check_design(d)
check(len(r.bad_repeats) == 1 and "data-item" in r.bad_repeats[0], r.bad_repeats)
d = broken_site("cards-ok", {"トップ.html": "<body>" + card.format(' data-item="{記事.リンク}"') + "</body>"})
check(design.check_design(d).ok, str(design.check_design(d)))
pv = design.preview_design(d)
check(get(pv.top).count('class="card"') == 5 and "{" not in get(pv.top), get(pv.top))
shutil.rmtree(pv.out)
d = broken_site("link-in-link", {"トップ.html": '<ul><li><a href="{記事.リンク}">{記事.カテゴリー}</a></li></ul>', "ページ.html": "<p>x</p>"})
r = design.check_design(d)
check(any("inside a link" in w for w in r.warnings) and sum("there is no" in w for w in r.warnings) == 2, r.warnings)
own = get(os.path.join(root, "use-blog", "デザイン", "style.css"))
d = broken_site("variable", {"style.css": own + ":root { --bg: url(a.png) }\n", "a.png": "x", "css/b.css": "p { background: var(--bg) }\n"})
r = design.check_design(d)
check(len(r.warnings) == 1 and "--bg" in r.warnings[0], r.warnings)
d = broken_site("variable-ok", {"style.css": own + ":root { --bg: url(a.png) }\np { background: var(--bg) }\n", "a.png": "x"})
check(design.check_design(d).ok, str(design.check_design(d)))
# the tag of a script is read as the other tags; what is inside is left alone
d = broken_site("script", {"a.js": "1", "ページ.html": page_text.replace("</head>", '<script src="a.js"></script><script src="{ルート}a.js">var x = {y};</script></head>')})
r = design.check_design(d)
check(r.ok, str(r))
pv = design.preview_design(d)
check('<script src="../../a.js"></script><script src="../../a.js">var x = {y};</script>' in get(pv.pages["article"]), get(pv.pages["article"])[:900])
# the newest articles are the same on every page, and the menu knows the page it is on
check(os.path.basename(pv.pages["category"]) == "お知らせ.html" and "秋の写真" in get(pv.pages["category"]), "the newest articles")
shutil.rmtree(pv.out)
d = broken_site("now", {"ページ.html": '<ul><li class="m {メニュー.現在}">{メニュー.ラベル}</li></ul><ol><li><a href="{メニュー2.リンク}">{メニュー2.ラベル}</a></li></ol>{本文}{本文のCSS}'})
pv = design.preview_design(d)
h = get(os.path.join(pv.out, "会社概要.html"))
check(h.count("m current") == 1 and '<li class="m current">会社概要' in h and h.count("<ol>") == 1 and "<li><a href=" in h, h)
# every mark that holds something has something in the sample
every = "".join(get(os.path.join(pv.out, *b.split("/"))) for b in pv.built if b.endswith(".html"))
shutil.rmtree(pv.out)
pv = design.preview_design(os.path.join(root, "use-blog"))
every = "".join(get(os.path.join(pv.out, *b.split("/"))) for b in pv.built if b.endswith(".html"))
check("tag/書き方.html" in pv.built, pv.built)
for c in ("sub-menu", "toc", "related", "featured", "post-nav", "breadcrumb"):
    check(f'class="{c}"' in every, "the sample has no " + c)
shutil.rmtree(pv.out)

# ---- the description for AI is made from the tables of the code, and the tables are the builder's
txt = design.notes_text("blog")
table_marks = set(re.findall(r"^\| `\{([^}]+)\}` \|", txt, re.M))
expected = set(design.SCALARS) | {f"{g}.{i}" for g, (_w, items) in design.GROUPS.items() for i in items}
check(table_marks == expected, (table_marks ^ expected))
for fn in site.DESIGN_FILES.values():
    check(f"`{fn}`" in txt, fn)
check("## 表示されたページから作る" in txt and "{{" not in txt.split("## 表示されたページから作る")[1] and "`{本文}`" in txt, "the braces")
for tag in site._UNIT_TAGS:
    check(f"`{tag}`" in txt, tag)
check("officepress design-check" in txt and "officepress design-preview" in txt, "commands")
check(set(design.KINDS) == set(site.DESIGN_FILES), "KINDS")
src = inspect.getsource(site._Builder.design_render) + inspect.getsource(site._Builder._article_item) \
    + inspect.getsource(site._Builder.language_items)
keys = {k for k in re.findall(r'"([^"\n]+)":', src) if re.search(r"[^\x00-\x7f]", k)}
tables = set(design.SCALARS) | set(design.GROUPS) | {i for _w, items in design.GROUPS.values() for i in items}
check(keys == tables, ("the builder and the tables differ", keys ^ tables))
# the builder accepts every mark of the tables, in every kind of page, and nothing else
all_marks = "".join(f"<i>{{{n}}}</i>" for n in design.SCALARS)
for g, (_w, items) in design.GROUPS.items():
    all_marks += "<ul><li>" + "".join(f"{{{g}.{i}}}" for i in items) + "</li></ul>"
d = new_site("probe")
put(os.path.join(d, "デザイン", "ページ.html"), "<body>" + all_marks + "</body>")
for fn in ("トップ.html", "カテゴリー.html", "記事一覧.html"):
    put(os.path.join(d, "デザイン", fn), "<body>" + all_marks + "{まだ無い印}</body>")
pv = design.preview_design(d, os.path.join(root, "probe-out"))
check(pv.unknown_marks.count("デザイン/ページ.html: {まだ無い印}") == 0
      and sorted(pv.unknown_marks) == ["デザイン/カテゴリー.html: {まだ無い印}", "デザイン/トップ.html: {まだ無い印}",
                                       "デザイン/記事一覧.html: {まだ無い印}"], pv.unknown_marks)
r = design.check_design(d)
check(sum("{まだ無い印}" in m for m in r.unknown_marks) == 3 and len(r.unknown_marks) == 3, r.unknown_marks)
# what the notes say about the values
top = get(os.path.join(root, "probe-out", "index.html"))
nested = get(pv.pages["article"])
check("サンプルサイト" in top, "site title")
# {ルート} is empty at the top and ../../ two folders down
probe2 = new_site("probe2")
put(os.path.join(probe2, "デザイン", "ページ.html"), "<body>[{ルート}] [{日付}] [{カテゴリー}] [{題名}] [{窓の題名}]</body>")
pv2 = design.preview_design(probe2, os.path.join(root, "probe2-out"))
check("[../../]" in get(pv2.pages["article"]) and "[2026-12-18]" in get(pv2.pages["article"]), get(pv2.pages["article"]))
check("[] []" in get(pv2.pages["fixed page"]), "a fixed page has no date and no categories: " + get(pv2.pages["fixed page"]))
cat2 = get(pv2.pages["category"])
check("[カテゴリー: " in cat2 and re.search(r"\] \[(お知らせ|技術|暮らし)\] \[カテゴリー: ", cat2), cat2)

# the build leaves the notes file out of the output (the change of site.py is in shared.patch)
if hasattr(site, "DESIGN_NOTES"):
    check(site.DESIGN_NOTES == design.DESIGN_NOTES, "the name of the notes file")
    s = new_site("build-notes")
    design.use_design(s, "blog")
    put(os.path.join(s, "a.md"), "---\ntitle: A\ndate: 2026-01-01\n---\nx\n")
    site.build(s)
    check(not os.path.exists(os.path.join(s, "公開", design.DESIGN_NOTES)), "the notes file was published")

# ---- the commands (called without the dispatch of the shared files)
ap = argparse.ArgumentParser()
sub = ap.add_subparsers(dest="cmd", required=True)


def cmd(name, help, folder=True, json_opt=True):
    p = sub.add_parser(name, help=help)
    if folder:
        p.add_argument("folder")
    if json_opt:
        p.add_argument("--json", action="store_true")
    return p


design.add_commands(cmd)
printed = []
emit = lambda obj, js, text=None: printed.append(json.dumps(obj, ensure_ascii=False) if js else text)
check(design.run(ap.parse_args(["design-list", "--json"]), emit) == 0 and "blog" in printed[-1], printed)
s = new_site("cli")
check(design.run(ap.parse_args(["design-use", s, "company"]), emit) == 0, printed)
check(design.run(ap.parse_args(["design-check", s, "--json"]), emit) == 0 and json.loads(printed[-1])["ok"], printed[-1])
put(os.path.join(s, "デザイン", "トップ.html"), "<p>{ない}</p>")
check(design.run(ap.parse_args(["design-check", s, "--json"]), emit) == 1
      and json.loads(printed[-1])["unknown_marks"] == ["デザイン/トップ.html: {ない}"], printed[-1])
check(design.run(ap.parse_args(["design-preview", s, "--out", os.path.join(root, "cli-out")]), emit) == 0
      and os.path.isfile(os.path.join(root, "cli-out", "index.html")), printed[-1])
check(design.run(ap.parse_args(["design-list"]), emit) == 0, "list")

shutil.rmtree(root, ignore_errors=True)
print("design: ok")
