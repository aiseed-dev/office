# Tests of the site app's operations (`officepress`: new article, list, save, resolve,
# publish, history, first setup). Run by tests/python_smoke.rs. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_ops.py
# The server is a bare repository on the local file system. The ssh part runs only when
# OFFICEWORK_SSH_TEST=1 (it starts a scratch sshd on 127.0.0.1, like face/tests/sftp_server.rs).
import json
import os
import shutil
import subprocess
import sys
import tempfile
import types

root = tempfile.mkdtemp(prefix="ow-siteops-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh settings (Windows finds the home folder in USERPROFILE)
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

from officepress import site  # noqa: E402

# the pre-receive hook of the bare repository runs `python -m officepress`: it needs the package path
os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, t):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)


def git(folder, *a):
    r = subprocess.run(["git", "-C", folder, *a], capture_output=True, text=True, encoding="utf-8")
    check(r.returncode == 0, f"git {a}: {r.stderr}")
    return r.stdout


# ---------------------------------------------------------------- 1. new article, 2. list
solo = os.path.join(root, "solo")
os.makedirs(solo)
p = site.new_article(solo, "新製品のお知らせ", categories=["お知らせ", "技術"], date="2026-12-21")
check(p == os.path.join(solo, "記事", "2026", "2026-12-21-新製品のお知らせ.md"), p)
t = read(p)
check(t == '---\ntitle: "新製品のお知らせ"\ndate: 2026-12-21\ncategory: [お知らせ, 技術]\n---\n\n', repr(t))
pb = site.new_article(solo, "本文つき", date="2026-12-21", draft=True, body="\r\n1 行目\r\n\r\n- 項目\n\n")
check(read(pb).endswith("draft: true\n---\n\n1 行目\n\n- 項目\n"), read(pb))
os.remove(pb)
p2 = site.new_article(solo, "新製品のお知らせ", date="2026-12-21")          # the same name: -2
check(p2.endswith("2026-12-21-新製品のお知らせ-2.md"), p2)
p3 = site.new_article(solo, "新製品のお知らせ", date="2026-12-21")
check(p3.endswith("-3.md"), p3)
check(site.article_path(solo, "新製品のお知らせ", "2026-12-21").endswith("-4.md"), "article_path predicts the next name")
p4 = site.new_article(solo, 'Hello, World: "Q&A" / 2nd?  ', categories="a, b", date="2027-01-02", draft=True)
check(p4.endswith(os.path.join("2027", "2027-01-02-hello-world-q-a-2nd.md")), p4)
check('title: \'Hello, World: "Q&A" / 2nd?\'' in read(p4) and "draft: true" in read(p4), read(p4))
p5 = site.new_article(solo, "???", date="2026-12-22")
check(p5.endswith("2026-12-22-untitled.md"), p5)
long = site.new_article(solo, "あ" * 100, date="2026-12-23")
check(os.path.basename(long) == "2026-12-23-" + "あ" * 40 + ".md", long)
today = site.new_article(solo, "today")
import datetime
check(os.path.basename(today).startswith(datetime.date.today().isoformat()), today)
try:
    site.new_article(solo, "  ")
    check(False, "an empty title must be refused")
except site.SiteError:
    pass
write(os.path.join(solo, "about.md"), "---\ntitle: 会社について\n---\nx\n")
items = site.list_articles(solo)
check(items[0].date >= items[1].date and items[-1].path == "about.md" and items[-1].kind == "page", [i.path for i in items])
a0 = [i for i in items if i.path.endswith("新製品のお知らせ.md")][0]
check((a0.title, a0.categories, a0.draft, a0.kind) == ("新製品のお知らせ", ["お知らせ", "技術"], False, "article"), a0)
check([i.draft for i in items if i.path == os.path.relpath(p4, solo).replace(os.sep, "/")] == [True], "draft flag")
check(len(site.list_articles(solo, include_pages=False)) == len(items) - 1, "articles only")
check(a0.to_dict()["date"] == "2026-12-21", a0.to_dict())
# the build can read what the app wrote (Japanese file names too)
r = site.build(solo)
check(any("新製品のお知らせ" in b for b in r.built), r.built)

# ---------------------------------------------------------------- 3. save, merge, conflict
srv = os.path.join(root, "srv")
bare = os.path.join(srv, "blog.git")
work = os.path.join(srv, "blog")
published = os.path.join(root, "www")
s = site.setup_server(bare)
check((s["bare"], s["work"]) == ("created", "created") and s["work_copy"] == work, s)
s = site.setup_server(bare)
check((s["bare"], s["work"]) == ("exists", "exists"), "setup_server is safe to run again")

pcA, pcB = os.path.join(root, "pcA"), os.path.join(root, "pcB")
c = site.setup_clone(bare, pcA, title="試験")
check(c["status"] == "created" and c["empty"], c)
check(site.setup_clone(bare, pcA)["status"] == "exists", "setup_clone is safe to run again")
check(read(os.path.join(pcA, ".gitignore")) == "公開/\n", "the output folder is not recorded")
toml = read(os.path.join(pcA, "サイト.toml"))
check('タイトル = "試験"' in toml and bare in toml, toml)
write(os.path.join(pcA, "サイト.toml"),
      f'タイトル = "試験"\nリポジトリー = "{bare}"\n公開先 = "folder"\n公開フォルダー = "{published}"\n'
      f'サーバーのPython = "{sys.executable}"\n')

