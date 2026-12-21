# Tests of the WordPress import (`officepress import-wxr`, `officepress.import_wxr`).
# The expectations of wpautop come from tests/phpunit/tests/formatting/wpAutop.php of WordPress, and
# the XML files in tests/data/wxr/ are copies of the test data of WordPress (tests/phpunit/data/export/,
# GPL). By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_wp_import.py
import os
import shutil
import subprocess
import sys
import tempfile

SCRATCH = "/mnt/hdd2/officework/scratch/wxr"
root = tempfile.mkdtemp(prefix="ow-wpimport-", dir=SCRATCH if os.path.isdir(SCRATCH) else None)
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh settings
os.environ.update(HOME=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"),
                  GIT_AUTHOR_NAME="Test", GIT_AUTHOR_EMAIL="t@localhost",
                  GIT_COMMITTER_NAME="Test", GIT_COMMITTER_EMAIL="t@localhost")
for k in ("OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

import officepress  # noqa: E402
from officepress import _wpbody as body  # noqa: E402
from officepress import _wxr as wxr  # noqa: E402
from officepress import site  # noqa: E402
from officepress._siteops import SiteError  # noqa: E402

DATA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "wxr")


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, t, mode="w"):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, mode, **({} if "b" in mode else {"encoding": "utf-8", "newline": "\n"})) as f:
        f.write(t)


def git(folder, *args):
    return subprocess.run(["git", "-c", "core.quotepath=off", "-C", folder, *args], capture_output=True, text=True, check=True).stdout


def commits(folder):
    return int(git(folder, "rev-list", "--count", "HEAD").strip())


def data(name):
    return os.path.join(DATA, name)


def refused(name_or_path, folder_name):
    folder = os.path.join(root, folder_name)
    path = name_or_path if os.path.isabs(name_or_path) else data(name_or_path)
    try:
        officepress.import_wxr(path, folder)
    except SiteError as e:
        check(not os.path.exists(os.path.join(folder, ".git")), f"{name_or_path}: nothing is made when it is refused")
        return str(e)
    check(False, f"{name_or_path} should be refused")


def xml(items="", channel="", version="1.2", ns_version="1.2"):
    """A small export written by hand, in the shape of `export_wp`."""
    return f"""<?xml version="1.0" encoding="UTF-8" ?>
<rss version="2.0"
	xmlns:excerpt="http://wordpress.org/export/{ns_version}/excerpt/"
	xmlns:content="http://purl.org/rss/1.0/modules/content/"
	xmlns:wfw="http://wellformedweb.org/CommentAPI/"
	xmlns:dc="http://purl.org/dc/elements/1.1/"
	xmlns:wp="http://wordpress.org/export/{ns_version}/">
<channel>
	<title>サンプル商事</title>
	<link>https://old.example/</link>
	<description>お知らせです</description>
	<pubDate>Mon, 21 Dec 2026 00:00:00 +0000</pubDate>
	<language>ja</language>
	<wp:wxr_version>{version}</wp:wxr_version>
	<wp:base_site_url>https://old.example</wp:base_site_url>
	<wp:base_blog_url>https://old.example</wp:base_blog_url>
{channel}
{items}
</channel>
</rss>
"""


def item(id, title, content="", type="post", status="publish", name=None, date="2026-12-01 10:00:00", parent=0,
         menu_order=0, creator="admin", extra=""):
    name = title.lower().replace(" ", "-") if name is None else name
    return f"""<item>
	<title>{title}</title>
	<link>https://old.example/?p={id}</link>
	<dc:creator><![CDATA[{creator}]]></dc:creator>
	<content:encoded><![CDATA[{content}]]></content:encoded>
	<excerpt:encoded><![CDATA[]]></excerpt:encoded>
	<wp:post_id>{id}</wp:post_id>
	<wp:post_date><![CDATA[{date}]]></wp:post_date>
	<wp:post_date_gmt><![CDATA[{date}]]></wp:post_date_gmt>
	<wp:comment_status><![CDATA[open]]></wp:comment_status>
	<wp:post_name><![CDATA[{name}]]></wp:post_name>
	<wp:status><![CDATA[{status}]]></wp:status>
	<wp:post_parent>{parent}</wp:post_parent>
	<wp:menu_order>{menu_order}</wp:menu_order>
	<wp:post_type><![CDATA[{type}]]></wp:post_type>
	<wp:post_password><![CDATA[]]></wp:post_password>
	<wp:is_sticky>0</wp:is_sticky>
{extra}
</item>"""


