# Tests of scheduled posts, ported from WordPress (tests/phpunit/tests/post/wpPublishPost.php
# and the 60-second rule of wp_insert_post): an article dated 60 seconds or more after the time
# of the build waits; one dated 59 seconds ahead is published. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_wp_schedule.py
import datetime as dt
import json
import os
import shutil
import subprocess
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-schedule-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

from officepress import _siteapp as app  # noqa: E402
from officepress import site  # noqa: E402

os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))
D = dt.datetime
NOW = D(2026, 12, 21, 9, 0, 0)       # the site's local time (時差 +0900)


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def write(p, t):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def article(folder, name, date, extra=""):
    write(os.path.join(folder, "記事", f"{name}.md"), f'---\ntitle: "{name}"\ndate: {date}\n{extra}---\n\n{name}の本文。\n')


def make(name, settings='タイトル = "予約"\n'):
    f = os.path.join(root, name)
    write(os.path.join(f, "サイト.toml"), settings)
    return f


# ---------------------------------------------------------------- the two cases of wpPublishPost.php
f = make("a")
article(f, "過去", "2026-12-01 10:00:00")
article(f, "ちょうど今", "2026-12-21 09:00:00")
article(f, "59秒先", "2026-12-21 09:00:59")           # WordPress: published
article(f, "60秒先", "2026-12-21 09:01:00")           # WordPress: future (60 seconds or more)
FAR = NOW + dt.timedelta(seconds=10_000_000)          # wpPublishPost.php: +10000000 seconds
article(f, "遠い先", FAR.strftime("%Y-%m-%d %H:%M:%S"))
article(f, "予約の下書き", "2027-02-01", "draft: true\n")
write(os.path.join(f, "ページ", "案内.md"), "---\ntitle: 案内\n---\n\n案内。\n")
rep = site.build(f, now=NOW)
built = set(rep.built)
for name, yes in (("過去", True), ("ちょうど今", True), ("59秒先", True), ("60秒先", False), ("遠い先", False)):
    check((f"記事/{name}.html" in built) is yes, (name, sorted(built)))
check(rep.scheduled == ["記事/60秒先.md", "記事/遠い先.md"], rep.scheduled)
check(rep.next_scheduled == "2026-12-21 09:01:00", rep.next_scheduled)
check(rep.skipped_drafts == ["記事/予約の下書き.md"] and "記事/予約の下書き.md" not in rep.scheduled, "a draft stays a draft")
check("ページ/案内.html" in built, "a page without a date is never scheduled")
check(rep.articles == 3, rep.articles)
check("scheduled: 記事/60秒先.md" in str(rep), str(rep))
out = os.path.join(f, "公開")
check(not os.path.exists(os.path.join(out, "記事", "60秒先.html")), "the scheduled page is not written")
for name in ("60秒先", "遠い先"):
    check(name not in read(os.path.join(out, "index.html")) and name not in read(os.path.join(out, "feed.xml")),
          f"{name} is not in the front page or the feed")

# ---------------------------------------------------------------- the same now gives the same bytes
def tree(d):
    return {os.path.relpath(os.path.join(r, n), d).replace(os.sep, "/"): open(os.path.join(r, n), "rb").read()
            for r, _, ns in os.walk(d) for n in ns if n != site.MANIFEST}


shutil.rmtree(out)            # the default output folder would be read as pages by a build into another folder
o1, o2 = os.path.join(root, "o1"), os.path.join(root, "o2")
site.build(f, o1, NOW)
site.build(f, o2, NOW)
t1, t2 = tree(o1), tree(o2)
check(t1 == t2 and "記事/59秒先.html" in t1, "building twice for the same time gives the same bytes")
site.build(f, now=NOW)
check(tree(out) == t1, "the default output folder gets the same bytes")
shutil.rmtree(out)

# ---------------------------------------------------------------- the time comes
rep2 = site.build(f, o2, NOW + dt.timedelta(seconds=60))
check("記事/60秒先.html" in rep2.built and rep2.scheduled == ["記事/遠い先.md"], rep2.scheduled)
check(rep2.next_scheduled == FAR.strftime("%Y-%m-%d %H:%M:%S"), rep2.next_scheduled)
check("60秒先" in read(os.path.join(o2, "index.html")) and "60秒先" in read(os.path.join(o2, "feed.xml")), "now it is listed")
rep3 = site.build(f, o2, FAR)
check(rep3.scheduled == [] and rep3.next_scheduled == "" and "記事/遠い先.html" in rep3.built, rep3)

# ---------------------------------------------------------------- the time zone of the site
utc = dt.timezone.utc
r = site.build(f, o2, D(2026, 12, 21, 0, 0, 0, tzinfo=utc))          # 09:00 in +0900
check("記事/59秒先.html" in r.built and "記事/60秒先.md" in r.scheduled, "a time with a zone is converted to the site's")
r = site.build(f, o2, D(2026, 12, 20, 23, 59, 0, tzinfo=utc))        # 08:59 local: the article of 09:00:00 is 60 s ahead
check("記事/ちょうど今.md" in r.scheduled, r.scheduled)
g = make("tz", 'タイトル = "米国"\n時差 = "-0500"\n')
article(g, "朝", "2026-12-21 09:00:00")
check(site.build(g, now=D(2026, 12, 21, 14, 0, 0, tzinfo=utc)).scheduled == [], "09:00 at -0500 is 14:00 UTC")
check(site.build(g, now=D(2026, 12, 21, 13, 0, 0, tzinfo=utc)).scheduled == ["記事/朝.md"], "an hour earlier")
# without now, the present time is used
article(f, "来年", "2999-01-01")
check("記事/来年.md" in site.build(f, o2).scheduled and "記事/過去.html" in site.build(f, o2).built, "default now")
os.remove(os.path.join(f, "記事", "来年.md"))