r = site.save_draft(pcA)
check(r.status == "needs_name", r)
check(site.writer(pcA)["name"] == "", "no name yet")
site.set_writer(pcA, "山田 花子")
check(open(os.path.join(home, "gitconfig")).read() == "", "the global git settings are not touched")
art = site.new_article(pcA, "最初の記事", ["お知らせ"], "2026-12-20")
rel = os.path.relpath(art, pcA).replace(os.sep, "/")
write(art, read(art) + "一行目\n\n二行目\n\n三行目\n\n四行目\n\n五行目\n")
chg = {i.path: i for i in site.list_articles(pcA)}
check(chg[rel].changed and chg[rel].state == "new", "a new file is changed")
r = site.save_draft(pcA)
check(r.status == "saved" and r.pushed and r.commit and rel in r.files, r)
check(not site.list_articles(pcA)[0].changed, "saved: not changed any more")
check(site.save_draft(pcA).status == "nothing", "saving again records nothing")
check(git(bare, "log", "--format=%an").strip().splitlines() == ["山田 花子"], "the writer's name is the author")

c = site.setup_clone(bare, pcB)
check(c["status"] == "created" and not c["empty"], c)
site.set_writer(pcB, "佐藤 太郎")
artB = os.path.join(pcB, *rel.split("/"))
check(os.path.isfile(artB), "B has the article")

# a git that changes line ends (the default of Git for Windows) does not change the articles
write(os.path.join(home, "gitcrlf"), "[core]\n\tautocrlf = true\n")
os.environ["GIT_CONFIG_GLOBAL"] = os.path.join(home, "gitcrlf")
pcC = os.path.join(root, "pcC")
site.setup_clone(bare, pcC)
with open(os.path.join(pcC, *rel.split("/")), "rb") as f:
    check(b"\r" not in f.read(), "the clone changed the line ends")
check(git(pcC, "config", "--local", "core.autocrlf").strip() == "false", "the setting stays in the clone")
os.environ["GIT_CONFIG_GLOBAL"] = os.path.join(home, "gitconfig")

# different lines of the same article: merged
write(art, read(art).replace("一行目", "一行目(山田)"))
write(artB, read(artB).replace("五行目", "五行目(佐藤)"))
check(site.save_draft(pcA).status == "saved", "A saves")
r = site.save_draft(pcB)
check(r.status == "saved" and r.merged and r.pushed and not r.conflicts, r)
t = read(artB)
check("一行目(山田)" in t and "五行目(佐藤)" in t, "both edits are in B")
r = site.save_draft(pcA)
check(r.status == "saved" and r.merged and not r.pushed, r)   # A takes the server's state in
check(read(art) == t, "A and B are the same")

# the same line: a conflict with both texts. Nothing is lost.
write(art, read(art).replace("三行目", "三行目(山田)").replace("一行目(山田)", "一行目(山田・改)"))
write(artB, read(artB).replace("三行目", "三行目(佐藤)"))
check(site.save_draft(pcA).status == "saved", "A saves first")
mine = read(artB)
r = site.save_draft(pcB)
check(r.status == "conflict" and not r.pushed and len(r.conflicts) == 1, r)
cf = r.conflicts[0]
check(cf.path == rel and cf.kind == "both_modified" and "三行目(佐藤)" in cf.ours and "三行目(山田)" in cf.theirs, cf)
check("三行目(佐藤)" not in cf.theirs and "三行目(山田)" not in cf.ours, "the texts are the two sides")
check(cf.hunks == [{"ours": "三行目(佐藤)", "theirs": "三行目(山田)"}], cf.hunks)
check("<<<<<<<" in cf.merged, "the merged text has the marks")
check(read(artB) == mine, "the writer's file is as it was (no marks, nothing lost)")
check(not os.path.exists(os.path.join(pcB, ".git", "MERGE_HEAD")), "no merge is left half done")
d = r.to_dict()
check(d["status"] == "conflict" and d["conflicts"][0]["ours"] == cf.ours, "JSON form")
# a conflict without a choice stays a conflict
r = site.resolve_conflicts(pcB, {})
check(r.status == "conflict", r)
r = site.resolve_conflicts(pcB, {rel: "theirs"})
check(r.status == "saved" and r.pushed, r)
t = read(artB)
check("三行目(山田)" in t and "三行目(佐藤)" not in t and "一行目(山田・改)" in t and "五行目(佐藤)" in t, t)
check(site.save_draft(pcA).status == "saved" and read(art) == t, "A gets the resolved text")