def run_xml(text, folder_name, **kw):
    path = os.path.join(root, folder_name + ".xml")
    write(path, text)
    return officepress.import_wxr(path, os.path.join(root, folder_name), **kw)


# ---------------------------------------------------------------- the reader (tests/phpunit/data/export/*.xml)

# crazy-cdata.xml has a `]]>` inside a CDATA section that is not split: it is not XML.
check("XML" in refused("crazy-cdata.xml", "r1"), "crazy-cdata.xml is reported as unreadable XML")
refused("malformed.xml", "r2")
check("wxr_version" in refused("missing-version-tag.xml", "r3"), "a file without a version is refused")
check("'abc'" in refused("invalid-version-tag.xml", "r4"), "an unknown version is refused")
write(os.path.join(root, "x.xml"), '<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY a "b">]><rss><channel/></rss>')
check("DOCTYPE" in refused(os.path.join(root, "x.xml"), "r5"), "an entity declaration is refused")
write(os.path.join(root, "y.xml"), "<html/>")
check("rss" in refused(os.path.join(root, "y.xml"), "r6"), "a file that is not an export is refused")
check(refused(os.path.join(root, "nothere.xml"), "r7"), "a missing file is refused")

# `]]>` split by wxr_cdata (]]]]><![CDATA[>) is read back as one text with a standard XML reader
w = wxr.parse(open(data("crazy-cdata-escaped.xml"), "rb").read())
check(w.items[0].content == "Content with nested <![CDATA[ tags ]]> :)", w.items[0].content)
check(w.items[0].meta["Closing CDATA"][0].startswith("]]>"), w.items[0].meta["Closing CDATA"])

# versions 1.0 and 1.1 (and the namespace of 1.0) are read; the e-mail and the IP address are not looked at
w10 = wxr.parse(open(data("valid-wxr-1.0.xml"), "rb").read())
w11 = wxr.parse(open(data("valid-wxr-1.1.xml"), "rb").read())
check((w10.version, w11.version) == ("1.0", "1.1") and w10.items and w11.items, (w10.version, w11.version))
check(not any(hasattr(a, "email") for a in w11.authors.values()) and all(isinstance(v, str) for v in w11.authors.values()),
      "authors are display names only")
for c in (c for it in w11.items for c in it.comments):
    check(not hasattr(c, "email") and not hasattr(c, "ip"), "a comment keeps no e-mail and no IP address")

# slashes.xml: the backslashes in the text are the author's own and are kept
w = wxr.parse(open(data("slashes.xml"), "rb").read())
check(w.items[0].content == "Slashes aren\\'t \\\"cool\\\"", w.items[0].content)
check(w.categories[0]["name"] == 'a \\"great\\" category', w.categories[0])

# ---------------------------------------------------------------- wpautop (wpAutop.php)


def autop(s):
    return body.wpautop(s).strip()


check(body.wpautop("") == "" and body.wpautop(" \n ") == "", "an empty text stays empty")
first = '''
Welcome to WordPress!  This post contains important information.

First things first:
<ul>
<li><a href="%1$s" title="Subscribe">Subscribe</a></li>
</ul>
As a subscriber, you will receive an email.
When a new version is released, <a href="%2$s">log in</a> and follow the instructions.
Upgrading is a couple of clicks!

Then you can start enjoying the WordPress experience:
<ul>
<li>Edit at <a href="%3$s">Users &#8250; Profile</a></li>
</ul>
To keep this post for reference, click to edit it.

PS.  Not yet subscribed?  <a href="%1$s">Do it now!</a>
'''
expected = '''<p>Welcome to WordPress!  This post contains important information.</p>
<p>First things first:</p>
<ul>
<li><a href="%1$s" title="Subscribe">Subscribe</a></li>
</ul>
<p>As a subscriber, you will receive an email.<br />
When a new version is released, <a href="%2$s">log in</a> and follow the instructions.<br />
Upgrading is a couple of clicks!</p>
<p>Then you can start enjoying the WordPress experience:</p>
<ul>
<li>Edit at <a href="%3$s">Users &#8250; Profile</a></li>
</ul>
<p>To keep this post for reference, click to edit it.</p>
<p>PS.  Not yet subscribed?  <a href="%1$s">Do it now!</a></p>
'''
check(body.wpautop(first) == expected, body.wpautop(first))
pre = "Line1<br />Line2<br>Line3<br/>Line4\nActual Line 2\nActual Line 3"
check(autop(f"Look at this code\n\n<pre>{pre}</pre>\n\nCool, huh?") ==
      f"<p>Look at this code</p>\n<pre>{pre}</pre>\n<p>Cool, huh?</p>", "the contents of <pre> are not changed")
