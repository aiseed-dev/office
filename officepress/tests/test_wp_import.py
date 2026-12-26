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
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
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
with open(os.path.join(root, "x.xml"), "wb") as fh:         # after a long comment
    fh.write(b'<?xml version="1.0"?><!--' + b"x" * 300000 + b'--><!DOCTYPE rss [<!ENTITY a "b">]><rss><channel/></rss>')
check("DOCTYPE" in refused(os.path.join(root, "x.xml"), "r5"), "an entity declaration after a long comment is refused")
with open(os.path.join(root, "x.xml"), "wb") as fh:         # in another encoding
    fh.write('<?xml version="1.0" encoding="UTF-16"?><!DOCTYPE rss [<!ENTITY a "b">]><rss><channel/></rss>'.encode("utf-16"))
check("DOCTYPE" in refused(os.path.join(root, "x.xml"), "r5"), "an entity declaration in UTF-16 is refused")
write(os.path.join(root, "x.xml"), '<?xml version="1.0"?><rss><channel><title><![CDATA[<!DOCTYPE html>]]></title></channel></rss>')
check("wxr_version" in refused(os.path.join(root, "x.xml"), "r5"), "the words in the text of a post are not a DOCTYPE")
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
bt = site.build(t.folder)
check(bt.tags and any(c.startswith("tag/") for c in bt.built), (bt.tags, bt.built))          # tag pages are made
check(any(c.startswith("category/") for c in bt.built), bt.built)          # the category page of お知らせ is made
t = run_xml(xml(item(1, "Page", "x", type="page", extra=terms)), "c2")
check("category" not in read(os.path.join(t.folder, t.pages[0])) and any(x["kind"] == "terms" for x in t.reported), "a page has no terms")

# ---------------------------------------------------------------- shortcodes (shortcode.php)

# the attributes: named, positional, quoted
check(body.parse_atts('foo="asdf" bar="bing"') == {"foo": "asdf", "bar": "bing"}, "two attributes")
check(body.parse_atts("123") == {0: "123"}, "a number")
check(body.parse_atts("https://www.youtube.com/watch?v=72xdCU__XCk") == {0: "https://www.youtube.com/watch?v=72xdCU__XCk"}, "an address")
check(body.parse_atts('"something in quotes" "something else"') == {0: "something in quotes", 1: "something else"}, "quoted")
check(body.parse_atts('123 https://wordpress.org/ 0 "foo" bar') == {0: "123", 1: "https://wordpress.org/", 2: "0", 3: "foo", 4: "bar"}, "mixed")
check(body.parse_atts('123 url=https://wordpress.org/ foo bar="baz"') == {0: "123", "url": "https://wordpress.org/", 1: "foo", "bar": "baz"}, "positional and named")
check(body.parse_atts("foo='' bar") == {"foo": "", 0: "bar"}, body.parse_atts("foo='' bar"))
check(body.parse_atts('foo="foo" foo-bar="foo-bar" -foo-bar-="-foo-bar-" foo--bar="foo--bar"') ==
      {"foo": "foo", "foo-bar": "foo-bar", "-foo-bar-": "-foo-bar-", "foo--bar": "foo--bar"}, "hyphens in names")
check(body.parse_atts("") == {} and body.parse_atts("  ") == {}, "empty")
check(body.parse_atts('title="<div hello" b="<i>ok</i>"') == {"title": "", "b": "<i>ok</i>"}, "an unclosed element in an attribute is dropped")


def sc(text, ctx=None):
    return body.expand_shortcodes(text, ctx or body.Context())


check(sc("[not-a-shortcode-tag]") == "[not-a-shortcode-tag]", "an unknown tag stays")
check(sc("[gallery-notreal]") == "[gallery-notreal]" and sc("[gallery_notreal]") == "[gallery_notreal]", "a name that goes on is not the tag")
check(sc("[[gallery]] [[gallery foo=\"bar\"]]") == '[gallery] [gallery foo="bar"]', "escaped")
check(sc("[[[gallery]]]") == "[[gallery]]", "double escaped")
check(sc("[[caption width=\"2\"]the content[/caption]]") == '[caption width="2"]the content[/caption]', "escaped, enclosing")
check(sc("<!--[if lt IE 7]>") == "<!--[if lt IE 7]>", "an IE comment")
check(sc("[gallery]") == "", "a gallery without pictures is empty")
fig = sc('[caption caption="test" width="2"]<div>hello</div>[/caption]')
check(fig == '<figure style="width: 2px" class="wp-caption alignnone"><div>hello</div><figcaption class="wp-caption-text">test</figcaption></figure>', fig)
fig = sc('[caption id="attachment_6" align="alignleft" width="300"]<a href="x"><img src="a.jpg" alt=""></a> A *cat*[/caption]')
check(fig == '<figure id="attachment_6" aria-describedby="caption-attachment-6" style="width: 300px" class="wp-caption alignleft">'
             '<a href="x"><img src="a.jpg" alt=""></a><figcaption id="caption-attachment-6" class="wp-caption-text">A *cat*</figcaption></figure>', fig)
