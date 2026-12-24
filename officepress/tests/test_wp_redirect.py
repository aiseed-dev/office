# File names and redirects: the cases of WordPress's sanitizeTitleWithDashes.php,
# removeAccents.php, wpUniquePostSlug.php and oldSlugRedirect.php, read for files. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_wp_redirect.py
import json
import os
import shutil
import subprocess
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-redirect-")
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
        f.write(text.encode("utf-8") if isinstance(text, str) else text)


def read(folder, rel):
    with open(os.path.join(folder, *rel.split("/")), "rb") as f:
        return f.read()


def there(folder, rel):
    return os.path.exists(os.path.join(folder, *rel.split("/")))


from officepress import _siteops as ops  # noqa: E402

# (title, file name). Japanese punctuation still becomes "-".
for title, want in (
        ("<b>Bold</b> and a < b", "bold-and-a-b"),
        ("one - two -- three   four", "one-two-three-four"),
        ("-edges-", "edges"),
        ("a\u00a0b\u2013c\u2014d\u2011e/f", "a-b-c-d-e-f"),
        ("don't \u201cquote\u201d \u2018me\u2019 \u00abnow\u00bb", "dont-quote-me-now"),
        ("6\u00d77", "6x7"),
        ("zero\u200bwidth\ufeff", "zerowidth"),
        ("thin\u2009space\u3000wide", "thin-space-wide"),
        ("\u00a9 2026 x\u2122\u2026", "2026-x"),
        ("Cr\u00e8me Br\u00fbl\u00e9e \u00d8resund stra\u00dfe", "creme-brulee-oresund-strase"),
        ("がぎぐ パピプ ゔ", "がぎぐ-パピプ-ゔ"),
        ("か\u3099き", "がき"),
        ("「春」の案内。第1回・予告!", "春-の案内-第1回-予告"),
        ("...", "untitled"),
):
    check(ops._slug(title) == want, (title, ops._slug(title), want))
check(ops._slug("a" * 39 + " bcd") == "a" * 39, "cut, then no hyphen at the end")

s = os.path.join(root, "site")
os.makedirs(s)
git(s, "init", "-q", "-b", "main")
site.set_writer(s, "山田", "y@example.com")

# fixed pages: names the build makes are refused, a second one gets -2
p = site.new_page(s, "会社案内", order=2)
check(p.endswith("会社案内.md") and b"order: 2" in read(s, "会社案内.md"), p)
check(site.new_page(s, "会社案内").endswith("会社案内-2.md"), "-2")
os.remove(os.path.join(s, "会社案内-2.md"))
for t in ("index", "Archive", "feed", "category", "tag"):
    try:
        site.new_page(s, t)
        check(False, "refused: " + t)
    except site.SiteError:
        pass
check(site.new_page(s, "index", parent="docs").endswith(os.path.join("docs", "index.md")), "in a folder")
check(site.new_page(s, "con").endswith("con-2.md"), "a name Windows keeps")
for bad in ("..", ".git", "ごみ箱", "画像"):
    try:
        site.new_page(s, "x", parent=bad)
        check(False, "refused: " + bad)
    except site.SiteError:
        pass
os.remove(os.path.join(s, "con-2.md"))
shutil.rmtree(os.path.join(s, "docs"))
# the default menu follows `order`, then the title
site.new_page(s, "あとで", order=5)
site.new_page(s, "はじめに", order=1)
rep = site.build(s)
menu = read(s, "公開/index.html").decode().split('<nav class="site-nav">')[1].split("</nav>")[0]
check([x.split("<")[0] for x in menu.split('">')[1:]] == ["ホーム", "記事一覧", "はじめに", "会社案内", "あとで"], menu)

# rename: the old address sends the reader on
OLD = "記事/2026/2026-12-01-old name.md"
write(s, OLD, "---\ntitle: 春\ndate: 2026-12-01\n---\n\n本文の一です。\n本文の二です。\n")
write(s, "記事/2026/2026-12-02-other.md",
      "---\ntitle: other\ndate: 2026-12-02\n---\n\n[春](<2026-12-01-old name.md>)\n")