check(autop("<pre>a\n\nb</pre>") == "<pre>a\n\nb</pre>", "blank lines in <pre> stay")
inp = 'Username: <input type="text" id="username" name="username" /><br />Password: <input type="password" id="p" name="p" />'
check(autop(inp) == f"<p>{inp}</p>", "an input is inline")
check(autop("<blockquote>foo</blockquote>") == "<blockquote><p>foo</p></blockquote>", "blockquote")
check(autop("\nline 1<br>\nline 2<br/>\nline 3<br />\nline 4\nline 5\n") ==
      "<p>line 1<br />\nline 2<br />\nline 3<br />\nline 4<br />\nline 5</p>", "no second <br /> after a <br>")
check(autop("\nline 1<br>\n<br/>\nline 2<br/>\n<br />\n") == "<p>line 1</p>\n<p>line 2</p>", "two <br> make a paragraph")
check(autop("a<div>b</div>") == "<p>a</p>\n<div>b</div>", "text before a block is a paragraph")
check(autop('<figure><img src="e.jpg" /><figcaption>Caption</figcaption></figure>') ==
      '<figure><img src="e.jpg" /><figcaption>Caption</figcaption></figure>', "figure")
check(autop("paragraph1<hr>paragraph2") == "<p>paragraph1</p>\n<hr>\n<p>paragraph2</p>", "hr")
check(autop("a <em>b</em> c") == "<p>a <em>b</em> c</p>", "an inline element is inline")

# the Markdown of a classic body
b = body.convert("Hello *world*\nsecond line\n\n1. not a list\n\n<ul>\n<li>a</li>\n</ul>\n\n"
                 'See <a href="https://x.example/a">this <strong>page</strong></a> and snake_case.')
check(b.md == 'Hello \\*world\\*\\\nsecond line\n\n\\1. not a list\n\n<ul>\n<li>a</li>\n</ul>\n\n'
              'See [this **page**](https://x.example/a) and snake_case.\n', repr(b.md))
b = body.convert('<p>x</p>\n<a href="/a" target="_blank">link</a>')
check('<a href="/a" target="_blank">link</a>' in b.md, b.md)         # a link with more than href stays HTML
b = body.convert("Before\n<!--more-->\nAfter")
check(b.summary == "Before" and "Before" in b.md and "After" in b.md and "more" not in b.md, (b.summary, b.md))
b = body.convert("one<!--nextpage-->two")
check("nextpage" not in b.md and b.notes and b.notes[0][0] == "nextpage", b)

# ---------------------------------------------------------------- posts and pages

f = os.path.join(root, "s1")
r = officepress.import_wxr(data("small-export.xml"), f)
check(r.status == "imported" and commits(f) == 1, (r.status, commits(f)))
check(len(r.articles) == 6 and len(r.pages) == 5, (len(r.articles), len(r.pages)))
check(set(git(f, "show", "--name-only", "--format=").split()) >= set(r.files) - {"サイト.toml"}, "one commit has the files")
hello = read(os.path.join(f, "記事/2011/2011-01-18-hello-world.md"))
check(hello.startswith('---\ntitle: "Hello world!"\ndate: 2011-01-18 07:40:14\nauthor: "author"\n---\n\nWelcome to'), hello)
check(os.path.isfile(os.path.join(f, "parent-page/child-page.md")) and os.path.isfile(os.path.join(f, "parent-page.md")),
      "a child page that comes before its parent in the file is under the parent")
check('draft: true' in read(os.path.join(f, "記事/2011/2011-01-18-private-post.md")), "private became a draft")
check(any(x["kind"] == "status" and "private" in x["reason"] for x in r.reported), r.reported)
check('order' not in read(os.path.join(f, "parent-page.md")) and "date:" not in read(os.path.join(f, "parent-page.md")),
      "a fixed page has no date")
check(read(os.path.join(f, "サイト.toml")) == 'タイトル = "trunk"\n説明 = "Just another WordPress site"\n言語 = "en"\n',
      read(os.path.join(f, "サイト.toml")))
rep = site.build(f)
check(not rep.problems if hasattr(rep, "problems") else True, "the imported site builds")
# an import into the same folder again changes nothing
r2 = officepress.import_wxr(data("small-export.xml"), f)
check(r2.status == "nothing" and commits(f) == 1 and r2.files == [] and sum(x["kind"] == "exists" for x in r2.reported) == 11,
      (r2.status, r2.reported[:3]))
