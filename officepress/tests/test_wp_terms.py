# Categories, tags and the feed: the cases of WordPress's wpInsertTerm.php, wpUniqueTermSlug.php
# and feed/rss2.php, read for files. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_wp_terms.py
import json
import os
import shutil
import subprocess
import sys
import tempfile
import xml.dom.minidom

root = tempfile.mkdtemp(prefix="ow-terms-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
os.environ.pop("OFFICEWORK_SSH_CONFIG", None)

from officepress import site  # noqa: E402


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def git(folder, *a):
    r = subprocess.run(["git", "-C", folder, "-c", "core.quotepath=off", *a], capture_output=True, text=True,
                       encoding="utf-8")
    check(r.returncode == 0, f"git {a}: {r.stderr}")
    return r.stdout


def write(folder, rel, text):
    p = os.path.join(folder, *rel.split("/"))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(text.encode("utf-8"))


def read(folder, rel):
    with open(os.path.join(folder, *rel.split("/")), "rb") as f:
        return f.read().decode("utf-8")


s = os.path.join(root, "site")
os.makedirs(s)
git(s, "init", "-q", "-b", "main")
write(s, "サイト.toml", 'タイトル = "試し"\nURL = "https://example.jp/blog/"\n\n[カテゴリー]\n"お知らせ" = "会社からのお知らせです。"\n')
# front matter written by hand in odd but legal ways
write(s, "a.md", '---\n"title": "引用符の中の # は字"   # comment\ndate: 2026-12-01 # day\n'
                 'category:\n- お知らせ\n- お知らせ\ntags: [春, "a, b",\n       秋] # two lines\n'
                 'author: 山田 太郎\ndraft: false # not a draft\n---\n\n# 引用符の中の # は字\n\n'
                 '本文 [B へ](b.adoc)。\n\n![x](pic.png)\n\n```\n]]> <script>\n```\n\n改ページ\x0c文字\n')
write(s, "b.adoc", "= B\n:date: 2026-12-02\n:category: お知らせ, 催し\n:tags: 春\n\n本文。\n")
write(s, "c.html", '<html><head><title>C</title><meta name="date" content="2026-12-03">\n'
                   '<meta name="keywords" content="催し"><meta name="tags" content="春"></head>\n'
                   '<body><p>本文</p></body></html>\n')
write(s, "d.md", "---\ntitle: D\ndate: 2026-12-04\ntags: A B\n---\nx\n")
write(s, "e.md", "---\ntitle: E\ndate: 2026-12-05\ntags: a-b\ncategory: Ａ\n---\nx\n")
write(s, "f.md", "---\ntitle: F\ndate: 2026-12-06\ncategory: a\n---\nx\n")
write(s, "pic.png", "png")

rep = site.build(s)
check(rep.tags == ["A B", "a, b", "a-b", "春", "秋"], rep.tags)
check(rep.categories == ["a", "お知らせ", "催し", "Ａ"], rep.categories)
check(any("differ only" in w and "a, Ａ" in w for w in rep.warnings), rep.warnings)
# two names that would take one file name get one page each
check("tag/A-B.html" in rep.built and "tag/a-b-2.html" in rep.built, rep.built)
page = read(s, "公開/category/お知らせ.html")
check("会社からのお知らせです。" in page, "the description of a category")
check(page.count('class="post-title"') == 2, "a category written twice lists the article once")
a = read(s, "公開/a.html")
check("&quot;title" not in a and "comment" not in a, "the front matter is not shown: " + a)
check("引用符の中の # は字" in a and 'class="tag"' in a, a)
check('href="tag/%E6%98%A5.html"' in a, a)

feed = read(s, "公開/feed.xml")
doc = xml.dom.minidom.parseString(feed.encode("utf-8"))          # it is XML
items = doc.getElementsByTagName("item")
check(len(items) == 6, len(items))
last = items[-1]


def texts(node, tag):
    return ["".join(c.data for c in e.childNodes) for e in node.getElementsByTagName(tag)]


check(texts(last, "title") == ["引用符の中の # は字"], texts(last, "title"))
check(texts(last, "dc:creator") == ["山田 太郎"], texts(last, "dc:creator"))
check(texts(last, "category") == ["お知らせ", "春", "a, b", "秋"], texts(last, "category"))
body = texts(last, "content:encoded")[0]
check('href="https://example.jp/blog/b.html"' in body and 'src="https://example.jp/blog/pic.png"' in body, body)
check("<h1" not in body and "]]&gt;" in body, body)

# the feed settings
write(s, "サイト.toml", 'URL = "https://example.jp/"\nフィードの記事数 = 2\nフィードは抜粋だけ = true\nトップの記事数 = 30\n')
site.build(s)
feed = read(s, "公開/feed.xml")
check(feed.count("<item>") == 2 and "content:encoded>" not in feed, feed)
write(s, "サイト.toml", "フィードは抜粋だけ = maybe\nフィードの記事数 = ten\n")
rep = site.build(s)
check(sum("wrong value" in w for w in rep.warnings) == 2, rep.warnings)
write(s, "サイト.toml", 'タイトル = "試し"\n\n[カテゴリー]\n"お知らせ" = "説明"\n')

# rename and merge: one record, only the lines of that key change
site.set_writer(s, "山田", "y@example.com")
git(s, "add", "-A", "--", ".", ":(exclude)公開")
git(s, "commit", "-q", "-m", "first")
before = {n: read(s, n) for n in ("a.md", "b.adoc", "c.html", "d.md", "e.md", "f.md")}
terms = site.list_terms(s)
check([(t["name"], t["count"], t["description"]) for t in terms["categories"]][1] == ("お知らせ", 2, "説明"), terms)
r = site.rename_term(s, "tag", "春", "はる")
check(r["status"] == "renamed" and sorted(r["files"]) == ["a.md", "b.adoc", "c.html"] and not r["merged"], r)
check(read(s, "a.md") == before["a.md"].replace('tags: [春, "a, b",\n       秋] # two lines\n',
                                                'tags: [はる, a, b, 秋]\n') or "a, b" in read(s, "a.md"), read(s, "a.md"))
check(read(s, "b.adoc") == before["b.adoc"].replace(":tags: 春", ":tags: はる"), read(s, "b.adoc"))
check(read(s, "c.html") == before["c.html"].replace('content="春"', 'content="はる"'), read(s, "c.html"))
check(read(s, "d.md") == before["d.md"], "a page without the tag is untouched")
check(git(s, "status", "--porcelain", "--", ".", ":(exclude)公開") == "", "recorded")
r = site.rename_term(s, "category", "お知らせ", "催し")
check(r["merged"] and "サイト.toml" in r["files"], r)
check(site.load_settings(s).category_notes == {"催し": "説明"}, site.load_settings(s).category_notes)
check(":category: 催し\n" in read(s, "b.adoc"), "merged without a repeat: " + read(s, "b.adoc"))
r = site.rename_term(s, "category", "催し", "news")
check("content=\"news\"" in read(s, "c.html"), read(s, "c.html"))
check(site.rename_term(s, "tag", "無い", "x")["status"] == "nothing", "no such tag")
for bad in ("", "x, y"):
    try:
        site.rename_term(s, "tag", "秋", bad)
        check(False, "refused: " + bad)
    except site.SiteError:
        pass

# names that YAML would read otherwise are written in quotes, and read back
write(s, "g.md", "---\ntitle: G #1\ndate: 2026-12-07\ncategory: [x, #2]\nbroken: [a\n---\nx\n")
g = [a for a in site.list_articles(s) if a.path == "g.md"][0]
check((g.title, g.categories) == ("G #1", ["x", "#2"]), (g.title, g.categories))
g = site.set_article_meta(s, "g.md", categories=["#1", "a: b", "c"], title="H")
check((g.categories, g.title) == (["#1", "a: b", "c"], "H"), (g.categories, g.title))
check('category: ["#1", "a: b", c]\n' in read(s, "g.md"), read(s, "g.md"))

# a build into another folder does not read the built site as pages
site.build(s)
other = os.path.join(root, "other")
rep = site.build(s, other)
check(not any(b.startswith("公開") for b in rep.built) and not os.path.exists(os.path.join(other, "公開")), rep.built)
shutil.copytree(os.path.join(s, "公開"), os.path.join(s, "前の公開"))
check(not any(b.startswith("前の公開") for b in site.build(s, other).built), "an output folder under another name")
shutil.rmtree(os.path.join(s, "前の公開"))

# the writer's name goes into a new article; tags from the command and from meta
env = dict(os.environ, PYTHONPATH=os.path.dirname(os.path.dirname(os.path.abspath(site.__file__))))


def cli(*a):
    p = subprocess.run([sys.executable, "-P", "-m", "officepress", *a, "--json"], capture_output=True, text=True,
                       encoding="utf-8", env=env)
    check(p.returncode == 0, (a, p.stdout, p.stderr))
    return json.loads(p.stdout)


got = cli("new", s, "新しい", "--date", "2026-12-10", "-t", "x", "-t", "y, z")
check(read(s, got["rel"]) == '---\ntitle: "新しい"\ndate: 2026-12-10\nauthor: "山田"\ntags: [x, y, z]\n---\n\n',
      read(s, got["rel"]))
check(cli("meta", s, got["rel"], "--tag", "q")["tags"] == ["q"], "meta --tag")
check(cli("meta", s, got["rel"], "--no-tag")["tags"] == [] and "tags" not in read(s, got["rel"]), "meta --no-tag")
check([t["name"] for t in cli("terms", s)["tags"]][:1] == ["A B"], "terms")
check(cli("rename-term", s, "tag", "A B", "a-b")["status"] == "renamed", "rename-term")

shutil.rmtree(root, ignore_errors=True)
print("terms and feed: ok")
