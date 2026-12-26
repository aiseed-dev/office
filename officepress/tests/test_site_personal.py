# Tests of a site of one person (`使い方 = "個人"`): the setup without a server, the Cloudflare
# token on this PC, publishing from this PC (with a fake cf_publish: no network), and which site
# the app opens when it is started from the icon. Run by tools/ci-officepress.sh. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_personal.py
import datetime
import json
import os
import shutil
import subprocess
import sys
import tempfile
import types

root = tempfile.mkdtemp(prefix="ow-personal-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh / Cloudflare settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"), APPDATA=os.path.join(home, "appdata"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

from officepress import _siteapp as app  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import _siteserver as server  # noqa: E402
from officepress import site  # noqa: E402


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a, **kw):
    try:
        fn(*a, **kw)
    except site.SiteError as e:
        return str(e)
    return ""


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


# ---------------------------------------------------------------- the setup
pc = os.path.join(root, "サイト")
check(app.start_folder() is None, "no site yet: the app starts with the setup")
for bad in ("Hanako", "-a", "a-", "a_b", "", "花子", "a" * 59):
    check("project name" in refused(site.setup_personal, pc, "題", "花子", bad), bad)
check(refused(site.setup_personal, pc, " ", "花子", "hanako-blog"), "a title is needed")
check(not os.path.exists(pc), "nothing is made when a value is wrong")
r = site.setup_personal(pc, '花子の"日記"', "山田 花子", "hanako-blog")
check(r == {"folder": pc, "status": "created", "project": "hanako-blog", "url": "https://hanako-blog.pages.dev/"}, r)
s = site.load_settings(pc)
check(not s.problems and s.title == "花子の”日記”" and s.mode == "個人" and s.target == "cloudflare", s)
check(site.setup_personal(pc, "別", "別", "other")["project"] == "hanako-blog", "run again: left as it is")
check(site.writer(pc)["name"] == "山田 花子", "the writer")
check(site.is_personal(pc) and app.is_personal_site(pc) and app.is_site(pc) and not app.is_site_clone(pc), "is a site")
full = os.path.join(root, "full")
os.makedirs(full)
open(os.path.join(full, "a.txt"), "w").close()
check("not empty" in refused(site.setup_personal, full, "題", "花子", "x"), "a folder with files is refused")
team = os.path.join(root, "team")
os.makedirs(team)
subprocess.run(["git", "init", "-q", team], check=True)
check("another repository" in refused(site.setup_personal, team, "題", "花子", "x"), "another repository is refused")
with open(os.path.join(full, "サイト.toml"), "w", encoding="utf-8") as f:
    f.write('使い方 = "三人"\n')
check(any("使い方" in p for p in site.load_settings(full).problems), "an unknown value is reported")

# ---------------------------------------------------------------- which site the app opens
os.chdir(root)
app.remember_folder(pc)
check(app.start_folder() == pc, "the site used last")
app.remember_folder(full)
check(app.start_folder() is None, "a folder that is not a site is not opened")
shutil.copytree(pc, os.path.join(home, "サイト"))
check(app.start_folder() == os.path.join(home, "サイト"), "the default folder")
os.chdir(pc)
check(os.path.samefile(app.start_folder(), pc), "the current folder comes first")
os.chdir(root)
shutil.rmtree(os.path.join(home, "サイト"), ignore_errors=True)

# ---------------------------------------------------------------- the token
ACCOUNT, TOKEN = "0123456789abcdef" * 2, "SECRET-" + "x" * 33
check("account ID" in refused(site.save_cloudflare, "abc", TOKEN), "a wrong account ID")
for bad in ("short", TOKEN + "\nR2_SECRET_ACCESS_KEY=x", TOKEN + " x"):
    e = refused(site.save_cloudflare, ACCOUNT, bad)
    check("API token" in e and "SECRET" not in e, e)
env_file = os.path.join(home, ".config", "cloudflare", "pages.env")
check(not os.path.exists(env_file) and site.check_cloudflare("x")["kind"] == "no_token", "nothing is kept yet")
os.makedirs(os.path.dirname(env_file))
with open(env_file, "w", encoding="utf-8") as f:
    f.write("# mine\nR2_ACCESS_KEY_ID=keep\nCLOUDFLARE_API_TOKEN=old\n")