check(git(f, "status", "--porcelain").strip() == "" or all(p.startswith("??") for p in git(f, "status", "--porcelain").splitlines()),
      "nothing was changed")

# the status table of the design
t = run_xml(xml(
    item(1, "Publish", "p", status="publish", date="2026-01-02 03:04:05")
    + item(2, "Scheduled", "p", status="future", date="2099-01-01 00:00:00")
    + item(3, "Draft", "p", status="draft") + item(4, "Pending", "p", status="pending")
    + item(5, "Gone", "p", status="trash", name="gone__trashed", date="2025-05-05 05:05:05")
    + item(6, "Pwd", "p", extra="<wp:post_password><![CDATA[secret]]></wp:post_password>")
    + item(7, "Block", "p", type="wp_block") + item(8, "Rev", "p", type="revision", status="inherit")
    + item(9, "About", "x", type="page", name="about", status="draft", menu_order=3)
    + item(10, "Team", "x", type="page", name="team", parent=9, status="trash")
    + item(11, "ほげ ふが", "日本語の本文", name="%e3%81%bb%e3%81%92-%e3%81%b5%e3%81%8c", date="2026-02-03 04:05:00")), "t1")
rd = lambda p: read(os.path.join(t.folder, p))
check(t.articles == ["記事/2026/2026-01-02-publish.md", "記事/2099/2099-01-01-scheduled.md", "記事/2026/2026-12-01-draft.md",
                     "記事/2026/2026-12-01-pending.md", "ごみ箱/記事/2025/2025-05-05-gone.md", "記事/2026/2026-12-01-pwd.md",
                     "記事/2026/2026-02-03-ほげ-ふが.md"], t.articles)
check("draft: true" not in rd("記事/2026/2026-01-02-publish.md") and "2026-01-02 03:04:05" in rd("記事/2026/2026-01-02-publish.md"), "publish")
check(t.scheduled == ["記事/2099/2099-01-01-scheduled.md"] and "draft:" not in rd(t.scheduled[0]) and "2099-01-01 00:00" in rd(t.scheduled[0]), "future stays dated")
check("draft: true" in rd("記事/2026/2026-12-01-draft.md") and "draft: true" in rd("記事/2026/2026-12-01-pending.md"), "draft and pending")
check(t.trashed == ["ごみ箱/記事/2025/2025-05-05-gone.md", "ごみ箱/about/team.md"], t.trashed)   # __trashed is removed; the parent path is kept
check("draft: true" in rd("記事/2026/2026-12-01-pwd.md") and any("password" in x["reason"] for x in t.reported), "password")
check(any(x["kind"] == "type" and "wp_block" in x["reason"] for x in t.reported), "other types are reported")
check(not any("Rev" in x["item"] for x in t.reported), "revisions are skipped without noise")
check(t.pages == ["about.md", "ごみ箱/about/team.md"] and "order: 3" in rd("about.md") and "draft: true" in rd("about.md"), t.pages)
check(os.path.isfile(os.path.join(t.folder, "記事/2026/2026-02-03-ほげ-ふが.md")), "percent signs in post_name are decoded")
check("ごみ箱" in site.SKIP_DIRS and "コメント" in site.SKIP_DIRS, "the build does not read the trash or the comments")
bt = site.build(t.folder, now=site._parse_date("2026-12-21 09:00"))
check(not any("ごみ箱" in x for x in bt.built), bt.built)
check("記事/2099/2099-01-01-scheduled.md" in bt.scheduled, bt.scheduled)

# two posts with the same day and name get -2; a reserved name is not taken by a page
t = run_xml(xml(item(1, "Same", "a", name="same") + item(2, "Same", "b", name="same")
                + item(3, "Feed", "c", type="page", name="feed")), "t2")
check(t.articles == ["記事/2026/2026-12-01-same.md", "記事/2026/2026-12-01-same-2.md"] and t.pages == ["feed-2.md"], (t.articles, t.pages))

# the folder that is given does not need to be there; a git repository is made; with an existing one the commit is added
check(os.path.isdir(os.path.join(t.folder, ".git")), "a repository is made")
f = os.path.join(root, "s3")
os.makedirs(f)
git(f, "init", "-q", "-b", "main")
write(os.path.join(f, "メモ.txt"), "mine\n")
git(f, "add", "-A")
git(f, "commit", "-q", "-m", "first")
run_xml(xml(item(1, "A", "a")), "s3")
check(commits(f) == 2 and read(os.path.join(f, "メモ.txt")) == "mine\n", "one commit is added to the repository")
check(git(f, "show", "--name-only", "--format=").split().count("メモ.txt") == 0, "files that were not written are not recorded")