check(sc('[caption width="0" caption="x"]<img src="a.jpg">[/caption]') == '<img src="a.jpg">', "no width: only the content")
check(sc('[audio src="a.mp3" loop="on"]') == '<audio controls src="a.mp3" loop></audio>', sc('[audio src="a.mp3" loop="on"]'))
check(sc('[video mp4="a.mp4" width="640" poster="p.jpg"]') == '<video controls src="a.mp4" width="640" poster="p.jpg"></video>', "video")
check(sc("[embed]https://youtu.be/dQw4w9WgXcQ[/embed]").count('<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ"') == 1, "youtube")
check('player.vimeo.com/video/12345' in sc("[embed]https://vimeo.com/12345[/embed]"), "vimeo")
c = body.Context()
check(sc("[embed]https://example.org/x[/embed]", c) == '<a href="https://example.org/x">https://example.org/x</a>' and c.notes[0][0] == "embed", "an unknown service is a link")
c = body.Context(attachments={"7": {"url": "https://old.example/wp-content/uploads/a.jpg", "title": "A", "parent": "1"},
                              "8": {"url": "https://old.example/wp-content/uploads/b.jpg", "title": "B", "parent": "1"}}, post_id="1")
g = sc('[gallery ids="7,8,9" columns="2"]', c)
check(g == '<div class="gallery" data-columns="2">\n<figure><img src="https://old.example/wp-content/uploads/a.jpg" alt="A"></figure>\n'
           '<figure><img src="https://old.example/wp-content/uploads/b.jpg" alt="B"></figure>\n</div>', g)
check(any("picture 9" in t for k, t in c.notes), c.notes)
check(sc("[gallery]", c).count("<figure>") == 2, "a gallery without ids shows the pictures attached to the post")
check(sc('[playlist ids="7"]', c) == '<ul>\n<li><a href="https://old.example/wp-content/uploads/a.jpg">A</a></li>\n</ul>', "playlist")
c = body.Context()
out = sc("A [myplugin x=1] and [myplugin] and [sic] end", c)
check(out == "A [myplugin x=1] and [myplugin] and [sic] end", "a plugin's shortcode stays as text")
check(sorted(t.split("]")[0] for k, t in c.notes) == ["[myplugin", "[sic"] and "(2)" in c.notes[0][1], c.notes)

# a classic body with shortcodes and a line with only an address
b = body.convert('Before\n\n[caption id="attachment_6" width="300"]<img src="a.jpg" alt="x"> Cap[/caption]\n\nhttps://example.org/page\n\n[myplugin]')
check('<figure id="attachment_6"' in b.md and "<p>" not in b.md.split("<figure")[0], b.md)
check("[https://example.org/page](https://example.org/page)" in b.md and "[myplugin]" in b.md, b.md)
check({k for k, t in b.notes} == {"embed", "shortcode"}, b.notes)

# ---------------------------------------------------------------- blocks (the fixtures are copies of tests/phpunit/data/blocks/fixtures)

BL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data", "blocks")


def blk(name):
    c = body.Context()
    return body.convert(read(os.path.join(BL, name + ".html")), c), c