# a choice with the writer's own text, and "ours" / "both" on lines that are in dispute only
write(art, read(art).replace("二行目", "二行目(A)"))
write(artB, read(artB).replace("二行目", "二行目(B)").replace("四行目", "四行目(B)"))
site.save_draft(pcA)
r = site.save_draft(pcB)
check(r.status == "conflict", r)
r = site.resolve_conflicts(pcB, {rel: "ours"})
t = read(artB)
check(r.status == "saved" and "二行目(B)" in t and "二行目(A)" not in t and "四行目(B)" in t, t)
site.save_draft(pcA)
write(art, read(art).replace("二行目(B)", "二行目(A2)"))
write(artB, read(artB).replace("二行目(B)", "二行目(B2)"))
site.save_draft(pcA)
r = site.save_draft(pcB)
check(r.status == "conflict", r)
r = site.resolve_conflicts(pcB, {rel: "both"})
check(r.status == "saved" and "二行目(B2)\n二行目(A2)" in read(artB), read(artB))
site.save_draft(pcA)
write(art, read(art) + "A\n")
write(artB, read(artB) + "B\n")
site.save_draft(pcA)
r = site.save_draft(pcB)
check(r.status == "conflict", r)
r = site.resolve_conflicts(pcB, {rel: {"text": "---\ntitle: 最初の記事\ndate: 2026-12-20\n---\n\n書き直し\n"}})
check(r.status == "saved" and read(artB).endswith("書き直し\n"), r)
site.save_draft(pcA)
check(read(art) == read(artB), "A and B agree after the writer's own text")

# the server is not reachable: recorded on this PC, sent by the next save
os.rename(bare, bare + ".away")
write(art, read(art) + "オフライン\n")
r = site.save_draft(pcA)
check(r.status == "offline" and r.commit and not r.pushed, r)
os.rename(bare + ".away", bare)
r = site.save_draft(pcA)
check(r.status == "saved" and r.pushed, r)

# ---------------------------------------------------------------- 5. history
h = site.history(pcA)
check(h[0]["message"] and {e["author"] for e in h} == {"山田 花子", "佐藤 太郎"}, h)
check(all(e["files"] and e["date"] and e["commit"] for e in h), "each entry has files and a date")
hf = site.history(pcA, rel)
check(len(hf) >= 5 and all(rel in e["files"] for e in hf), "history of one file")
hs = site.history(pcA, "サイト.toml")
check(hs and all("サイト.toml" in e["files"] for e in hs) and hs[-1]["author"] == "山田 花子", hs)
check(len(site.history(pcA, limit=2)) == 2, "limit")

# ---------------------------------------------------------------- 4. publish to a folder
dr = site.new_article(pcA, "下書きの記事", date="2026-12-21", draft=True)
r = site.publish(pcA)
check(r.status == "published" and r.target == "folder" and r.pages >= 2, r)
check(r.save.status == "saved" and r.commit == git(work, "rev-parse", "HEAD").strip(), "the server built the sent commit")
check(os.path.isfile(os.path.join(published, "index.html")), "index.html is in the publish folder")
check(os.path.isfile(os.path.join(published, "記事", "2026", "2026-12-20-最初の記事.html")), "the article is built")
check(not any("下書き" in n for _r, _d, fs in os.walk(published) for n in fs), "a draft is not published")
check("書き直し" in read(os.path.join(published, "記事", "2026", "2026-12-20-最初の記事.html")), "text is current")
# a second publish after a change; a removed article goes away
os.remove(art)
r = site.publish(pcA)
check(r.status == "published", r)
check(not os.path.exists(os.path.join(published, "記事", "2026", "2026-12-20-最初の記事.html")), "removed page is gone")
# publish stops when the save needs the writer
write(os.path.join(pcB, "記事", "x.md"), "---\ntitle: x\ndate: 2026-12-01\n---\nx\n")
git(pcB, "config", "--unset", "user.name")
r = site.publish(pcB)
check(r.status == "needs_name" and r.target == "", r)
site.set_writer(pcB, "佐藤 太郎")
# a bad target is reported by the server
write(os.path.join(pcA, "サイト.toml"), read(os.path.join(pcA, "サイト.toml")).replace('公開先 = "folder"', '公開先 = "ftp"'))
r = site.publish(pcA)
check(r.status == "failed" and "公開先" in r.error, r)
write(os.path.join(pcA, "サイト.toml"), read(os.path.join(pcA, "サイト.toml")).replace('公開先 = "ftp"', '公開先 = "folder"'))

# a build in the site folder: the output is in .gitignore and there, and the save still works
site.build(pcA)
check(os.path.isdir(os.path.join(pcA, "公開")) and "公開/" in read(os.path.join(pcA, ".gitignore")), "a build on this PC")
write(os.path.join(pcA, "記事", "手元で作った後.md"), "# 手元で作った後\n\n本文\n")
r = site.save_draft(pcA)
check(r.status == "saved" and "記事/手元で作った後.md" in r.files and not any(p.startswith("公開/") for p in r.files), r)
shutil.rmtree(os.path.join(pcA, "公開"))

# ---------------------------------------------------------------- 4. publish to Cloudflare (a fake cf_publish)
calls = []
fake = types.ModuleType("cf_publish")