os.environ["CLOUDFLARE_API_TOKEN"] = "old"      # as cf-publish leaves it after a publish
check(site.save_cloudflare(ACCOUNT, f" {TOKEN}\n") == env_file, "the path")
check(read(env_file) == f"# mine\nR2_ACCESS_KEY_ID=keep\nCLOUDFLARE_API_TOKEN={TOKEN}\nCLOUDFLARE_ACCOUNT_ID={ACCOUNT}\n",
      "the other lines are kept")
check("CLOUDFLARE_API_TOKEN" not in os.environ and ops._cloudflare_present(), "the new token is used")
if os.name != "nt":
    check(oct(os.stat(env_file).st_mode & 0o777) == "0o600", "only the user can read it")

# ---------------------------------------------------------------- publish (a fake cf_publish)
fake, fake_pages = types.ModuleType("cf_publish"), types.ModuleType("cf_publish.pages")
sent, answers = [], {"url": "https://1a2b3c.hanako-blog.pages.dev", "api": None, "exists": False}


class PagesError(Exception):
    pass


class Pages:
    def __init__(self, account, token):
        check(account == ACCOUNT and token == TOKEN, "the kept values are used")
        self.base, self.client = "https://api/accounts/" + account, None

    def project_exists(self, project):
        return answers["exists"]


def fake_request(client, method, url):
    check(method == "GET", "the check only reads")
    if answers["api"]:
        raise PagesError(answers["api"].format(url=url))


def fake_env():
    for line in read(env_file).splitlines():
        if "=" in line:
            os.environ.setdefault(*line.split("=", 1))


def fake_deploy(out, project, branch="main", create=True, exclude=()):
    if answers["api"]:
        raise PagesError(answers["api"])
    with open(os.path.join(out, "feed.xml"), encoding="utf-8") as f:
        sent.append((project, f.read(), sorted(os.listdir(out))))
    return types.SimpleNamespace(url=answers["url"])


fake.deploy, fake.pages = fake_deploy, fake_pages
fake_pages.Pages, fake_pages.PagesError, fake_pages._request = Pages, PagesError, fake_request
fake_pages._ok, fake_pages.load_env_file = (lambda r: r), fake_env
sys.modules.update({"cf_publish": fake, "cf_publish.pages": fake_pages})

check(site.check_cloudflare("hanako-blog") == {"ok": True, "kind": "ok", "exists": False, "detail": ""}, "the token works")
answers["exists"] = True
check("替わります" in app.explain_cloudflare(site.check_cloudflare("hanako-blog")), "a project that is there is told")
answers["api"] = "API error: {url}\n[{{\"code\": 10000, \"message\": \"Authentication error\"}}]"
c = site.check_cloudflare("hanako-blog")
check(c["kind"] == "refused" and "Authentication" in c["detail"] and ACCOUNT not in json.dumps(c), c)
answers["api"] = "network error: no route after 3 retries: GET {url}"
c = site.check_cloudflare("hanako-blog")
check(c["kind"] == "unreachable" and ACCOUNT not in json.dumps(c), c)
answers["api"] = None

p = site.new_article(pc, "はじめまして", ["日記"], "2026-12-01")
r = site.save_draft(pc)
check(r.status == "saved" and r.personal and not r.pushed and app.explain_save(r) == "保存しました。サイトには、公開したときに載ります。", r)
draft = site.new_article(pc, "書きかけ", ["日記"], "2026-12-02", True)
r = site.publish(pc)
check(r.status == "published" and r.personal and r.articles == 1 and r.url == "https://hanako-blog.pages.dev/", r)
check(len(sent) == 1 and sent[0][0] == "hanako-blog" and "書きかけ" not in sent[0][1], sent)
check("Cloudflare Pages" in app.explain_publish(r) and "https://hanako-blog.pages.dev/" in app.explain_publish(r), "the words")
check(site.status(pc)["changed"] == [], "the built pages are not recorded")
check("SECRET" not in json.dumps(ops._jsonable(r)) and "SECRET" not in subprocess.run(
    ["git", "-C", pc, "log", "-p"], capture_output=True, text=True, encoding="utf-8").stdout, "no token in the site")