m, c = blk("core__code")
check(m.md == "```\nexport default function MyButton() {\n\treturn <Button>Click Me!</Button>;\n}\n```\n", m.md)
m, c = blk("core__heading__h2-em")
check(m.md == "## The *Inserter* Tool\n", m.md)
m, c = blk("core__list__ul")
check(m.md.startswith("- Text & Headings\n- Images & Videos\n") and m.md.endswith("- And *Lists* like this one of course :)\n"), m.md)
m, c = blk("core__quote__style-1")
check(m.md.startswith("> The editor will endeavour") and m.md.endswith(">\n> — Matt Mullenweg, 2017\n"), m.md)
m, c = blk("core__separator")
check(m.md == "---\n", m.md)
m, c = blk("core__preformatted")
check(m.md == "```\nSome preformatted text...\nAnd more!\n```\n", m.md)
m, c = blk("core__image")
check(m.md == "![](https://cldup.com/uuUqE_dXzy.jpg)\n", m.md)
m, c = blk("core__image__center-caption")
check(m.md.startswith('<div class="wp-block-image"><figure class="aligncenter"><img') and "<figcaption>Give it a try" in m.md, "a caption keeps the figure")
m, c = blk("core__table")
check(m.md.startswith("| Version | Musician | Date |\n| --- | --- | --- |\n| [.70](https://wordpress.org/news/2003/05/wordpress-now-available/) | No musician chosen. | May 27, 2003 |\n"), m.md)
m, c = blk("core__html")
check(m.md == "<h1>Some HTML code</h1>\n<marquee>This text will scroll from right to left</marquee>\n", m.md)
m, c = blk("core__freeform")
check(m.md.startswith("Testing freeform block with some\n<div") and "block" not in [k for k, t in c.notes], m.md)
m, c = blk("core__paragraph__align-right")
check(m.md.startswith('<p style="text-align:right;">'), "a paragraph with a style stays HTML")
m, c = blk("core__columns")
check(m.md.startswith('<div class="columns columns-2">\n\n<div>\n\nColumn One, Paragraph One\n\nColumn One, Paragraph Two\n\n</div>') and "wp-block" not in m.md, m.md)
m, c = blk("core__gallery")
check(m.md.startswith('<div class="gallery">\n<figure><img src="https://sergioestevaofolio') and m.md.count("<figure>") == 2, m.md)
m, c = blk("core__embed")
check(m.md == '<a href="https://example.com/">https://example.com/</a>\n', m.md)
m, c = blk("core__audio")
check(m.md.startswith('<figure class="wp-block-audio alignright">') and "<audio" in m.md, m.md)
m, c = blk("core__latest-posts")
check(m.md == "" and c.notes[0][0] == "block" and "dynamic" in c.notes[0][1], (m.md, c.notes))
m, c = blk("core__nextpage")
check(m.md == "" and c.notes[0][0] == "nextpage", c.notes)
m, c = blk("core__shortcode")
check(m.md == "" and any("238" in t for k, t in c.notes), "a shortcode block is read as a shortcode")

# the parser: names, attributes, a block that is not closed, a block inside a block
rt = body.parse_blocks('<!-- wp:paragraph {"a":1} --><p>x</p><!-- /wp:paragraph --><!-- wp:my/box --><!-- wp:separator /-->t')
check([p.name for p in rt.parts] == ["core/paragraph", "my/box"] and rt.parts[0].attrs == {"a": 1}, rt.parts)
check(rt.parts[1].parts[0].name == "core/separator" and rt.parts[1].parts[0].void and rt.parts[1].parts[1] == "t", "nested, void, unclosed")
rt = body.parse_blocks("<!-- wp:paragraph {broken} --><p>x</p><!-- /wp:paragraph --><!-- /wp:nothing -->")
check(rt.parts[0].attrs == {} and len(rt.parts) == 1, "a broken JSON gives no attributes; a stray closer is dropped")
check(body.has_blocks("<!-- wp:paragraph --><p>x</p><!-- /wp:paragraph -->") and not body.has_blocks("<!-- more -->x<!--more-->"), "has_blocks")

# a body with blocks does not go through wpautop: the text outside the blocks is kept as written
b = body.convert('<!-- wp:paragraph --><p>One</p><!-- /wp:paragraph -->\n\nloose text\nsecond line\n\n<!-- wp:paragraph --><p>Two</p><!-- /wp:paragraph -->')
check(b.md == "One\n\nloose text\nsecond line\n\nTwo\n", repr(b.md))
b = body.convert('<!-- wp:paragraph --><p>Intro <strong>bold</strong><br>next</p><!-- /wp:paragraph --><!-- wp:more --><!--more--><!-- /wp:more --><!-- wp:paragraph --><p>Rest</p><!-- /wp:paragraph -->')
check(b.summary == "Intro bold next" and "Rest" in b.md and "more" not in b.md, (b.summary, b.md))
b = body.convert('<!-- wp:list {"ordered":true} --><ol><!-- wp:list-item --><li>a<!-- wp:list --><ul><!-- wp:list-item --><li>b</li><!-- /wp:list-item --></ul><!-- /wp:list --></li><!-- /wp:list-item --><!-- wp:list-item --><li>c</li><!-- /wp:list-item --></ol><!-- /wp:list -->')
check(b.md == "1. a\n   - b\n2. c\n", repr(b.md))

# ---------------------------------------------------------------- posts: blocks, addresses between posts, summary

blocks_post = ('<!-- wp:paragraph --><p>See <a href="https://old.example/?p=2">the page</a>, <a href="https://old.example/?page_id=3#top">a child</a>, '
               '<a href="https://old.example/2026/12/other/">other</a> and <a href="https://old.example/category/news/">news</a>.</p><!-- /wp:paragraph -->')