def fake_deploy(directory, project, branch="main", create=True, exclude=(), **kw):
    names = sorted(os.listdir(directory))
    calls.append((project, branch, create, tuple(exclude), names))
    return types.SimpleNamespace(url="https://abc123.example.pages.dev", files=len(names))


fake.deploy = fake_deploy
sys.modules["cf_publish"] = fake
write(os.path.join(pcA, "サイト.toml"),
      f'タイトル = "試験"\nリポジトリー = "{bare}"\n公開先 = "cloudflare"\n'
      f'Cloudflareのプロジェクト = "myblog"\nサーバーのPython = "{sys.executable}"\n')
site.save_draft(pcA)
w = site.serve_publish(work)
check(w["status"] == "failed" and w["token_present"] is False and "token" in w["error"] and not calls, w)
os.environ["CLOUDFLARE_API_TOKEN"] = "SECRET-TOKEN-VALUE"
os.environ["CLOUDFLARE_ACCOUNT_ID"] = "SECRET-ACCOUNT-VALUE"
w = site.serve_publish(work)
check(w["status"] == "published" and w["target"] == "cloudflare" and w["token_present"] is True, w)
check(w["url"] == "https://abc123.example.pages.dev", w)
check(calls and calls[0][:3] == ("myblog", "main", True) and "index.html" in calls[0][4], calls)
check("SECRET" not in json.dumps(w), "no secret value in the result")
# no module: a clear message
del sys.modules["cf_publish"]
sys.modules["cf_publish"] = None   # import raises ImportError
w = site.serve_publish(work)
check(w["status"] == "failed" and "officepress[cloudflare]" in w["error"], w)
del sys.modules["cf_publish"]
# the token in the env file only
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID"):
    del os.environ[k]
from officepress import _siteops  # noqa: E402
write(os.path.join(home, ".config", "cloudflare", "pages.env"),
      "# comment\nCLOUDFLARE_API_TOKEN=aaa\nCLOUDFLARE_ACCOUNT_ID=bbb\n")
check(_siteops._cloudflare_present(), "the env file counts")
os.remove(os.path.join(home, ".config", "cloudflare", "pages.env"))
check(not _siteops._cloudflare_present(), "no token")

# ---------------------------------------------------------------- the command line
# `サーバーのPython` is the path of a program (a backslash and a blank stay) or a command with arguments
spaced = os.path.join(root, "my tools", "py")
write(spaced, "")
for text, windows, want in ((spaced, False, [spaced]), ("", False, [_siteops._server.default_python()]),
                            ("env A=1 '/opt/my py/python'", False, ["env", "A=1", "/opt/my py/python"]),
                            (r"C:\Python\python.exe -X utf8", True, [r"C:\Python\python.exe", "-X", "utf8"]),
                            (r"'C:\Program Files\py.exe' -P", True, [r"C:\Program Files\py.exe", "-P"])):
    check(_siteops._split_command(text, windows) == want, (text, _siteops._split_command(text, windows)))
env = dict(os.environ, PYTHONPATH=os.path.dirname(os.path.dirname(os.path.abspath(site.__file__))))


def cli(*a, code=0):
    r = subprocess.run([sys.executable, "-m", "officepress", *a], capture_output=True, text=True,
                       encoding="utf-8", env=env)
    check(r.returncode == code, f"{a}: exit {r.returncode} (wanted {code})\n{r.stdout}\n{r.stderr}")
    return r.stdout


write(os.path.join(pcA, "サイト.toml"),
      f'タイトル = "試験"\nリポジトリー = "{bare}"\n公開先 = "folder"\n公開フォルダー = "{published}"\n'
      f'サーバーのPython = "{sys.executable}"\n')
site.save_draft(pcA)
out = json.loads(cli("new", pcA, "コマンドの記事", "-c", "技術,お知らせ", "--date", "2026-12-20", "--json"))
check(out["rel"] == "記事/2026/2026-12-20-コマンドの記事.md" and os.path.isfile(out["path"]), out)
lst = [x for x in json.loads(cli("list", pcA, "--json")) if x["path"] == out["rel"]]
check(len(lst) == 1 and lst[0]["changed"] and lst[0]["categories"] == ["技術", "お知らせ"], lst)
st = json.loads(cli("status", pcA, "--json"))
check(st["writer"]["name"] == "山田 花子" and st["changed"][0]["path"] == out["rel"], st)
sv = json.loads(cli("save", pcA, "--json"))
check(sv["status"] == "saved" and sv["pushed"], sv)
hs = json.loads(cli("history", pcA, "--path", out["rel"], "--json"))
check(len(hs) == 1 and hs[0]["author"] == "山田 花子", hs)
pb = json.loads(cli("publish", pcA, "--json"))
check(pb["status"] == "published" and pb["save"]["status"] == "nothing", pb)
check(os.path.isfile(os.path.join(published, "記事", "2026", "2026-12-20-コマンドの記事.html")), "CLI publish")
# a conflict gives exit code 3, and resolve continues
fa = os.path.join(pcA, *out["rel"].split("/"))
fb = os.path.join(pcB, *out["rel"].split("/"))
site.save_draft(pcB)
write(fa, read(fa) + "A の行\n")
write(fb, read(fb) + "B の行\n")
cli("save", pcA)
cj = json.loads(cli("save", pcB, "--json", code=3))
check(cj["status"] == "conflict" and cj["conflicts"][0]["ours"].endswith("B の行\n"), cj)
rj = json.loads(cli("resolve", pcB, "--theirs", out["rel"], "--json"))
check(rj["status"] == "saved" and read(fb).endswith("A の行\n"), rj)
sp = json.loads(cli("serve-publish", work, "--json"))
check(sp["status"] == "published", sp)
cli("serve-publish", os.path.join(root, "nothing"), code=1)
cli("build", solo)