# the name was taken, so Cloudflare gave a longer address: the setting is corrected and sent again
sent.clear()
answers["url"] = "https://9f8e7d.hanako-blog-4xy.pages.dev"
r = site.publish(pc)
check(r.status == "published" and r.url == "https://hanako-blog-4xy.pages.dev/" and len(sent) == 2, (r, len(sent)))
check(site.load_settings(pc).url == r.url and r.url in sent[1][1] and site.status(pc)["changed"] == [], "the address")
sent.clear()
check(site.publish(pc).url == "https://hanako-blog-4xy.pages.dev/" and len(sent) == 1, "once is enough")
# an address of one's own is not touched
toml = os.path.join(pc, "サイト.toml")
text = read(toml).replace("https://hanako-blog-4xy.pages.dev/", "https://example.com/")
with open(toml, "w", encoding="utf-8", newline="\n") as f:
    f.write(text)
check(site.publish(pc).url == "https://example.com/" and read(toml) == text, "one's own address")

# a scheduled article: nothing publishes it by itself, the app tells the writer
site.new_article(pc, "予約の記事", ["日記"], "2099-01-01")
r = site.publish(pc)
check(r.scheduled and r.next_scheduled.startswith("2099-01-01"), r)
check(not site.scheduled_due(pc) and site.scheduled_due(pc, datetime.datetime(2099, 1, 2)), "due")
check("--if-due" in site.serve_publish(pc, if_due=True)["error"], "the timer is for a server")

# the network is down: the changes stay on this PC
answers["api"] = "network error: down"
with open(p, "a", encoding="utf-8") as f:
    f.write("\n続き\n")
r = site.publish(pc)
check(r.status == "failed" and r.save.status == "saved" and "保存してあります" in app.explain_publish(r), r)
answers["api"] = None
os.remove(env_file)
os.environ.pop("CLOUDFLARE_API_TOKEN", None)
r = site.publish(pc)
check(r.status == "failed" and r.token_present is False and "トークンがありません" in app.explain_publish(r), r)

# ---------------------------------------------------------------- the command line
env = dict(os.environ, PYTHONPATH=os.path.dirname(os.path.dirname(os.path.abspath(site.__file__))))


def cli(*a, stdin="", code=0):
    r = subprocess.run([sys.executable, "-m", "officepress", *a], capture_output=True, text=True, encoding="utf-8",
                       env=env, input=stdin)
    check(r.returncode == code, f"{a}: exit {r.returncode}\n{r.stdout}\n{r.stderr}")
    return r.stdout + r.stderr


pc2 = os.path.join(root, "cli")
j = json.loads(cli("setup-personal", pc2, "--title", "会社", "--name", "太郎", "--project", "taro", "--json"))
check(j["status"] == "created" and site.is_personal(pc2), j)
out = cli("cloudflare", pc2, "--account-id", "abc", stdin=TOKEN + "\n", code=1)
check("account ID" in out and "SECRET" not in out, out)

# ---------------------------------------------------------------- the Python of the package
packaged = os.path.isfile(os.path.join(sys.prefix, "officepress-app"))      # the tests also run with the Python of the .deb
check(server.default_python() == (sys.executable if packaged else "python3")
      and ops._split_command("") == [server.default_python()], "the Python of the server")
prefix = sys.prefix
try:
    sys.prefix = os.path.join(root, "opt")
    os.makedirs(sys.prefix)
    open(os.path.join(sys.prefix, "officepress-app"), "w").close()
    check(server.default_python() == sys.executable, "the package runs its own Python")
    line = server.authorized_line("ssh-ed25519 AAAA x", "hanako", "/srv/blog.git")
    check(line.startswith(f'restrict,command="{sys.executable} -m officepress shell hanako'.replace("\\", "\\\\")), line)
finally:
    sys.prefix = prefix
steps = site.admin_instructions("ssh-ed25519 AAAA x", "site@example.com:/srv/blog.git", "ja")
check("officepress add-writer" in steps and server.PACKAGE_PYTHON + " -m officepress shell" in steps
      and "pip" not in steps, steps)

os.chdir(home)
shutil.rmtree(root, ignore_errors=True)
print("ok")