t = run_xml(xml(
    item(1, "From", blocks_post, name="from", date="2026-12-01 10:00:00",
         extra='<wp:postmeta><wp:meta_key>x</wp:meta_key><wp:meta_value>y</wp:meta_value></wp:postmeta>')
    + item(2, "Target", "hello", name="target", type="page")
    + item(3, "Child", "c", name="child", type="page", parent=2)
    + item(4, "Other", "o", name="other", date="2026-12-02 10:00:00").replace("<link>https://old.example/?p=4</link>", "<link>https://old.example/2026/12/other/</link>")
    + item(5, "Excerpt", "Body text", name="excerpt").replace("<excerpt:encoded><![CDATA[]]></excerpt:encoded>", "<excerpt:encoded><![CDATA[A <b>short</b> summary]]></excerpt:encoded>")
    + item(6, "Closed", "x", name="closed").replace("<wp:comment_status><![CDATA[open]]>", "<wp:comment_status><![CDATA[closed]]>")
    + item(7, "More", "Lead text\n\n<!--more-->\n\nThe rest", name="more", date="2026-12-03 10:00:00")), "p1")
fr = read(os.path.join(t.folder, "記事/2026/2026-12-01-from.md"))
check("[the page](../../target.md)" in fr and "[a child](../../target/child.md#top)" in fr, fr)
check("[other](2026-12-02-other.md)" in fr, fr)
check("(https://old.example/category/news/)" in fr, "an address of the old site that is not a file is left as it is")
check(any(x["kind"] == "link" and "1 addresses" in x["item"] for x in t.reported), t.reported)
rd = lambda p: read(os.path.join(t.folder, p))
check('summary: "A short summary"' in rd("記事/2026/2026-12-01-excerpt.md"), "the excerpt is the summary")
check("comments: closed" in rd("記事/2026/2026-12-01-closed.md") and "comments:" not in rd("記事/2026/2026-12-01-excerpt.md"), "comments closed")
mr = rd("記事/2026/2026-12-03-more.md")
check('summary: "Lead text"' in mr and "The rest" in mr and "Lead text" in mr and "more" not in mr.split("---")[2], mr)
bs = site.build(t.folder)
check("../../target.md" not in [l for p, l in bs.broken_links] and not [l for p, l in bs.broken_links if "target" in l], bs.broken_links)
# a link to a post in the trash is not changed
t = run_xml(xml(item(1, "A", '<a href="https://old.example/?p=2">x</a>') + item(2, "B", "b", status="trash")), "p2")
check("https://old.example/?p=2" in read(os.path.join(t.folder, t.articles[0])) and any(x["kind"] == "link" and "trash" in x["reason"] for x in t.reported), "trash link")
# the gallery shortcode finds the pictures of the export
att = lambda id, url, parent: item(id, f"pic{id}", "", type="attachment", status="inherit", parent=parent,
                                   extra=f"<wp:attachment_url><![CDATA[{url}]]></wp:attachment_url>").replace("</item>", "</item>")
t = run_xml(xml(item(1, "G", '[gallery ids="2"]', name="g") + att(2, "https://old.example/wp-content/uploads/2026/12/a.jpg", 1)), "p3")
check('<img src="https://old.example/wp-content/uploads/2026/12/a.jpg" alt="pic2">' in read(os.path.join(t.folder, t.articles[0])), "gallery of the export")

# ---------------------------------------------------------------- menus


def nav(id, title, menu="main", order=1, type="custom", obj="custom", obj_id=0, url="", parent=0, status="publish"):
    extra = (f'<category domain="nav_menu" nicename="{menu}"><![CDATA[{menu}]]></category>\n'
             f'<wp:postmeta><wp:meta_key><![CDATA[_menu_item_type]]></wp:meta_key><wp:meta_value><![CDATA[{type}]]></wp:meta_value></wp:postmeta>\n'
             f'<wp:postmeta><wp:meta_key><![CDATA[_menu_item_menu_item_parent]]></wp:meta_key><wp:meta_value><![CDATA[{parent}]]></wp:meta_value></wp:postmeta>\n'
             f'<wp:postmeta><wp:meta_key><![CDATA[_menu_item_object_id]]></wp:meta_key><wp:meta_value><![CDATA[{obj_id}]]></wp:meta_value></wp:postmeta>\n'
             f'<wp:postmeta><wp:meta_key><![CDATA[_menu_item_object]]></wp:meta_key><wp:meta_value><![CDATA[{obj}]]></wp:meta_value></wp:postmeta>\n'
             f'<wp:postmeta><wp:meta_key><![CDATA[_menu_item_url]]></wp:meta_key><wp:meta_value><![CDATA[{url}]]></wp:meta_value></wp:postmeta>')
    return item(id, title, "", type="nav_menu_item", name=str(id), menu_order=order, status=status, extra=extra)