# ---------------------------------------------------------------- pictures in an article
img_site = os.path.join(root, "imgsite")
os.makedirs(img_site)
art = site.new_article(img_site, "写真の記事", date="2026-12-21")
art_rel = "記事/2026/2026-12-21-写真の記事.md"
try:
    from PIL import Image
except ImportError:
    Image = None
src_dir = os.path.join(root, "pics")
os.makedirs(src_dir)
big = os.path.join(src_dir, "大きい 写真.JPG")
small = os.path.join(src_dir, "small.png")
if Image is not None:
    Image.new("RGB", (4000, 2000), (200, 40, 40)).save(big)
    Image.new("RGB", (300, 200), (40, 40, 200)).save(small)
else:
    for pth in (big, small):
        with open(pth, "wb") as fh:
            fh.write(b"\x89PNG fake")
check(site.image_path(img_site, art_rel, "jpg") == "画像/2026/2026-12-21-写真の記事-1.jpg", site.image_path(img_site, art_rel, "jpg"))
r1 = site.add_image(img_site, art_rel, big, alt="赤い図")
check(r1["path"] == "画像/2026/2026-12-21-写真の記事-1.jpg" and r1["link"] == "../../画像/2026/2026-12-21-写真の記事-1.jpg", r1)
check(r1["markup"] == "![赤い図](../../画像/2026/2026-12-21-写真の記事-1.jpg)" and r1["inserted"], r1)
check(read(art).endswith("\n\n" + r1["markup"] + "\n"), repr(read(art)))
r2 = site.add_image(img_site, art_rel, small)
check(r2["path"].endswith("写真の記事-2.png") and r2["alt"] == "small" and not r2["resized"], r2)
if Image is not None:
    check(r1["resized"] and max(Image.open(r1["abs"]).size) == 1600, "a large picture is made smaller")
    check(open(r2["abs"], "rb").read() == open(small, "rb").read(), "a small picture is copied as it is")
    check(max(Image.open(site.add_image(img_site, art_rel, big, max_side=0, insert=False)["abs"]).size) == 4000, "0 keeps the size")
    # photos of a phone: the colours stay, the picture stands upright, and nothing says where it was taken
    from PIL import ImageCms
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    write(os.path.join(img_site, "ページ", "写真.md"), "写真。\n")
    exif = Image.Exif()
    exif[0x0112], exif[0x010F] = 6, "Phone"
    for ext in ("jpg", "webp", "png"):
        photo = os.path.join(src_dir, "photo." + ext)
        Image.new("RGB", (3000, 2000), (10, 200, 40)).save(photo, icc_profile=profile, exif=exif)
        r = site.add_image(img_site, "ページ/写真.md", photo, insert=False)
        with Image.open(r["abs"]) as im:
            check(r["resized"] and im.size == (1067, 1600) and im.info.get("icc_profile") == profile and 0x010F not in im.getexif(), (ext, im.size, dict(im.getexif())))
    # a picture that moves is not made smaller: it would stand still
    moving = os.path.join(src_dir, "moving.webp")
    Image.new("RGB", (2000, 100), "red").save(moving, save_all=True, append_images=[Image.new("RGB", (2000, 100), "blue")])
    r = site.add_image(img_site, "ページ/写真.md", moving, insert=False)
    check(not r["resized"] and open(moving, "rb").read() == open(r["abs"], "rb").read(), "a picture that moves")
r3 = site.add_image(img_site, art_rel, small, insert=False)
mac_name = os.path.join(os.path.dirname(small), "カ\u3099ーデン.png")     # as an old Mac writes ガ
shutil.copy(small, mac_name)
rm = site.add_image(img_site, art_rel, mac_name, insert=False)
check("![ガーデン]" in rm["markup"], "the name of a Mac")
os.remove(rm["abs"])
check(not r3["inserted"] and r3["markup"] not in read(art), "insert=False leaves the article alone")
for bad, why in (((art_rel, os.path.join(src_dir, "x.txt")), "no such picture"),
                 (("記事/2026/none.md", small), "no such article"),
                 (("サイト.toml", small), "Markdown or AsciiDoc")):
    try:
        site.add_image(img_site, *bad)
        check(False, f"{bad} was accepted")
    except site.SiteError as e:
        check(why in str(e), (bad, str(e)))
txt = os.path.join(src_dir, "x.txt")
write(txt, "no")
try:
    site.add_image(img_site, art_rel, txt)
    check(False, "a text file is not a picture")
