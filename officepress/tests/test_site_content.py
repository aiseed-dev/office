# Revisions (WordPress: revisions.php), the list of pictures, nested menus and the remaining
# keys of the settings. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_content.py
import json
import os
import shutil
import subprocess
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-content-")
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
site.set_writer(s, "山田", "y@example.com")
A = "記事/2026/2026-12-01-a.md"
one = "---\ntitle: a\ndate: 2026-12-01\n---\n\n第一段落。\n\n第二段落。\n\n第三段落。\n"
two = one.replace("第二段落。", "第二段落を直しました。") + "\n足した段落。\n"
write(s, A, one)


def save():
    r = site.save_draft(s)
    check(r.status in ("saved", "nothing"), r)
    return r


save()
write(s, A, two)
save()
# WordPress test_revision_dont_save_revision_if_unchanged
save()
h = site.history(s, A)
check(len(h) == 2, h)
first = h[-1]["commit"]
d = site.diff(s, A, first)
check(d["changed"] == 2 and [p["kind"] for p in d["parts"]] == ["same", "changed", "same", "added"], d)
check(d["parts"][1] == {"kind": "changed", "old": "第二段落。", "new": "第二段落を直しました。"}, d["parts"][1])
check(site.diff(s, A, first, h[0]["commit"])["parts"] == d["parts"], "two commits")
check(site.diff(s, A, h[0]["commit"])["changed"] == 0, "no difference")

# back to the first version, with an unsaved edit that must not be lost
write(s, A, two + "\n保存していない段落。\n")
r = site.restore_version(s, A, first[:10])
check(r["status"] == "restored" and read(s, A) == one.encode(), r)
h = site.history(s, A)
check(len(h) == 4, h)
check(site.diff(s, A, h[1]["commit"])["parts"][-1]["old"].endswith("保存していない段落。"), "the edit is in the history")
check(site.restore_version(s, A, first)["status"] == "nothing", "already so")
for bad in ("0000000000", "abc", ""):
    try:
        site.restore_version(s, A, bad)
        check(False, "no such version " + bad)
    except site.SiteError:
        pass
# a version from before a rename
B = site.rename_page(s, A, "b")["path"]
r = site.restore_version(s, B, h[1]["commit"])
check(r["status"] == "restored" and "保存していない".encode() in read(s, B), r)
check(git(s, "status", "--porcelain", "--", B) == "", "recorded")

# a new page that reads like another one does not get its history (git log --follow would give it)
like = "".join(f"同じ形の行 {i}\n\n" for i in range(12))
write(s, "x.md", "---\ntitle: x\n---\n\n" + like)
save()
write(s, "x.md", "---\ntitle: x\n---\n\n" + like + "x の追記\n")
save()
write(s, "y.md", "---\ntitle: y\n---\n\n" + like + "x の追記\n")
save()
check([e["files"] for e in site.history(s, "y.md")] == [["y.md"]], site.history(s, "y.md"))
check(len(site.history(s, "x.md")) == 2, "the older page keeps its own")
os.remove(os.path.join(s, "x.md"))
os.remove(os.path.join(s, "y.md"))
save()

# pictures: who uses them
write(s, "画像/2026/used.png", PNG)
write(s, "画像/2026/unused.png", PNG)
write(s, "画像/logo 1.png", PNG)
write(s, "画像/notes.txt", "x")
write(s, "p.md", "---\ntitle: p\n---\n\n![](画像/2026/used.png)\n\n`![x](画像/2026/unused.png)`\n")
write(s, "q.adoc", "= q\n\nimage::画像/2026/used.png[q]\n")
write(s, "デザイン/ページ.html", '<html><head></head><body><img src="画像/logo%201.png" alt="">{本文}{日付}</body></html>\n')
got = {i["path"]: (sorted(i["used_by"]), i["in_design"]) for i in site.list_images(s)}
check(got == {"画像/2026/used.png": (["p.md", "q.adoc"], False), "画像/2026/unused.png": ([], False),
              "画像/logo 1.png": ([], True)}, got)
rep = site.build(s)
check(rep.no_alt == [("p.md", "画像/2026/used.png")], rep.no_alt)
shutil.rmtree(os.path.join(s, "デザイン"))

# nested menus, a second menu, the date format, hidden from search engines
write(s, "会社.md", "---\ntitle: 会社\n---\nx\n")
write(s, "docs/価格表.pdf", "pdf")
write(s, "サイト.toml", '''日付の書式 = "%Y年%m月%d日"
検索エンジンに載せる = false

[メニュー]
"ホーム" = "index.html"
"会社 案内" = "会社.md"
"無い" = "none.md"

[メニュー."会社 案内"]
"価格" = "docs/価格表.pdf"
"一覧" = "archive.html"

[メニュー2]
"お問い合わせ" = "会社.md#tel"
"外" = "https://example.com/"
''')
rep = site.build(s)
check(rep.broken_links == [("サイト.toml", "none.md")] and not rep.warnings[1:], (rep.broken_links, rep.warnings))
top = read(s, "公開/index.html").decode()
check('<span class="menu-item"><a href="%E4%BC%9A%E7%A4%BE.html">会社 案内</a><span class="sub-menu">' in top, top)
check('<nav class="site-nav2"><a href="%E4%BC%9A%E7%A4%BE.html#tel">お問い合わせ</a>' in top, top)
check("2026年12月01日" in top and 'content="noindex"' in top, top)
check(there(s, "公開/docs/価格表.pdf") and read(s, "公開/robots.txt") == b"User-agent: *\nDisallow: /\n", "files")
page = read(s, "公開/" + B[:-3] + ".html").decode()
check('datetime="2026-12-01">2026年12月01日<' in page, page)
# the same menus through a design
write(s, "デザイン/ページ.html", '<html><head></head><body><nav>{メニュー}</nav>\n<ul><li><a href="{メニュー.リンク}">{メニュー.ラベル}</a>'
                              '{メニュー.下の項目}</li></ul>\n<footer>{メニュー2}</footer>{本文}</body></html>\n')
rep = site.build(s)
top = read(s, "公開/index.html").decode()
check(rep.unknown_marks == [] and top.count("sub-menu") == 2 and "お問い合わせ</a>" in top and "noindex" in top,
      (rep.unknown_marks, top))
# back to being listed: robots.txt goes away
shutil.rmtree(os.path.join(s, "デザイン"))
write(s, "サイト.toml", "日付の書式 = \"x\"\n検索エンジンに載せる = true\n[メニュー.無い]\n\"a\" = \"index.html\"\n")
rep = site.build(s)
check(not there(s, "公開/robots.txt") and "noindex" not in read(s, "公開/index.html").decode(), "listed again")
check(sum("日付の書式" in w or "メニュー.無い" in w for w in rep.warnings) == 2, rep.warnings)

# the command line
env = dict(os.environ, PYTHONPATH=os.path.dirname(os.path.dirname(os.path.abspath(site.__file__))))


def cli(*a):
    p = subprocess.run([sys.executable, "-P", "-m", "officepress", *a, "--json"], capture_output=True, text=True,
                       encoding="utf-8", env=env)
    check(p.returncode == 0, (a, p.stdout, p.stderr))
    return json.loads(p.stdout)


save()
h = cli("history", s, "--path", B)
check(cli("diff", s, B, h[1]["commit"])["changed"] >= 1, "diff")
check(cli("restore-version", s, B, h[1]["commit"])["status"] == "restored", "restore-version")
check(any(i["path"] == "画像/2026/unused.png" for i in cli("images", s)), "images")

shutil.rmtree(root, ignore_errors=True)
print("content: ok")