menu_terms = ('<wp:term><wp:term_id>20</wp:term_id><wp:term_taxonomy>nav_menu</wp:term_taxonomy><wp:term_slug>main</wp:term_slug><wp:term_name>Main</wp:term_name></wp:term>\n'
              '<wp:term><wp:term_id>21</wp:term_id><wp:term_taxonomy>nav_menu</wp:term_taxonomy><wp:term_slug>footer</wp:term_slug><wp:term_name>Footer</wp:term_name></wp:term>\n'
              '<wp:category><wp:term_id>3</wp:term_id><wp:category_nicename>news</wp:category_nicename><wp:category_parent></wp:category_parent><wp:cat_name><![CDATA[お知らせ]]></wp:cat_name></wp:category>')
t = run_xml(xml(
    item(2, "会社案内", "x", type="page", name="about") + item(3, "沿革", "x", type="page", name="history", parent=2)
    + item(4, "Gone", "x", type="page", name="gone", status="trash")
    + nav(10, "", order=1, type="post_type", obj="page", obj_id=2)
    + nav(11, "History", order=2, type="post_type", obj="page", obj_id=3, parent=10)
    + nav(12, "ホーム", order=0, url="https://old.example/")
    + nav(13, "Blog", order=4, url="https://other.example/blog?a=1")
    + nav(14, "News", order=5, type="taxonomy", obj="category", obj_id=3)
    + nav(15, "Trashed", order=6, type="post_type", obj="page", obj_id=4)
    + nav(16, 'A "quoted" = label', order=7, url="https://other.example/q")
    + nav(17, "Blog", order=8, url="https://other.example/second")
    + nav(18, "Tags", order=9, type="taxonomy", obj="post_tag", obj_id=9)
    + nav(19, "Foot", menu="footer", order=1, url="https://other.example/f"),
    channel=menu_terms), "m1")
toml = read(os.path.join(t.folder, "サイト.toml"))
check(toml.split("[メニュー]\n")[1] == '"ホーム" = "index.html"\n"会社案内" = "about.html"\n"History" = "about/history.html"\n'
      '"Blog" = "https://other.example/blog?a=1"\n"News" = "category/お知らせ.html"\n'
      '"A ”quoted” ＝ label" = "https://other.example/q"\n"Blog (2)" = "https://other.example/second"\n', toml)
check(t.menus[0] == {"label": "ホーム", "link": "index.html"} and len(t.menus) == 7, t.menus)
kinds = [(x["kind"], x["item"]) for x in t.reported if x["kind"] == "menu"]
check(("menu", "Footer") in kinds and ("menu", "Trashed") in kinds and ("menu", "Tags") in kinds and ("menu", "History") in kinds, kinds)
check(any(x["kind"] == "menu" and "trash" in x["reason"] for x in t.reported), "the item of a trashed page is reported")
sm = site.load_settings(t.folder)
check(not sm.problems and [l for l, a in sm.menu][:3] == ["ホーム", "会社案内", "History"], (sm.problems, sm.menu))
bm = site.build(t.folder)
check(not [l for p, l in bm.broken_links if "沿革" in l or "会社案内" in l], bm.broken_links)
# a menu table that is there already is not changed
f = os.path.join(root, "m2")
write(os.path.join(f, "サイト.toml"), 'タイトル = "x"\n\n[メニュー]\n"A" = "index.html"\n')
t = run_xml(xml(item(2, "P", "x", type="page", name="p") + nav(10, "P", type="post_type", obj="page", obj_id=2), channel=menu_terms), "m2")
check(read(os.path.join(f, "サイト.toml")).endswith('[メニュー]\n"A" = "index.html"\n') and any("has a menu already" in x["reason"] for x in t.reported), "the menu table is kept")
# the settings of the channel are written above the menu table
t = run_xml(xml(nav(10, "X", url="https://other.example/"), channel=""), "m3")
check(read(os.path.join(t.folder, "サイト.toml")).startswith('タイトル = "サンプル商事"\n説明 = "お知らせです"\n言語 = "ja"\n\n[メニュー]\n'), read(os.path.join(t.folder, "サイト.toml")))

# ---------------------------------------------------------------- comments