except site.SiteError as e:
    check("png, jpg" in str(e), e)
# an AsciiDoc article gets image::
adoc = os.path.join(img_site, "ページ", "案内.adoc")
write(adoc, "= 案内\n\n本文。\n")
ra = site.add_image(img_site, "ページ/案内.adoc", small, alt="地図")
check(ra["path"].startswith("画像/") and ra["link"] == "../" + ra["path"] and ra["markup"] == f"image::{ra['link']}[地図]", ra)
check(read(adoc).endswith("\n\nimage::" + ra["link"] + "[地図]\n"), repr(read(adoc)))
# the built page finds the pictures: the link works and the file is copied to the output
write(os.path.join(img_site, "サイト.toml"), 'タイトル = "写真"\n')
rep = site.build(img_site)
check(not rep.broken_links, rep.broken_links)
check(os.path.isfile(os.path.join(img_site, "公開", *r2["path"].split("/"))), "the picture is in the output")
html_out = read(os.path.join(img_site, "公開", "記事", "2026", "2026-12-21-写真の記事.html"))
check("../../画像/2026/2026-12-21-写真の記事-2.png" in html_out, "the page links the picture")
# the command
cj = json.loads(cli("image", img_site, art_rel, small, "--alt", "青い図", "--json"))
# (the check of `max_side=0` above adds one more picture, and it needs Pillow)
check(cj["path"].endswith(f"写真の記事-{4 if Image is None else 5}.png") and cj["inserted"] and "![青い図](" in read(art), cj)
cj = json.loads(cli("image", img_site, art_rel, small, "--no-insert", "--json"))
check(not cj["inserted"], cj)
cli("image", img_site, art_rel, txt, code=1)

# ---------------------------------------------------------------- 6. first setup: keys
key = os.path.join(root, "keys", "writer")
k = site.setup_key(key)
check(k["created"] and k["public_key"].startswith("ecdsa-sha2-nistp384 ") and k["fingerprint"], k)
if os.name != "nt":     # Windows has no mode bits: ssh-keygen sets an access list there
    check(oct(os.stat(key).st_mode & 0o777) == "0o600", "the private key is private")
before = read(key + ".pub")
k2 = site.setup_key(key)
check(not k2["created"] and k2["public_key"] == k["public_key"] and read(key + ".pub") == before, "key: run again")
priv = open(key, "rb").read()
check(b"PRIVATE KEY" in priv and "PRIVATE KEY" not in before, "which file holds the private key")
ins = site.admin_instructions(k["public_key"], "site@example.com:/srv/blog.git", "ja")
# no line of the private key is in what the setup returns or in the text for the administrator
secret = [x for x in priv.decode("ascii").splitlines() if x and not x.startswith("-----")]
shown = json.dumps([k, k2], ensure_ascii=False) + ins + before
check(len(secret) >= 3 and not [x for x in secret if x in shown], "the private key is shown")
check(" ".join(k["public_key"].split()[:2]) in ins and "authorized_keys" in ins and "restrict,command=" in ins and "PasswordAuthentication no" in ins, ins)
check("PasswordAuthentication no" in site.admin_instructions(k["public_key"], None, "en"), "en")
check(site.parse_remote("site@host:/srv/blog.git").host == "host", "scp-like address")
rr = site.parse_remote("ssh://site@host:2222/srv/blog.git")
check((rr.host, rr.port, rr.path, rr.user) == ("host", 2222, "/srv/blog.git", "site"), rr)
check(site.parse_remote("/srv/blog.git").host is None, "plain path")
# a host or a user is never an option of ssh
for bad in ("-oProxyCommand=x:/srv/blog.git", "-oX=y@host:/srv/blog.git", "ssh://-oX=y/srv/blog.git", "ssh://-l@host/srv/blog.git",
            "site@ho st:/srv/blog.git", "site@host\x07:/srv/blog.git"):
    for fn in (site.parse_remote, lambda b: site.setup_clone(b, os.path.join(root, "never"))):
        try:
            fn(bad)
            check(False, f"{bad!r} was accepted")
        except site.SiteError as e:
            check("site@example.com:" in str(e), str(e))
from officepress import _siteops  # noqa: E402
check(_siteops._ssh_base(rr)[-4:] == ["-p", "2222", "--", "site@host"], _siteops._ssh_base(rr))
# without a path: an Ed25519 key that is there is used, else a new P-384 key gets ssh's own name
home_was = {n: os.environ.get(n) for n in ("HOME", "USERPROFILE")}
try:
    for old in (True, False):
        h = os.path.join(root, "home-old" if old else "home-new")
        os.makedirs(os.path.join(h, ".ssh"))
        os.environ["HOME"] = os.environ["USERPROFILE"] = h
        if old:
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", os.path.join(h, ".ssh", "id_ed25519")], check=True)
        kd = site.setup_key()
        check(kd["created"] is not old and os.path.basename(kd["path"]) == ("id_ed25519" if old else "id_ecdsa")
              and kd["path"].startswith(os.path.abspath(h)), kd)
