# The trash (`ごみ箱/`): the cases of WordPress's wpTrashPost.php and wpUntrashPost.php, and
# what files add to them (pictures, comments, git). By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_wp_trash.py
import json
import os
import shutil
import subprocess
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-trash-")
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


PNG = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000001000000010806000000"
                    "1f15c4890000000d49444154789c6360000002000001e221bc330000000049454e44ae426082")

s = os.path.join(root, "site")
os.makedirs(s)
git(s, "init", "-q", "-b", "main")
A = "記事/2026/2026-12-01-春の 案内.md"
B = "記事/2026/2026-12-02-b.md"
write(s, "画像/2026/own.png", PNG)
write(s, "画像/2026/shared.png", PNG + b"x")
write(s, "画像/2026/日本 語.png", PNG + b"y")
write(s, A, '---\ntitle: 春の案内\ndate: 2026-12-01\n---\n\n![a](<../../画像/2026/own.png>)\n'
            '![b](../../画像/2026/shared.png)\n<img src="../../%E7%94%BB%E5%83%8F/2026/日本%20語.png" alt="c">\n')
write(s, B, "---\ntitle: B\ndate: 2026-12-02\n---\n\n![b](../../画像/2026/shared.png)\n")
write(s, "コメント/記事/2026/2026-12-01-春の 案内/20261203-100000-1.md", "---\nname: 客\n---\nよい\n")
write(s, "会社.adoc", "= 会社\n\n本文です。\n")
write(s, "連絡.html", "<html><head><title>連絡</title></head><body><p>電話</p></body></html>\n")
write(s, "plain.adoc", "題の無い本文です。\n")

# the writer's name is asked before anything is moved
r = site.trash(s, A)
check(r["status"] == "needs_name" and there(s, A), r)
site.set_writer(s, "山田 花子", "hanako@example.com")
git(s, "add", "-A")
git(s, "commit", "-q", "-m", "first")
before_b = read(s, B)
orig = read(s, A)
# an unsaved edit of another file stays unsaved, and is not swept into the commit
write(s, B, before_b.decode() + "edit\n")
write(s, "memo.txt", "not recorded\n")
r = site.trash(s, A)
check(r["status"] == "trashed" and r["commit"], r)
check(r["to"] == "ごみ箱/" + A and not there(s, A) and read(s, r["to"]) == orig, r)
check(there(s, "ごみ箱/画像/2026/own.png") and not there(s, "画像/2026/own.png"), "its own picture goes with it")
check(there(s, "画像/2026/shared.png"), "a picture another article uses stays")
check(there(s, "ごみ箱/画像/2026/日本 語.png"), "a percent-written Japanese path is found")
check(there(s, "ごみ箱/コメント/記事/2026/2026-12-01-春の 案内/20261203-100000-1.md"), "comments go with it")
st = git(s, "status", "--porcelain", "-uall", "--", ".", ":(exclude)公開")
check(sorted(l[:2] + l[3:].strip('"') for l in st.splitlines()) == [" M" + B, "??memo.txt"], st)
log = git(s, "show", "--name-status", "-M", "--format=", "HEAD")
check(all(l.startswith("R100\t") for l in log.splitlines()) and len(log.splitlines()) == 4, log)

# the build does not read the trash, and the page leaves the output
rep = site.build(s)
check(not any("春の" in b or "ごみ箱" in b for b in rep.built), rep.built)
items = site.trash_list(s)
check([(i["original"], i["title"], i["by"]) for i in items] == [(A, "春の案内", "山田 花子")], items)
try:
    site.trash(s, r["to"])
    check(False, "a page of the trash is not trashed again")
except site.SiteError:
    pass
for bad in ("../x.md", "/etc/passwd", "サイト.toml", "画像/2026/shared.png"):
    try:
        site.trash(s, bad)
        check(False, "refused: " + bad)
    except site.SiteError:
        pass

# WordPress: wp_untrash_post gives a draft
r2 = site.restore(s, r["to"])
check(r2["status"] == "restored" and r2["path"] == A, r2)
check(read(s, A) == orig.replace(b"2026-12-01\n---", b"2026-12-01\ndraft: true\n---"), read(s, A))
check(there(s, "画像/2026/own.png") and there(s, "画像/2026/日本 語.png"), "pictures come back")
check(there(s, "コメント/記事/2026/2026-12-01-春の 案内/20261203-100000-1.md") and not there(s, "ごみ箱"), "comments")
st = git(s, "status", "--porcelain", "-uall", "--", ".", ":(exclude)公開")
check(len(st.splitlines()) == 2, st)