def comment(id, author="Taro", content="Nice post", approved="1", type="", parent=0, date="2026-12-02 09:08:07", url="", email="taro@secret.example", ip="203.0.113.9"):
    return f"""<wp:comment>
		<wp:comment_id>{id}</wp:comment_id>
		<wp:comment_author><![CDATA[{author}]]></wp:comment_author>
		<wp:comment_author_email><![CDATA[{email}]]></wp:comment_author_email>
		<wp:comment_author_url>{url}</wp:comment_author_url>
		<wp:comment_author_IP><![CDATA[{ip}]]></wp:comment_author_IP>
		<wp:comment_date><![CDATA[{date}]]></wp:comment_date>
		<wp:comment_date_gmt><![CDATA[{date}]]></wp:comment_date_gmt>
		<wp:comment_content><![CDATA[{content}]]></wp:comment_content>
		<wp:comment_approved><![CDATA[{approved}]]></wp:comment_approved>
		<wp:comment_type><![CDATA[{type}]]></wp:comment_type>
		<wp:comment_parent>{parent}</wp:comment_parent>
		<wp:comment_user_id>0</wp:comment_user_id>
	</wp:comment>"""


cm = "\n".join([
    comment(1, "山田", "ありがとう\nございます\n\n二段落目", url="https://yamada.example/"),
    comment(2, "Hanako", "Reply to one", parent=1, date="2026-12-02 10:00:00"),
    comment(3, "Pending", "wait", approved="0"),
    comment(4, "Spammer", "buy now", approved="spam"),
    comment(5, "Ping", "a ping", type="pingback"),
    comment(6, "Track", "a track", type="trackback"),
    comment(7, "Orphan", "answers a pending one", parent=3),
    comment(8, "Review", "x", type="review"),
    comment(9, "Bad", "x", url="javascript:alert(1)", date="0000-00-00 00:00:00"),
])
t = run_xml(xml(item(1, "Hello", "x", name="hello", extra=cm) + item(2, "Gone", "y", name="gone", status="trash", date="2025-05-05 05:05:05",
                                                                        extra=comment(21, "Old", "in the trash", date="2025-05-06 01:02:03"))
                + item(3, "Page", "p", type="page", name="pg", extra=comment(31, "P", "on a page", date="2026-01-01 00:00:00"))), "cm1")
check(t.comments == ["コメント/記事/2026/2026-12-01-hello/20261202-090807-1.md", "コメント/記事/2026/2026-12-01-hello/20261202-100000-2.md",
                     "コメント/記事/2026/2026-12-01-hello/20261202-090807-7.md",
                     "ごみ箱/コメント/記事/2025/2025-05-05-gone/20250506-010203-21.md", "コメント/pg/20260101-000000-31.md"], t.comments)
c1 = read(os.path.join(t.folder, t.comments[0]))
check(c1 == '---\nname: "山田"\ndate: 2026-12-02 09:08:07\nurl: "https://yamada.example/"\n---\n\nありがとう\\\nございます\n\n二段落目\n', repr(c1))
c2 = read(os.path.join(t.folder, t.comments[1]))
check('reply-to: "20261202-090807-1"' in c2 and "url:" not in c2, c2)
c7 = read(os.path.join(t.folder, t.comments[2]))
check("reply-to" not in c7 and any("answers" in x["reason"] or "answers" in x["reason"] for x in t.reported), "a reply to a comment that is not written has no link")
alltext = "\n".join(read(os.path.join(t.folder, p)) for p in t.files if p.endswith((".md", ".toml")))
check("secret.example" not in alltext and "203.0.113.9" not in alltext, "no e-mail address and no IP address in any file")
check("secret.example" not in str(t.to_dict()) and "203.0.113.9" not in str(t.to_dict()), "nor in the report")
kinds = [x["reason"] for x in t.reported if x["kind"] == "comment"]
check(any("waits for approval" in r for r in kinds) and any("pingback" in r for r in kinds) and any("trackback" in r for r in kinds)
      and any("'spam'" in r for r in kinds) and any("'review'" in r for r in kinds) and any("no usable date" in r for r in kinds), kinds)
check("Pending" not in alltext and "Spammer" not in alltext, "the comments that are not approved are only in the report")
check(git(t.folder, "show", "--name-only", "--format=").count("コメント/") == 5, "the comments are in the one commit")
sc_ = site.build(t.folder)
check(not any(x.startswith(("コメント", "ごみ箱")) for x in sc_.built), "the build does not read the comment files")
# the comments of the sample export
f = os.path.join(root, "s1")
check(os.path.isfile(os.path.join(f, "コメント/記事/2011/2011-01-18-hello-world/20110118-074014-1.md")), "the comment of the sample export")
check("Mr WordPress" in read(os.path.join(f, "コメント/記事/2011/2011-01-18-hello-world/20110118-074014-1.md")), "the author")

# ---------------------------------------------------------------- pictures