write(s, "コメント/記事/2026/2026-12-01-old name/a.md", "---\nname: n\n---\nc\n")
write(s, "draft.md", "---\ntitle: d\ndraft: true\n---\nlong enough text of a draft page\n")
git(s, "add", "-A", "--", ".", ":(exclude)公開")
git(s, "commit", "-q", "-m", "first")
# an unsaved edit stays unsaved, and does not stop the rename from being seen
write(s, OLD, "---\ntitle: 春\ndate: 2026-12-01\n---\n\n全部書き直しました。\n")
r = site.rename_page(s, OLD, "New Name")
NEW = "記事/2026/2026-12-01-new-name.md"
check(r["status"] == "renamed" and r["path"] == NEW, r)
check(there(s, "コメント/記事/2026/2026-12-01-new-name/a.md"), "comments move")
check("全部".encode() in read(s, NEW) and git(s, "status", "--porcelain", "--", NEW).startswith(" M"), "unsaved")
log = git(s, "show", "--name-status", "-M", "--format=", "HEAD").split("\n")
check(all(l.startswith("R100") for l in log if l), log)
rep = site.build(s)
old_url, new_url = OLD[:-3] + ".html", NEW[:-3] + ".html"
check(rep.redirects == [(old_url, new_url)], rep.redirects)
page = read(s, "公開/" + old_url).decode()
check('content="0; url=2026-12-01-new-name.html"' in page and "noindex" in page, page)
# a link to the old name goes to the page
check(rep.broken_links == [] and b'href="2026-12-01-new-name.html"' in read(s, "公開/記事/2026/2026-12-02-other.html"),
      rep.broken_links)
first = {n: read(s, "公開/" + n) for n in (old_url, new_url, "index.html", "feed.xml")}
site.build(s)
check(all(read(s, "公開/" + n) == v for n, v in first.items()), "the same bytes twice")

# twice renamed: both old addresses; a page of a draft gets none
site.rename_page(s, NEW, "third")
third = "記事/2026/2026-12-01-third.html"
rep = site.build(s)
check(sorted(rep.redirects) == [(new_url, third), (old_url, third)], rep.redirects)
site.rename_page(s, "draft.md", "draft2")
check(not any(a == "draft.html" for a, b in site.build(s).redirects), "no redirect for a draft")
# but a link written while it was a draft leads to the page once it is published
write(s, "to-draft.md", "---\ntitle: l\n---\n\n[d](draft.md)\n")
site.set_article_meta(s, "draft2.md", draft=False)
rep = site.build(s)
check(rep.broken_links == [] and b'href="draft2.html"' in read(s, "公開/to-draft.html"), rep.broken_links)
os.remove(os.path.join(s, "to-draft.md"))
# WordPress test_old_slug_doesnt_redirect_when_reused
write(s, OLD, "---\ntitle: 再利用\ndate: 2026-12-01\n---\n\nまったく別の記事です。\n")
git(s, "add", "--", OLD)
git(s, "commit", "-q", "-m", "reuse")
rep = site.build(s)
check(rep.redirects == [(new_url, third)] and b"refresh" not in read(s, "公開/" + old_url), rep.redirects)
# the page that took the name is removed: the old address sends on again, as WordPress does
os.remove(os.path.join(s, *OLD.split("/")))
git(s, "commit", "-q", "-am", "remove")
check(sorted(site.build(s).redirects) == sorted([(new_url, third), (old_url, third)]), site.build(s).redirects)
# a rename made by hand, recorded by git
git(s, "mv", "会社案内.md", "about.md")
git(s, "commit", "-q", "-m", "mv")
check(("会社案内.html", "about.html") in site.build(s).redirects, "by hand")
check(site.rename_page(s, "about.md", "about")["status"] == "nothing", "the same name")
check(site.rename_page(s, "about.md", "About")["status"] == "nothing", "the rule makes it lower case")
for bad in ("index", "", "nul"):
    try:
        site.rename_page(s, "about.md", bad)
        check(False, "refused: " + bad)
    except site.SiteError:
        pass
try:
    site.rename_page(s, "about.md", "はじめに")
    check(False, "a name that is used")
except site.SiteError:
    pass
# through the trash: the old address goes to the page that came back
site.trash(s, "about.md")
check(("会社案内.html", "about.html") not in site.build(s).redirects, "not to a page in the trash")
site.restore(s, "about.md")
check(("会社案内.html", "about.html") not in site.build(s).redirects, "not to a draft")

shutil.rmtree(root, ignore_errors=True)
print("names and redirects: ok")