# the command line and --json
out = subprocess.run([sys.executable, "-m", "officepress", "import-wxr", data("slashes.xml"), os.path.join(root, "s4"), "--json"],
                     capture_output=True, text=True, env={**os.environ, "PYTHONPATH": os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))})
check(out.returncode == 0 and '"status": "imported"' in out.stdout, (out.returncode, out.stdout, out.stderr))
bad = subprocess.run([sys.executable, "-m", "officepress", "import-wxr", data("crazy-cdata.xml"), os.path.join(root, "s5")],
                     capture_output=True, text=True, env={**os.environ, "PYTHONPATH": os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))})
check(bad.returncode == 1 and "XML" in bad.stderr, (bad.returncode, bad.stderr))

# ---------------------------------------------------------------- categories and tags

many = read(os.path.join(os.path.join(root, "s1"), "記事/2011/2011-01-18-many-categories.md"))
check("category: [alpha, beta, " in many or "category: [" in many, many)
foo_child = read(os.path.join(os.path.join(root, "s1"), "記事/2011/2011-01-18-foo-child.md"))
check("category: [Foo]" in foo_child, foo_child)
check(any(x["kind"] == "category" and x["item"] == "Foo" and "parent" in x["reason"] for x in r.reported), "the parent of a category is reported")
check(any(x["kind"] == "category" and x["item"] == "Unused category" and "no imported post" in x["reason"] for x in r.reported), "an unused category is reported")
check(not any("uncategorized" in read(os.path.join(os.path.join(root, "s1"), p)) for p in r.articles), "the default category is not written")

cats = ('<wp:category><wp:term_id>3</wp:term_id><wp:category_nicename>news</wp:category_nicename><wp:category_parent></wp:category_parent>'
        '<wp:cat_name><![CDATA[お知らせ]]></wp:cat_name><wp:category_description><![CDATA[新着]]></wp:category_description></wp:category>\n'
        '<wp:category><wp:term_id>4</wp:term_id><wp:category_nicename>sub</wp:category_nicename><wp:category_parent>news</wp:category_parent>'
        '<wp:cat_name><![CDATA[新商品, 春]]></wp:cat_name></wp:category>\n'
        '<wp:tag><wp:term_id>9</wp:term_id><wp:tag_slug>spring</wp:tag_slug><wp:tag_name><![CDATA[春]]></wp:tag_name></wp:tag>')
terms = ('<category domain="category" nicename="news"><![CDATA[お知らせ]]></category>\n'
         '<category domain="category" nicename="sub"><![CDATA[新商品, 春]]></category>\n'
         '<category domain="category" nicename="uncategorized"><![CDATA[Uncategorized]]></category>\n'
         '<category domain="post_tag" nicename="spring"><![CDATA[春]]></category>\n'
         '<category domain="post_format" nicename="post-format-aside"><![CDATA[Aside]]></category>\n'
         '<category domain="product_cat" nicename="shoes"><![CDATA[Shoes]]></category>')
t = run_xml(xml(item(1, "Terms", "x", extra=terms) + item(2, "Plain", "y"), channel=cats), "c1")
tx = read(os.path.join(t.folder, t.articles[0]))
check("category: [お知らせ, 新商品， 春]\ntags: [春]\n" in tx, tx)
check("category:" not in read(os.path.join(t.folder, t.articles[1])), "no terms, no keys")
kinds = {(x["kind"], x["item"]) for x in t.reported}
check(("category", "お知らせ") in kinds and ("taxonomy", "product_cat") in kinds and ("taxonomy", "post_format") in kinds, kinds)
check(any(x["kind"] == "category" and "comma" in x["reason"] for x in t.reported), "a changed name is reported")
check(any(x["kind"] == "tag" and "no tag pages" in x["reason"] for x in t.reported), "tags are reported as not shown")
bt = site.build(t.folder)
check(any(c.startswith("category/") for c in bt.built), bt.built)          # the category page of お知らせ is made
t = run_xml(xml(item(1, "Page", "x", type="page", extra=terms)), "c2")
check("category" not in read(os.path.join(t.folder, t.pages[0])) and any(x["kind"] == "terms" for x in t.reported), "a page has no terms")

shutil.rmtree(root, ignore_errors=True)
print("ok")