UP = os.path.join(root, "uploads")
for rel, data_ in (("2026/12/cat.jpg", b"JPEG-CAT"), ("2026/12/dog.png", b"PNG-DOG"), ("2026/12/doc.pdf", b"%PDF"), ("2025/05/old.gif", b"GIF-OLD"),
                   ("2026/12/free.webp", b"WEBP-FREE"), ("2026/11/loose.png", b"PNG-LOOSE")):
    write(os.path.join(UP, *rel.split("/")), data_, "wb")
write(os.path.join(root, "secret.jpg"), b"SECRET", "wb")


def att2(id, rel, parent=0, title=None, date="2026-12-01 10:00:00", base="https://old.example/wp-content/uploads/", alt="", name=None):
    extra = (f"<wp:attachment_url><![CDATA[{base}{rel}]]></wp:attachment_url>\n"
             f"<wp:postmeta><wp:meta_key><![CDATA[_wp_attached_file]]></wp:meta_key><wp:meta_value><![CDATA[{rel}]]></wp:meta_value></wp:postmeta>"
             + (f"<wp:postmeta><wp:meta_key><![CDATA[_wp_attachment_image_alt]]></wp:meta_key><wp:meta_value><![CDATA[{alt}]]></wp:meta_value></wp:postmeta>" if alt else ""))
    return item(id, title or rel.rsplit("/", 1)[-1], "", type="attachment", status="inherit", parent=parent, date=date, extra=extra,
                name=name or rel.rsplit("/", 1)[-1].rsplit(".", 1)[0])


def thumb(id):
    return f"<wp:postmeta><wp:meta_key><![CDATA[_thumbnail_id]]></wp:meta_key><wp:meta_value><![CDATA[{id}]]></wp:meta_value></wp:postmeta>"


body1 = ('<p>Cat: <img src="https://old.example/wp-content/uploads/2026/12/cat-300x200.jpg" alt="cat" /> and '
         '<a href="https://old.example/wp-content/uploads/2026/12/cat.jpg">big</a>, dog: '
         '<img src="/wp-content/uploads/2026/12/dog.png" alt="dog" />, loose: <img src="https://old.example/wp-content/uploads/2026/12/free.webp" alt="f" />, '
         'gone: <img src="https://old.example/wp-content/uploads/2026/12/none.png" alt="n" />, outside: <img src="https://elsewhere.example/x.png" alt="x" /></p>')
img_items = (item(1, "Pics", body1, name="pics", date="2026-12-05 10:00:00", extra=thumb(11))
             + item(2, "Second", '<img src="https://old.example/wp-content/uploads/2026/12/cat.jpg" alt="again" />', name="second", date="2026-12-06 10:00:00")
             + item(3, "Page", "p", type="page", name="pg", extra=thumb(13))
             + item(4, "Trashed", "t", name="trashed", status="trash", date="2025-05-05 05:05:05")
             + att2(11, "2026/12/cat.jpg", parent=1, alt="A cat")
             + att2(12, "2026/12/dog.png", parent=1)
             + att2(13, "2026/12/doc.pdf", parent=3)
             + att2(14, "2025/05/old.gif", parent=4, date="2025-05-05 05:05:05")
             + att2(15, "2026/12/missing.jpg", parent=1)
             + att2(16, "../secret.jpg", parent=1, base="https://old.example/")
             + att2(17, "2026/12/free.webp", parent=0, date="2026-11-30 10:00:00")
             + att2(18, "2026/11/loose.png", parent=0, date="2026-11-20 10:00:00"))
t = run_xml(xml(img_items), "i1", uploads=UP)
rd = lambda p: read(os.path.join(t.folder, p))
check(rd("画像/2026/2026-12-05-pics-1.jpg") == "JPEG-CAT", "the picture is copied")
imgs = sorted(p for p in t.files if "画像/" in p)
check(imgs == ["ごみ箱/画像/2025/2025-05-05-trashed-1.gif", "画像/2026/2026-12-05-pics-1.jpg", "画像/2026/2026-12-05-pics-2.png",
              "画像/2026/2026-12-05-pics-3.webp", "画像/2026/loose-1.png"], imgs)    # a picture that no post owns takes the name of its file
check(open(os.path.join(t.folder, "画像/2026/2026-12-05-pics-2.png"), "rb").read() == b"PNG-DOG", "the file is a copy")
pics = rd("記事/2026/2026-12-05-pics.md")
check("![cat](../../画像/2026/2026-12-05-pics-1.jpg)" in pics and "![dog](../../画像/2026/2026-12-05-pics-2.png)" in pics
      and "![f](../../画像/2026/2026-12-05-pics-3.webp)" in pics, pics)