# the name is taken: -2, and the comments follow
site.trash(s, A)
write(s, A, "---\ntitle: new one\ndate: 2026-12-01\n---\n")
r3 = site.restore(s, A)
check(r3["path"] == A[:-3] + "-2.md", r3)
check(there(s, "コメント/記事/2026/2026-12-01-春の 案内-2/20261203-100000-1.md"), r3)
check(read(s, A).startswith(b"---\ntitle: new one"), "the page that took the name is untouched")
# the same name twice in the trash
site.trash(s, A)
write(s, A, "x\n")
r4 = site.trash(s, A)          # not recorded yet
check(r4["to"] == "ごみ箱/" + A[:-3] + "-2.md", r4)

# adoc, adoc without a title, html: restored as drafts
for rel in ("会社.adoc", "plain.adoc", "連絡.html"):
    site.trash(s, rel)
    got = site.restore(s, rel)["path"]
    rep = site.build(s)
    check(rel in rep.skipped_drafts, (rel, read(s, got), rep.skipped_drafts))
check(read(s, "会社.adoc") == "= 会社\n:draft: true\n\n本文です。\n".encode(), read(s, "会社.adoc"))
# CRLF keeps CRLF
write(s, "crlf.md", "---\r\ntitle: c\r\n---\r\nbody")
site.trash(s, "crlf.md")
site.restore(s, "crlf.md")
check(read(s, "crlf.md") == b"---\r\ntitle: c\r\ndraft: true\r\n---\r\nbody", read(s, "crlf.md"))

# emptying asks first, and says how many articles
r = site.empty_trash(s)
check(r["status"] == "confirm" and r["articles"] == 2 and there(s, "ごみ箱/" + A), r)


def cli(*a):
    env = dict(os.environ, PYTHONPATH=os.path.dirname(os.path.dirname(os.path.abspath(site.__file__))))
    p = subprocess.run([sys.executable, "-P", "-m", "officepress", *a, "--json"], capture_output=True, text=True,
                       encoding="utf-8", env=env)
    return p.returncode, json.loads(p.stdout)


rc, j = cli("trash-list", s)
check(rc == 0 and len(j) == 2, (rc, j))
rc, j = cli("trash-empty", s)
check(rc == 3 and j["status"] == "confirm" and j["articles"] == 2, (rc, j))
rc, j = cli("trash-empty", s, "--yes")
check(rc == 0 and j["status"] == "emptied" and not there(s, "ごみ箱"), (rc, j))
check(git(s, "ls-files", "ごみ箱").strip() == "", "the removal is recorded")
check(site.empty_trash(s)["status"] == "nothing", "nothing left")
rc, j = cli("trash", s, "会社.adoc")
check(rc == 0 and j["to"] == "ごみ箱/会社.adoc", (rc, j))
rc, j = cli("restore", s, "会社.adoc")
check(rc == 0 and j["path"] == "会社.adoc", (rc, j))

# a picture number that is held in the trash is not given out again
write(s, "c.md", "---\ntitle: c\ndate: 2026-12-05\n---\n")
write(s, "pic.png", PNG)
first = site.add_image(s, "c.md", os.path.join(s, "pic.png"))["path"]
site.trash(s, "c.md")
write(s, "c.md", "---\ntitle: c2\ndate: 2026-12-05\n---\n")
second = site.add_image(s, "c.md", os.path.join(s, "pic.png"))["path"]
check(first != second, (first, second))

# a folder without git: the files move, nothing else
plain = os.path.join(root, "plain")
write(plain, "a.md", "---\ntitle: a\n---\n")
check(site.trash(plain, "a.md")["status"] == "trashed" and there(plain, "ごみ箱/a.md"), "no git")
site.restore(plain, "a.md")
check(b"draft: true" in read(plain, "a.md"), "no git restore")

shutil.rmtree(root, ignore_errors=True)
print("trash: ok")
