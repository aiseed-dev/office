# Comments: the cases of WordPress's Comment_SubmissionAndInsertion_Test.php,
# Comment_CheckComment_Test.php, Comment_WpCheckCommentDisallowedList_Test.php and
# wpAllowComment.php (the pingback, password, private and login cases have nothing to test
# here). By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_wp_comment.py
import json
import os
import shutil
import subprocess
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-comment-")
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


s = os.path.join(root, "site")
os.makedirs(s)
git(s, "init", "-q", "-b", "main")
site.set_writer(s, "山田", "y@example.com")
NOW = "2026-12-24 12:00"
write(s, "a.md", "---\ntitle: a\ndate: 2026-12-01\n---\n\n本文\n")
write(s, "closed.md", "---\ntitle: c\ndate: 2026-12-01\ncomments: closed\n---\n\nx\n")
write(s, "draft.md", "---\ntitle: d\ndate: 2026-12-01\ndraft: true\n---\n\nx\n")
write(s, "future.md", "---\ntitle: f\ndate: 2027-01-01\n---\n\nx\n")
write(s, "page.md", "---\ntitle: p\n---\n\nx\n")
write(s, "open-page.md", "---\ntitle: p2\ncomments: open\n---\n\nx\n")
write(s, "gone.md", "---\ntitle: g\ndate: 2026-12-01\n---\n\nx\n")
write(s, "サイト.toml", 'タイトル = "試し"\n')
git(s, "add", "-A")
git(s, "commit", "-q", "-m", "first")
site.trash(s, "gone.md")


def sub(**kw):
    d = {"id": "n", "article": "a.md", "name": "客", "email": "kyaku@example.com", "content": "よい記事です。",
         "date": "2026-12-24 10:00:00"}
    d.update(kw)
    return d


def code(queue=None, manager=False, **kw):
    return site.check_submission(s, sub(**kw), queue, manager, now=site._parse_date(NOW))


check(code() == "", code())
check(code(article="none.md") == "comment_id_not_found", "no post")
check(code(article="closed.md") == "comment_closed", "closed")
check(code(article="page.md") == "comment_closed", "a fixed page is closed by default")
check(code(article="open-page.md") == "", "unless it says open")
check(code(article="gone.md") == "comment_on_trash", "trash")
check(code(article="draft.md") == "comment_on_draft", "draft")
check(code(article="future.md") == "comment_on_draft", "scheduled")
check(code(name="") == "require_name_email" and code(email=" ") == "require_name_email", "required")
for bad in ("a", "a@b", "a b@example.com"):
    check(code(email=bad) == "require_valid_email", bad)
check(code(content="  ") == "require_valid_comment", "empty")
# the four limits, in bytes
check(code(name="a" * 245) == "" and code(name="a" * 246) == "comment_author_column_length", "name")
check(code(name="あ" * 82) == "comment_author_column_length", "bytes, not letters")
check(code(email="a" * 89 + "@example.com") == "comment_author_email_column_length", "email")
check(code(url="h" * 201) == "comment_author_url_column_length", "url")
check(code(content="a" * 65525) == "" and code(content="a" * 65526) == "comment_content_column_length", "content")
check(code(parent="zzz") == "comment_reply_to_unapproved_comment", "no parent")
check(code([sub(id="p", status="pending")], parent="p") == "comment_reply_to_unapproved_comment", "pending parent")
check(code([sub(id="p", status="approved", date="2026-12-23 00:00:00")], parent="p") == "", "approved parent")
# duplicates (wpAllowComment.php: another e-mail is not a duplicate)
old = sub(id="o", date="2026-12-23 00:00:00", status="approved")
check(code([old]) == "comment_duplicate", "duplicate")
check(code([old], email="other@example.com") == "", "another address")
check(code([dict(old, status="trash")]) == "", "a trashed one does not count")
# flood: within 15 seconds from the same address or IP, not for a moderator
last = sub(id="l", content="前の", date="2026-12-24 09:59:50", ip="10.0.0.1")
check(code([last]) == "comment_flood", "same e-mail")
check(code([last], email="x@example.com", ip="10.0.0.1") == "comment_flood", "same IP")
check(code([last], manager=True) == "", "a moderator")
check(code([last], date="2026-12-24 10:00:05") == "", "15 seconds later")

# the settings turn requirements off
write(s, "サイト.toml", "名前とメールを必須 = false\nコメント = \"closed\"\n")
check(code(article="open-page.md", name="", email="") == "", "not required")
check(code(article="a.md") == "comment_closed", "closed by the setting")
write(s, "サイト.toml", "コメントを閉じる日数 = 14\n")
check(code() == "comment_closed", "an old article")


def judge(queue=None, manager=False, **kw):
    return site.judge(s, sub(**kw), queue, manager)


write(s, "サイト.toml", 'タイトル = "試し"\n')
known = [sub(id="k", status="approved", date="2026-12-01 00:00:00", content="前に")]
# previously approved (name and e-mail)
check(judge() == "pending" and judge(known) == "approved", "previously approved")
check(judge(known, email="x@example.com") == "pending", "the name alone is not enough")
check(judge(manager=True) == "approved", "a moderator")
# links: 2 or more wait
check(judge(known, content='<a href="http://a">a</a> と <a href="http://b">b</a>') == "pending", "two links")
check(judge(known, content="http://example.com/ だけ") == "approved", "one address")
check(judge(known, content="http://a.example/ http://b.example/") == "pending", "two addresses")
write(s, "サイト.toml", '''保留の語 = """
カジノ
SPAM-word
192.168.0
"""
禁止の語 = ["ひどい語", "bad.example"]
コメントは全部承認する = false
''')
check(judge(known, content="かじの ではなくカジノです") == "pending", "non-Latin word")
check(judge(known, content="a spam-WORD here") == "pending", "case does not matter")
check(judge(known, ip="192.168.0.5") == "pending", "the IP address")
for kw in ({"content": "とてもひどい語です"}, {"content": "ひど<b></b>い語"}, {"name": "ひどい語"},
           {"url": "http://bad.example/x"}, {"content": '<a href="http://bad.example">x</a>'}):
    check(judge(known, **kw) == "trash", kw)