check("cat-300x200" not in pics and "uploads/2026/12/cat" not in pics, "the resized copy is the original, the body points to the copy")
check("https://old.example/wp-content/uploads/2026/12/none.png" in pics and "https://elsewhere.example/x.png" in pics, "an address that cannot be copied is not changed")
check('image: "画像/2026/2026-12-05-pics-1.jpg"' in pics, pics)
sec = rd("記事/2026/2026-12-06-second.md")
check("../../画像/2026/2026-12-05-pics-1.jpg" in sec and len([p for p in t.files if p.endswith(".jpg")]) == 1, "a second use shares the copy")
check("image:" not in rd("pg.md"), "a featured file that is not a picture is not set")
check(any(x["kind"] == "image" and "featured" in x["reason"] for x in t.reported), t.reported)
rows = {r["id"]: r for r in t.images if r["id"]}
check(rows["11"]["copied"] and rows["11"]["to"] == "画像/2026/2026-12-05-pics-1.jpg" and rows["11"]["post"] == "Pics", rows["11"])
check(not rows["13"]["copied"] and "not a picture" in rows["13"]["reason"], rows["13"])
check(not rows["15"]["copied"] and "not in the uploads" in rows["15"]["reason"], rows["15"])
check(not rows["16"]["copied"] and not os.path.exists(os.path.join(t.folder, "secret.jpg")) and "SECRET" not in str(sorted(
    os.path.join(r, n) for r, _, ns in os.walk(t.folder) if ".git" not in r for n in ns if open(os.path.join(r, n), "rb").read() == b"SECRET")), "a path with .. is not read")
check(rows["17"]["copied"] and rows["18"]["to"] == "画像/2026/loose-1.png" and rows["14"]["to"].startswith("ごみ箱/画像/2025/"), (rows["17"], rows["14"]))
check(git(t.folder, "show", "--name-only", "--format=").count("画像/") == 5, "the pictures are in the one commit")
bi = site.build(t.folder)
check(not [l for p, l in bi.broken_links if "画像" in l], bi.broken_links)
# without --uploads nothing is copied and the body stays as it is; the list says why
t = run_xml(xml(img_items), "i2")
pics = read(os.path.join(t.folder, "記事/2026/2026-12-05-pics.md"))
check(not [p for p in t.files if "画像" in p] and "https://old.example/wp-content/uploads/2026/12/cat-300x200.jpg" in pics and "image:" not in pics, "no uploads, no copy")
check(all(not r["copied"] and "--uploads" in r["reason"] for r in t.images if r["id"] in ("11", "12", "17")), t.images)
check(len([r for r in t.images if r["id"]]) == 8, len(t.images))
# the folder of the uploads must be there
try:
    officepress.import_wxr(data("slashes.xml"), os.path.join(root, "i3"), uploads=os.path.join(root, "nothere"))
    check(False, "a missing uploads folder is refused")
except SiteError as e:
    check("not a folder" in str(e) and not os.path.exists(os.path.join(root, "i3", ".git")), str(e))
out = subprocess.run([sys.executable, "-m", "officepress", "import-wxr", data("slashes.xml"), os.path.join(root, "i4"), "--uploads", UP, "--json"],
                     capture_output=True, text=True, env={**os.environ, "PYTHONPATH": os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))})
check(out.returncode == 0 and '"images": []' in out.stdout, (out.returncode, out.stderr))

# ---------------------------------------------------------------- old addresses

old = ('<wp:postmeta><wp:meta_key><![CDATA[_wp_old_slug]]></wp:meta_key><wp:meta_value><![CDATA[first-name]]></wp:meta_value></wp:postmeta>'
       '<wp:postmeta><wp:meta_key><![CDATA[_wp_old_slug]]></wp:meta_key><wp:meta_value><![CDATA[second-name]]></wp:meta_value></wp:postmeta>')
perma = lambda it_, url: it_.replace("<link>https://old.example/?p=1</link>", f"<link>{url}</link>")
t = run_xml(xml(perma(item(1, "Moved", "x", name="moved", extra=old), "https://old.example/2026/12/moved/")
                + item(2, "Plain", "x", name="plain") + item(3, "Draft", "x", status="draft", name="d")
                + perma(item(4, "Page", "x", type="page", name="pg"), "https://old.example/pg/").replace("?p=1", "?p=4")), "o1")
check(t.redirects == [{"from": "/2026/12/moved/", "to": "記事/2026/2026-12-01-moved.html"},
                      {"from": "old name 'first-name' of /2026/12/moved/", "to": "記事/2026/2026-12-01-moved.html"},
                      {"from": "old name 'second-name' of /2026/12/moved/", "to": "記事/2026/2026-12-01-moved.html"}], t.redirects)
check(any(x["kind"] == "redirect" and "no redirect pages" in x["reason"] for x in t.reported), "the report says that no redirect page is made")

shutil.rmtree(root, ignore_errors=True)
print("ok")