finally:
    for n, v in home_was.items():
        if v is None:
            os.environ.pop(n, None)
        else:
            os.environ[n] = v
pw = os.path.join(root, "keys", "writer2")
try:
    k3 = site.setup_key(pw, passphrase="correct horse")
    check(k3["created"] and os.name != "nt", k3)
except site.SiteError as e:      # not supported on Windows: refused before a key is made
    check(os.name == "nt" and "passphrase" in str(e) and not os.path.exists(pw), str(e))
check(site.setup_check(bare)["ok"], "a path on this PC counts as reachable")

# ---------------------------------------------------------------- the ssh path (optional)
if os.environ.get("OFFICEWORK_SSH_TEST") != "1":
    print("ssh test skipped (set OFFICEWORK_SSH_TEST=1)")
else:
    sshd = next((p for p in ("/usr/sbin/sshd", "/usr/local/sbin/sshd") if os.path.isfile(p)), None)
    sftpd = next((p for p in ("/usr/lib/openssh/sftp-server", "/usr/libexec/openssh/sftp-server")
                  if os.path.isfile(p)), None)
    if not sshd or not shutil.which("ssh-keygen"):
        print("ssh test skipped: no sshd here")
    else:
        import socket
        import time
        sr = os.path.join(root, "sshd")
        os.makedirs(sr)
        with socket.socket() as so:
            so.bind(("127.0.0.1", 0))
            port = so.getsockname()[1]
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", f"{sr}/hostkey"], check=True)
        hp = open(f"{sr}/hostkey.pub").read().split()[:2]
        write(f"{sr}/known_hosts", f"[127.0.0.1]:{port} {hp[0]} {hp[1]}\n")
        write(f"{sr}/authorized_keys", "")
        write(f"{sr}/sshd_config",
              f"ListenAddress 127.0.0.1\nHostKey {sr}/hostkey\nAuthorizedKeysFile {sr}/authorized_keys\n"
              f"{'Subsystem sftp ' + sftpd if sftpd else ''}\nUsePAM no\nStrictModes no\n"
              f"PasswordAuthentication no\nKbdInteractiveAuthentication no\nPidFile {sr}/sshd.pid\n")
        wkey = f"{sr}/writerkey"
        write(f"{sr}/client_config",
              f"Host *\n  IdentityFile {wkey}\n  IdentitiesOnly yes\n  UserKnownHostsFile {sr}/known_hosts\n"
              "  GlobalKnownHostsFile /dev/null\n")
        os.environ["OFFICEWORK_SSH_CONFIG"] = f"{sr}/client_config"
        child = subprocess.Popen([sshd, "-D", "-f", f"{sr}/sshd_config", "-p", str(port)],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            for _ in range(100):
                try:
                    socket.create_connection(("127.0.0.1", port), timeout=0.2).close()
                    break
                except OSError:
                    time.sleep(0.05)
            me = os.environ.get("USER") or subprocess.run(["id", "-un"], capture_output=True, text=True).stdout.strip()
            base = os.path.join(sr, "srv")
            url = f"ssh://{me}@127.0.0.1:{port}{base}/blog.git"
            pc = os.path.join(sr, "pc")
            # the forced command runs with a scratch HOME, so that git never reads the user's files
            py = (f"env HOME={home} GIT_CONFIG_GLOBAL={home}/gitconfig GIT_CONFIG_NOSYSTEM=1 "
                  f"PYTHONPATH={os.environ['PYTHONPATH']} {sys.executable}")
            # 1. the key is not on the server yet: the setup stops and gives the steps
            res = site.setup(url, pc, key_path=wkey, title="ssh")
            check(res["status"] == "need_admin" and "add-writer" in res["instructions"], res)
            check(res["steps"][1]["status"] == "failed" and "key_not_registered" in res["steps"][1]["detail"], res)
            # 2. the administrator registers the key (the list of writers and the forced command)
            w = site.add_writer(res["public_key"], "ichiro", f"{base}/blog.git", "鈴木 一郎", "ichiro@example.com",
                                python=py, record=True, append_to=f"{sr}/authorized_keys")
            check(w["role"] == "管理者" and 'command="env HOME=' in open(f"{sr}/authorized_keys").read(), w)
            res = site.setup(url, pc, key_path=wkey, title="ssh")
            check(res["status"] == "done", res)
            check(os.path.isdir(f"{base}/blog.git") and os.path.isdir(f"{base}/blog/.git"), "repository on the server")
            check(os.access(f"{base}/blog.git/hooks/pre-receive", os.X_OK), "the hook is installed through ssh")
            check(site.writer(pc)["name"] == "鈴木 一郎" and site.writer(pc)["email"] == "ichiro@example.com",
                  "the writer is set from the server's list")
            res = site.setup(url, pc, key_path=wkey)
            check(res["status"] == "done" and res["steps"][-1]["status"] == "exists", res)
            # the key runs nothing but the app's commands
            ssh = ["ssh", "-F", f"{sr}/client_config", "-o", "BatchMode=yes", "-p", str(port), f"{me}@127.0.0.1"]
            for bad in ("id", "cat /etc/passwd", f"git-upload-pack {base}/other.git", "sh -c 'echo x'"):
                r = subprocess.run(ssh + [bad], capture_output=True, text=True, encoding="utf-8")
                check(r.returncode != 0 and "officepress:" in r.stderr and not r.stdout, (bad, r))
            r = subprocess.run(ssh, capture_output=True, text=True, encoding="utf-8", stdin=subprocess.DEVNULL)
            check(r.returncode != 0 and "ログイン" in r.stderr, "no login shell")
            published2 = os.path.join(sr, "www")
            write(os.path.join(pc, "サイト.toml"),
                  f'タイトル = "ssh"\nリポジトリー = "{url}"\n公開先 = "folder"\n公開フォルダー = "{published2}"\n')
            site.new_article(pc, "ssh の記事", ["試験"], "2026-12-21")
            r = site.publish(pc)
            check(r.status == "published" and r.save.pushed, r)
            check(os.path.isfile(os.path.join(published2, "記事", "2026", "2026-12-21-ssh-の記事.html")), "published through ssh")
            check(git(base + "/blog.git", "log", "--format=%an").strip() == "鈴木 一郎", "pushed through ssh")
            # a writer who calls himself by another name is refused by the server
            site.set_writer(pc, "山田 花子", "hanako@example.com")
            site.new_article(pc, "なりすまし", date="2026-12-22")
            r = site.save_draft(pc)
            check(r.status == "refused" and "鈴木 一郎" in r.error and not r.pushed, r)
            site.set_writer(pc, "鈴木 一郎", "ichiro@example.com")
            git(pc, "reset", "--soft", "origin/main")      # the commit made under the wrong name is made again
            r = site.save_draft(pc)
            check(r.status in ("saved", "nothing"), r)
            r = site.publish(pc)
            check(r.status == "published", r)
            # the same key with other roles. 寄稿者 saves and cannot publish; the answer comes before
            check(site.publish_refusal(pc) == "", "an administrator")
            wf = f"{base}/blog.書く人.toml"
            listed = open(wf, encoding="utf-8").read()
            write(wf, listed.replace("管理者", "寄稿者"))
            check("寄稿者" in site.publish_refusal(pc), site.publish_refusal(pc))
            site.new_article(pc, "寄稿", date="2026-12-23", draft=True)
            r = site.publish(pc)
            check(r.status == "refused" and r.error.startswith("公開できるのは") and r.save.pushed, r)
            check(not [n for _d, _s, ns in os.walk(published2) for n in ns if "寄稿" in n], "it is not published")
            # the first setup goes through for a writer who is no administrator, when the site is there
            pc2 = os.path.join(sr, "pc2")
            res = site.setup(url, pc2, key_path=wkey)
            check(res["status"] == "done" and os.path.isdir(os.path.join(pc2, "記事")), res)
            shutil.move(f"{base}/blog", f"{base}/off")
            res = site.setup(url, os.path.join(sr, "pc3"), key_path=wkey)
            check(res["status"] == "failed" and res["steps"][-1]["detail"].startswith("サーバーにサイトを作れるのは、管理者だけです"), res)
            shutil.move(f"{base}/off", f"{base}/blog")
            write(wf, listed.replace("管理者", "投稿者"))
            check(site.publish_refusal(pc) == "" and site.publish(pc).status == "published", "投稿者 publishes")
            # the fingerprint of a server's key: of several kinds the one that ssh takes, and never nothing
            check("(ED25519)" in site.host_fingerprint(url), site.host_fingerprint(url))
            for kind in ("rsa", "ecdsa"):       # a server with RSA only, then with RSA and ECDSA
                subprocess.run(["ssh-keygen", "-q", "-t", kind, "-N", "", "-f", f"{sr}/host-{kind}"], check=True)
                have = [k for k in ("rsa", "ecdsa") if os.path.isfile(f"{sr}/host-{k}")]
                with socket.socket() as so:
                    so.bind(("127.0.0.1", 0))
                    p2 = so.getsockname()[1]
                write(f"{sr}/conf2", "ListenAddress 127.0.0.1\nUsePAM no\nStrictModes no\n" + f"PidFile {sr}/pid2\n"
                      + "".join(f"HostKey {sr}/host-{k}\n" for k in have))
                other = subprocess.Popen([sshd, "-D", "-f", f"{sr}/conf2", "-p", str(p2)],
                                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                try:
                    for _ in range(100):
                        try:
                            socket.create_connection(("127.0.0.1", p2), timeout=0.2).close()
                            break
                        except OSError:
                            time.sleep(0.05)
                    fp = site.host_fingerprint(f"ssh://{me}@127.0.0.1:{p2}/srv/x.git")
                    check(f"({kind.upper()})" in fp and len(fp.splitlines()) == 1, (kind, fp))
                finally:
                    other.kill()
                    other.wait()
            print("ssh test ran")
        finally:
            child.kill()
            child.wait()

shutil.rmtree(root, ignore_errors=True)
print("site ops: ok")