# ---------------------------------------------------------------- scan
settings = site.load_settings(f)
pages = {p.rel: p for p in site.scan(f, settings, now=NOW)}
check(pages["記事/60秒先.md"].scheduled and not pages["記事/59秒先.md"].scheduled
      and not pages["記事/予約の下書き.md"].scheduled and not pages["ページ/案内.md"].scheduled, "scan marks")
check(pages["記事/60秒先.md"].body == "" and pages["記事/59秒先.md"].body, "a scheduled page is not turned into HTML")
check(site.scan(f, settings, now=D(2030, 1, 1))[0].scheduled is False, "far later: nothing waits")

# ---------------------------------------------------------------- the list and the mark
items = {a.path: a for a in site.list_articles(f, now=NOW)}
check(items["記事/60秒先.md"].scheduled and items["記事/遠い先.md"].scheduled and not items["記事/59秒先.md"].scheduled
      and not items["記事/予約の下書き.md"].scheduled and not items["ページ/案内.md"].scheduled, "list")
check("予約" in app.state_marks(items["記事/60秒先.md"]) and "予約" not in app.state_marks(items["記事/59秒先.md"])
      and "下書き" in app.state_marks(items["記事/予約の下書き.md"]) and "予約" not in app.state_marks(items["記事/予約の下書き.md"]), "mark")
check(items["記事/60秒先.md"].to_dict()["scheduled"] is True, "to_dict")

# ---------------------------------------------------------------- preview shows the article as at its date
pv = site.preview(f, "記事/60秒先.md", now=NOW)
check(pv["scheduled"] and pv["page"] and pv["page"].endswith("60秒先.html") and os.path.isfile(pv["page"]), pv)
pv2 = site.preview(f, "記事/59秒先.md", now=NOW)
check(not pv2["scheduled"], pv2)
shutil.rmtree(pv["out"], ignore_errors=True)
shutil.rmtree(pv2["out"], ignore_errors=True)

# ---------------------------------------------------------------- the server: publish, then a timer
srv = os.path.join(root, "srv")
bare, pc = os.path.join(srv, "blog.git"), os.path.join(root, "pc")
www = os.path.join(root, "www")
site.setup_server(bare)
site.setup_clone(bare, pc, title="予約")
site.set_writer(pc, "山田", "yamada@example.com")
write(os.path.join(pc, "サイト.toml"), f'タイトル = "予約"\nリポジトリー = "{bare}"\n公開先 = "folder"\n公開フォルダー = "{www}"\n')
article(pc, "今日", "2026-12-21 08:00:00")
article(pc, "夕方", "2026-12-21 18:00:00")
check(site.save_draft(pc).status == "saved", "saved")
work = os.path.join(srv, "blog")
p1 = site.serve_publish(work, now=NOW)
check(p1["status"] == "published" and p1["scheduled"] == ["記事/夕方.md"] and p1["next_scheduled"] == "2026-12-21 18:00:00", p1)
check(os.path.isfile(os.path.join(www, "記事", "今日.html")) and not os.path.exists(os.path.join(www, "記事", "夕方.html")), "only today's")
# the timer (--if-due) does nothing before the time
t1 = site.serve_publish(work, now=D(2026, 12, 21, 17, 59, 59), if_due=True)
check(t1["status"] == "unchanged" and t1["next_scheduled"] == "2026-12-21 18:00:00", t1)
# a writer saves something new but does not publish: the timer does not publish it
article(pc, "未公開", "2026-12-20")
site.save_draft(pc)
t2 = site.serve_publish(work, now=D(2026, 12, 21, 18, 0, 0), if_due=True)
check(t2["status"] == "published" and t2["scheduled"] == [], t2)
check(os.path.isfile(os.path.join(www, "記事", "夕方.html")), "the scheduled article is published at its time")
check(not os.path.exists(os.path.join(www, "記事", "未公開.html")), "a saved but unpublished article stays unpublished")
t3 = site.serve_publish(work, now=D(2026, 12, 22), if_due=True)
check(t3["status"] == "unchanged" and t3["next_scheduled"] == "", t3)
# a real publish takes everything that was saved
p2 = site.serve_publish(work, now=D(2026, 12, 22))
check(p2["status"] == "published" and os.path.isfile(os.path.join(www, "記事", "未公開.html")), p2)

# ---------------------------------------------------------------- the command line
env = dict(os.environ)


def cli(*a, code=0):
    r = subprocess.run([sys.executable, "-m", "officepress", *a], capture_output=True, text=True,
                       encoding="utf-8", env=env)
    check(r.returncode == code, f"{a}: exit {r.returncode}\n{r.stdout}\n{r.stderr}")
    return r.stdout


out = cli("build", f, "--out", o2, "--now", "2026-12-21 09:00")
check("scheduled: 記事/60秒先.md" in out, out)
cli("build", f, "--now", "soon", code=2)
j = json.loads(cli("serve-publish", work, "--no-update", "--if-due", "--now", "2026-12-23", "--json"))
check(j["status"] == "unchanged", j)
article(f, "来年", "2999-01-01")          # far enough, whatever the day of the test
j = json.loads(cli("list", f, "--json"))
check(any(a["scheduled"] for a in j), "list --json has scheduled")
check("[scheduled]" in cli("list", f), "list shows the mark")

shutil.rmtree(root, ignore_errors=True)
print("schedule: ok")