write(s, "サイト.toml", "コメントは全部承認する = true\n前に承認した人は承認 = false\n")
check(judge(known) == "pending", "all wait")
write(s, "サイト.toml", "前に承認した人は承認 = false\nコメントのリンクの上限 = 0\n")
check(judge(content="http://a.example/ http://b.example/") == "approved", "no link limit")
write(s, "サイト.toml", 'タイトル = "試し"\n')

# the queue file, approval, the pages
q = os.path.join(root, "queue.json")
queue = [sub(id="1", url="https://example.com/", content="一つ目\n二行目\n\n<script>alert(1)</script> https://example.org/x。"),
         sub(id="2", name="返事の人", email="h@example.com", parent="1", content="返事です", date="2026-12-24 10:01:00"),
         sub(id="3", article="draft.md", date="2026-12-24 10:02:00"),
         sub(id="4", url="javascript:alert(1)", name="<b>x</b>", content="---\n[y](javascript:alert(1))", date="2026-12-24 10:03:00")]
with open(q, "w", encoding="utf-8") as fh:
    json.dump(queue, fh, ensure_ascii=False)
items = site.review_comments(s, q, now=site._parse_date(NOW))
check([(i["id"], i["state"], i["decided"]) for i in items] ==
      [("1", "pending", False), ("2", "rejected", False), ("3", "rejected", False), ("4", "pending", False)], items)
check(not there(s, "コメント"), "looking writes nothing")
try:
    site.moderate_comment(s, q, "2", "approved")
    check(False, "the comment it answers first")
except site.SiteError:
    pass
r = site.moderate_comment(s, q, "1", "approved")
check(r["status"] == "done" and r["file"] == "コメント/a/20261224-100000-1.md" and r["commit"], r)
text = read(s, r["file"]).decode()
check("example.com/" in text and "kyaku@" not in text, "no e-mail in the file: " + text)
check(site.moderate_comment(s, q, "1", "approved")["status"] == "nothing", "once")
check(site.moderate_comment(s, q, "2", "approved")["status"] == "done", "reply")
check(site.moderate_comment(s, q, "4", "approved")["status"] == "done", "odd text")
check(git(s, "status", "--porcelain", "--", ".", ":(exclude)公開") == "", "recorded")
rep = site.build(s, now=site._parse_date(NOW))
page = read(s, "公開/a.html").decode()
said = page.split('<section class="comments">')[1]
check("<script>" not in page and "&lt;script&gt;" in said, said)
check('href="javascript' not in page and "&lt;b&gt;x&lt;/b&gt;" in said, said)
check('<a href="https://example.org/x" rel="nofollow ugc">https://example.org/x</a>。' in said, said)
check("一つ目<br>\n二行目" in said and said.index("返事です") < said.index("</ol>\n</li>"), "a reply is inside: " + said)
check("コメント" not in read(s, "公開/feed.xml").decode() and "kyaku@" not in page, "not in the feed")
# the depth of replies
write(s, "サイト.toml", "返信の深さ = 1\n")
site.build(s)
check(read(s, "公開/a.html").decode().count("<ol") == 1, "no nesting at depth 1")
os.remove(os.path.join(s, "サイト.toml"))
write(s, "サイト.toml", 'タイトル = "試し"\n')
# taking an approval back removes the file
r = site.moderate_comment(s, q, "1", "spam")
check(r["status"] == "done" and not there(s, "コメント/a/20261224-100000-1.md") and r["commit"], r)
site.build(s)
check("返事です" in read(s, "公開/a.html").decode(), "the reply stays")
# the article moves: its comments and the queue still find it
site.rename_page(s, "a.md", "b")
check(there(s, "コメント/b/20261224-100100-2.md"), "comments moved")
check(site.moderate_comment(s, q, "1", "approved")["file"].startswith("コメント/b/"), "a former name")
# the queue must not be inside the site
shutil.copy(q, os.path.join(s, "q.json"))
try:
    site.review_comments(s, os.path.join(s, "q.json"))
    check(False, "inside the site")
except site.SiteError:
    pass
os.remove(os.path.join(s, "q.json"))
for bad in ("{}", "[1]", '[{"a": 1}]', '[{"id": 1}, {"id": "1"}]', "x"):
    with open(os.path.join(root, "bad.json"), "w") as fh:
        fh.write(bad)
    try:
        site.review_comments(s, os.path.join(root, "bad.json"))
        check(False, "refused: " + bad)
    except site.SiteError:
        pass

env = dict(os.environ, PYTHONPATH=os.path.dirname(os.path.dirname(os.path.abspath(site.__file__))))


def cli(*a):
    p = subprocess.run([sys.executable, "-P", "-m", "officepress", *a, "--json"], capture_output=True, text=True,
                       encoding="utf-8", env=env)
    check(p.returncode == 0, (a, p.stdout, p.stderr))
    return json.loads(p.stdout)


check(len(cli("comments", s, q)) == 4, "comments")
check(cli("comment", s, q, "2", "pending")["state"] == "pending", "comment")

shutil.rmtree(root, ignore_errors=True)
print("comments: ok")
