# Tests of the server side of the site app: the forced command `officepress shell`, the list of
# writers, `add-writer` and the pre-receive hook. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_server.py
# Nothing here uses ssh, so it never touches ~/.ssh (the end-to-end part is in test_site_ops.py,
# behind OFFICEWORK_SSH_TEST=1).
import json
import os
import shutil
import subprocess
import sys
import tempfile

if os.name == "nt":
    # The server is a Unix account that ssh logs in to: the forced command replaces its process
    # (execvp), and the tests use links and a shell script. The writer's side is tested on
    # Windows by test_site_ops.py
    print("site server: skipped (the server does not run on Windows)")
    sys.exit(0)

# the real path: on a Mac the temporary folder is behind a link (/var is /private/var)
root = os.path.realpath(tempfile.mkdtemp(prefix="ow-siteserver-"))
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
os.environ.update(HOME=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND", "SSH_ORIGINAL_COMMAND", "OFFICEPRESS_WRITER"):
    os.environ.pop(k, None)

from officepress import _siteserver as srv  # noqa: E402
from officepress import site  # noqa: E402

PY_PATH = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))
env0 = dict(os.environ, PYTHONPATH=PY_PATH)


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def run(args, env=None, input=None, cwd=None):
    return subprocess.run(args, capture_output=True, text=True, encoding="utf-8", env=env or env0,
                          input=input or "", cwd=cwd, timeout=60)


def keygen(name):
    p = os.path.join(root, name)
    run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", p, "-C", name])
    return open(p + ".pub").read().strip()


def shell(writer, repo, command, work=None):
    env = dict(env0)
    if command is not None:
        env["SSH_ORIGINAL_COMMAND"] = command
    a = [sys.executable, "-m", "officepress", "shell", writer, "--repo", repo]
    return run(a + (["--work", work] if work else []), env=env)


# ---------------------------------------------------------------- the list of writers, add-writer
srvdir = os.path.join(root, "srv")
repo = os.path.join(srvdir, "blog.git")
work = os.path.join(srvdir, "blog")
ka, kb = keygen("ka"), keygen("kb")
check(srv.fingerprint(ka) == run(["ssh-keygen", "-l", "-f", os.path.join(root, "ka.pub")]).stdout.split()[1],
      "the fingerprint is the one ssh-keygen shows")
check(srv.writers_path(repo) == os.path.join(srvdir, "blog.書く人.toml"), srv.writers_path(repo))

authkeys = os.path.join(root, "authorized_keys")
a = site.add_writer(ka, "hanako", repo, "山田 花子", "hanako@example.com", record=True, append_to=authkeys)
check(a["role"] == "管理者" and a["recorded"] and a["fingerprint"].startswith("SHA256:"), a)
line = open(authkeys).read().strip()
check(line == a["line"] and line.startswith(f'restrict,command="{srv.default_python()} -m officepress shell hanako --repo '), line)
check(line.endswith(" " + " ".join(ka.split()[:2])), "the comment of the key is not copied")
b = site.add_writer(kb, "taro", repo, "鈴木 太郎", "taro@example.com", record=True)
check(b["role"] == "投稿者", b)
w = srv.load_writers(repo)
check(w["taro"]["名前"] == "鈴木 太郎" and w["hanako"]["鍵"] == a["fingerprint"], w)
for bad, why in ((dict(writer_id="hanako", public_key=keygen("kc")), "ID"),
                 (dict(writer_id="jiro", public_key=ka), "公開鍵"),
                 (dict(writer_id="jiro", public_key=keygen("kd"), name="鈴木 太郎"), "名前"),
                 (dict(writer_id="Bad Id", public_key=keygen("ke")), "ID"),
                 (dict(writer_id="jiro", public_key="not a key"), "公開鍵"),
                 (dict(writer_id="jiro", public_key=keygen("kf"), email="x"), "メール"),
                 (dict(writer_id="jiro", public_key=keygen("kg"), role="王様"), "役割")):
    kw = dict(repo=repo, name="次郎", email="jiro@example.com", record=True)
    kw.update(bad)
    try:
        site.add_writer(**kw)
        check(False, f"{bad} was accepted")
    except site.SiteError as e:
        check(why in str(e), (bad, str(e)))
check(len(srv.load_writers(repo)) == 2, "a refused writer is not recorded")
# without --record nothing is written, and a quote in the Python or the path stays one command
c = site.add_writer(keygen("kh"), "jiro", "/srv/my blog.git", "次郎", "jiro@example.com",
                    python="env A=1 /opt/py", work="/srv/w")
check(not c["recorded"] and "'/srv/my blog.git'" in c["line"] and "--work /srv/w" in c["line"]
      and "env A=1 /opt/py -m officepress shell jiro" in c["line"], c)
check(len(srv.load_writers(repo)) == 2, "no record")
# one line is one key: a line break in a path is refused, and nothing is written
before = (open(authkeys).read(), open(srv.writers_path(repo), encoding="utf-8").read())
for bad in (dict(repo=repo + "\nssh-ed25519 AAAA x"), dict(work="/srv/w\r\nx"), dict(python="py\n#"), dict(name="次\x1b郎")):
    kw = dict(public_key=keygen("kj" + str(len(str(bad)))), writer_id="jiro", repo=repo, name="次郎", email="jiro@example.com", record=True, append_to=authkeys)
    kw.update(bad)
    try:
        site.add_writer(**kw)
        check(False, f"{bad} was accepted")
    except site.SiteError:
        pass
check(before == (open(authkeys).read(), open(srv.writers_path(repo), encoding="utf-8").read()), "a refused writer is written")
fresh = os.path.join(root, "new", "authorized_keys")
site.add_writer(keygen("kk"), "jiro", repo, "次郎", "jiro@example.com", append_to=fresh)
check(os.name == "nt" or os.stat(fresh).st_mode & 0o777 == 0o600, "only the account reads authorized_keys")
j = json.loads(run([sys.executable, "-m", "officepress", "add-writer", "jiro", "--repo", repo, "--name", "次郎",
                    "--email", "jiro@example.com", "--key", keygen("ki"), "--json"]).stdout)
check(j["line"].startswith("restrict,command=") and not j["recorded"], j)

# ---------------------------------------------------------------- the repository and its hook
init = srv.server_init(repo, work, "main")
check(init["bare"] == "created" and init["work"] == "created" and init["hook"] == "installed", init)
check(srv.server_init(repo, work, "main")["hook"] == "exists", "run again")
hook = os.path.join(repo, "hooks", "pre-receive")
check(os.access(hook, os.X_OK) and srv.HOOK_MARK in open(hook).read(), "the hook is installed")
# the hook runs the Python of this server; here it needs the package path
hook_text = open(hook).read().replace("exec ", f"export PYTHONPATH={PY_PATH}\nexec ")
open(hook, "w").write(hook_text)


def clone(name, who, mail):
    d = os.path.join(root, name)
    run(["git", "clone", "-q", repo, d])
    run(["git", "-C", d, "symbolic-ref", "HEAD", "refs/heads/main"])
    run(["git", "-C", d, "config", "user.name", who])
    run(["git", "-C", d, "config", "user.email", mail])
    return d


def commit_push(d, text, writer, author=None, ref="HEAD:refs/heads/main", force=False):
    with open(os.path.join(d, "a.txt"), "a") as f:
        f.write(text)
    run(["git", "-C", d, "add", "-A"])
    e = dict(env0)
    if author:
        e.update(GIT_AUTHOR_NAME=author[0], GIT_AUTHOR_EMAIL=author[1])
    r = run(["git", "-C", d, "commit", "-q", "-m", text], env=e)
    check(r.returncode == 0, r.stderr)
    e = dict(env0)
    if writer:
        e[srv.WRITER_ENV] = writer
    return run(["git", "-C", d, "push", "-q"] + (["-f"] if force else []) + ["origin", ref], env=e)


pa = clone("pa", "山田 花子", "hanako@example.com")
r = commit_push(pa, "1\n", "hanako")
check(r.returncode == 0, r.stderr)
# the same name, but the key is Taro's: refused with a plain message
r = commit_push(pa, "2\n", "taro")
check(r.returncode != 0 and "hook declined" in r.stderr and "鈴木 太郎" in r.stderr and "山田 花子" in r.stderr, r.stderr)
# a commit whose author is another writer's name (the committer is the pusher)
r = commit_push(pa, "3\n", "hanako", author=("鈴木 太郎", "taro@example.com"))
check(r.returncode != 0 and "作った人" in r.stderr, r.stderr)
# a right name with another e-mail
run(["git", "-C", pa, "reset", "-q", "--hard", "origin/main"])
run(["git", "-C", pa, "config", "user.email", "other@example.com"])
r = commit_push(pa, "4\n", "hanako")
check(r.returncode != 0 and "hanako@example.com" in r.stderr, r.stderr)
run(["git", "-C", pa, "reset", "-q", "--hard", "origin/main"])
run(["git", "-C", pa, "config", "user.email", "hanako@example.com"])
# a push without a writer (not through the forced command) is refused while the list exists
r = commit_push(pa, "5\n", None)
check(r.returncode != 0 and "書く人が分かりません" in r.stderr, r.stderr)
run(["git", "-C", pa, "reset", "-q", "--hard", "origin/main"])
# Taro's own commit passes, and old commits of other writers are not checked again
pt = clone("pt", "鈴木 太郎", "taro@example.com")
r = commit_push(pt, "6\n", "taro")
check(r.returncode == 0, r.stderr)
# nobody rewrites or removes what was saved
run(["git", "-C", pt, "reset", "-q", "--hard", "HEAD~1"])
r = commit_push(pt, "7\n", "taro", force=True)
check(r.returncode != 0, "a forced push is refused")
r = run(["git", "-C", pt, "push", "-q", "origin", ":refs/heads/main"], env=dict(env0, **{srv.WRITER_ENV: "taro"}))
check(r.returncode != 0, "a branch cannot be removed")
# no list of writers: nothing is checked (a repository without the app's setup)
os.rename(srv.writers_path(repo), srv.writers_path(repo) + ".off")
run(["git", "-C", pt, "fetch", "-q"])
run(["git", "-C", pt, "reset", "-q", "--hard", "origin/main"])
r = commit_push(pt, "8\n", None)
check(r.returncode == 0, r.stderr)
os.rename(srv.writers_path(repo) + ".off", srv.writers_path(repo))

# ---------------------------------------------------------------- the forced command
r = shell("hanako", repo, None)
check(r.returncode != 0 and "ログイン" in r.stderr, r.stderr)
for cmd in ("sh -c id", "rm -rf /", "ls", "git-receive-pack /etc", "git-upload-pack '../x.git'", "bash",
            "git-receive-pack /srv/other.git", "git-upload-pack", "git-upload-pack a b",
            f"git-upload-pack {repo}; id", f"git-receive-pack {repo} --extra", "git config -l",
            "officepress-publish --evil", "officepress-setup-server -bad", "officepress-setup-server main /tmp/x",
            "scp -t /tmp", "python3 -c 'print(1)'", "'unclosed"):
    r = shell("hanako", repo, cmd, work)
    check(r.returncode != 0 and r.returncode != 127 and "officepress:" in r.stderr and not r.stdout, (cmd, r))
check(shell("nobody", repo, f"git-upload-pack {repo}").returncode != 0, "a writer who is not listed")
r = shell("nobody", repo, "officepress-check")
check("書く人の一覧にありません" in r.stderr, r.stderr)
# a path that leads out through a link or `..`
os.symlink(repo, os.path.join(srvdir, "link.git"))
os.makedirs(os.path.join(srvdir, "x"), exist_ok=True)
for p in (os.path.join(srvdir, "x", "..", "..", "srv", "other.git"), os.path.join(srvdir, "blog.git", "hooks"),
          os.path.join(srvdir, "blog"), "/"):
    r = shell("hanako", repo, f"git-upload-pack '{p}'")
    check(r.returncode != 0 and "このリポジトリー" in r.stderr, (p, r.stderr))
# the repository itself (also through `..` and a link) is accepted: git-upload-pack ends at once
for p in (repo, os.path.join(srvdir, "x", "..", "blog.git"), os.path.join(srvdir, "link.git")):
    r = shell("hanako", repo, f"git-upload-pack '{p}'")
    check("refs/heads/main" in r.stdout and "officepress:" not in r.stderr, (p, r))
# receive-pack and upload-pack work for a real clone through the forced command
fake = os.path.join(root, "fakessh")
with open(fake, "w") as f:
    f.write(f"#!/bin/sh\n# usage: fakessh <host> <command>: the forced command of Hanako's key\n"
            f"shift\nexport SSH_ORIGINAL_COMMAND=\"$1\"\nexec {sys.executable} -m officepress shell hanako --repo {repo}\n")
os.chmod(fake, 0o755)
e = dict(env0, GIT_SSH_COMMAND=fake)
d = os.path.join(root, "viashell")
r = run(["git", "clone", "-q", "site@host:" + repo, d], env=e)
check(r.returncode == 0, r.stderr)
run(["git", "-C", d, "config", "user.name", "山田 花子"])
run(["git", "-C", d, "config", "user.email", "hanako@example.com"])
with open(os.path.join(d, "b.txt"), "w") as f:
    f.write("through the shell\n")
run(["git", "-C", d, "add", "-A"])
run(["git", "-C", d, "commit", "-q", "-m", "b"])
r = run(["git", "-C", d, "push", "-q", "origin", "HEAD:refs/heads/main"], env=e)
check(r.returncode == 0, r.stderr)
run(["git", "-C", d, "config", "user.name", "鈴木 太郎"])
with open(os.path.join(d, "b.txt"), "a") as f:
    f.write("again\n")
run(["git", "-C", d, "commit", "-q", "-a", "-m", "c"])
r = run(["git", "-C", d, "push", "-q", "origin", "HEAD:refs/heads/main"], env=e)
check(r.returncode != 0 and "山田 花子" in r.stderr, "the shell sets the writer for the hook: " + r.stderr)
# the other allowed commands
r = shell("hanako", repo, "officepress-check")
check(r.returncode == 0 and "git-ok" in r.stdout and json.loads(r.stdout.splitlines()[1])["name"] == "山田 花子", r)
r = shell("taro", repo, "officepress-whoami")
check(json.loads(r.stdout)["role"] == "投稿者", r)
r = shell("hanako", repo, "officepress-setup-server main", work)
check(r.returncode == 0 and "bare: exists" in r.stdout and "hook: " in r.stdout, r)

# the role: who makes the site, who publishes, who only saves
for i, role in enumerate(srv.ROLES):
    site.add_writer(keygen(f"role{i}"), f"w{i}", repo, f"人{i}", f"w{i}@example.com", role=role, record=True)
nosite = os.path.join(srvdir, "new.git")
for i, role in enumerate(srv.ROLES):
    # a site that is there: nobody is stopped in the first setup, and only an administrator changes it
    os.remove(hook)
    r = shell(f"w{i}", repo, "officepress-setup-server main", work)
    check(r.returncode == 0 and "bare: exists" in r.stdout and f"work_copy: {work}" in r.stdout, (role, r))
    check(os.path.isfile(hook) == (role == "管理者"), (role, "the hook"))
    with open(hook, "w") as f:
        f.write(hook_text)
    os.chmod(hook, 0o755)
    site.add_writer(keygen(f"new{i}"), f"w{i}", nosite, f"人{i}", f"w{i}@example.com", role=role, record=True)
    if role != "管理者":
        # half of a site is not a site
        for half in (False, True):
            if half:
                run(["git", "init", "-q", "--bare", nosite])
            r = shell(f"w{i}", nosite, "officepress-setup-server main")
            check(r.returncode == 126 and "管理者だけ" in r.stderr and role in r.stderr and not r.stdout, (role, r))
        check(not os.path.exists(nosite[:-4]), "nothing is made")
        shutil.rmtree(nosite)
    r = shell(f"w{i}", repo, "officepress-publish", work)
    if role == "寄稿者":
        check(r.returncode == 126 and "公開できるのは" in r.stderr and "寄稿者" in r.stderr and not r.stdout, r)
    else:
        check(r.returncode != 126 and json.loads(r.stdout)["status"], (role, r))
    r = shell(f"w{i}", repo, "officepress-inquiries list")
    check((r.returncode == 0) == (role in srv.INQUIRY_ROLES), (role, r))
    d2 = clone(f"role-{i}", f"人{i}", f"w{i}@example.com")
    r = commit_push(d2, f"{role}\n", f"w{i}")
    check((r.returncode == 0) == (role != "寄稿者"), "who changes any file: " + r.stderr)
check(srv.publish_refusal("王様") and not srv.publish_refusal("投稿者"), "a role that is not known may not publish")

# a contributor (人3) saves only their own drafts: what differs between the server and the push counts
c3 = os.path.join(root, "role-3")
run(["git", "-C", c3, "reset", "-q", "--hard", "origin/main"])


def put(folder, files, who):
    """Writes the files (None: removes one), commits and pushes. Returns the result of the push."""
    for rel, text in files.items():
        path = os.path.join(folder, *rel.split("/"))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if os.path.lexists(path):
            os.remove(path)
        if text is not None:
            with open(path, "w", encoding="utf-8") as fh:
                fh.write(text)
    run(["git", "-C", folder, "add", "-A"])
    run(["git", "-C", folder, "commit", "-q", "--allow-empty", "-m", "x"])
    return run(["git", "-C", folder, "push", "-q", "origin", "HEAD:refs/heads/main"], env=dict(env0, **{srv.WRITER_ENV: who}))


def post(author="人3", draft=True, body="文"):
    return f"---\ntitle: 題\ndate: 2026-12-20\n" + (f"author: {author}\n" if author else "") \
        + ("draft: true\n" if draft else "") + f"---\n\n{body}\n"


A = "記事/2026/"
d1 = os.path.join(root, "role-1")          # an editor
run(["git", "-C", d1, "pull", "-q", "--no-rebase"])
r = put(d1, {A + "theirs.md": post("人1"), A + "live.md": post(draft=False), A + "mine.md": post(), "会社.md": "# 会社\n",
             "ごみ箱/" + A + "old.md": post("人1")}, "w1")
check(r.returncode == 0, r.stderr)
run(["git", "-C", c3, "pull", "-q", "--no-rebase"])
adoc = "= 題\n:date: 2026-12-20\n:author: 人3\n:draft: true\n\n文\n"
page = ('<html><head><title>題</title><meta name="date" content="2026-12-20"><meta name="author" content="人3">'
        '<meta name="draft" content="true"></head><body>文</body></html>')
for files in ({A + "new.md": post()}, {A + "new.adoc": adoc}, {A + "new.html": page}, {A + "mine.md": post(body="直した")},
              {A + "new.md": None}, {A + "mine.md": None, "ごみ箱/" + A + "mine.md": post()}, {"ごみ箱/" + A + "mine.md": None, A + "mine.md": post()}):
    r = put(c3, files, "w3")
    check(r.returncode == 0, (list(files), r.stderr))
for files, why in (({A + "x.md": post(draft=False)}, "下書きではありません"), ({A + "x.adoc": adoc.replace(":draft: true\n", "")}, "下書きではありません"),
                   ({A + "x.html": page.replace('content="true"', 'content="false"')}, "下書きではありません"),
                   ({A + "x.md": post("人1")}, "投稿者は「人1」"), ({A + "x.md": post("")}, "投稿者がありません"),
                   ({A + "x.md": post("[人3, 人1]")}, "投稿者は"),
                   ({A + "mine.md": post(draft=False)}, "下書きではありません"), ({A + "mine.md": post("人1")}, "投稿者は「人1」"),
                   ({A + "theirs.md": post()}, "投稿者は「人1」"), ({A + "theirs.md": None}, "投稿者は「人1」"),
                   ({A + "live.md": post()}, "下書きではありません"), ({A + "live.md": None}, "下書きではありません"),
                   ({"ごみ箱/" + A + "old.md": None}, "投稿者は「人1」"),
                   ({"会社.md": post()}, "投稿ではありません"), ({"x.md": post()}, "投稿ではありません"),
                   ({"デザイン/記事/x.html": page}, "投稿ではありません"), ({"画像/2026/x.png": "x"}, "投稿ではありません"),
                   ({A + "x.png": "x"}, "投稿ではありません"), ({A + ".x.md": post()}, "投稿ではありません"),
                   ({"記事2/x.md": post()}, "投稿ではありません"), ({"コメント/" + A + "mine/1.md": post()}, "投稿ではありません"),
                   # the folder of the posts is the one of the settings on the server
                   ({"サイト.toml": "記事のフォルダー = \"デザイン\"\n", "デザイン/page.html": page}, "「デザイン/page.html」は、投稿ではありません"),
                   # one own draft does not carry the rest
                   ({A + "mine.md": post(body="また"), A + "live.md": None}, "live.md")):
    r = put(c3, files, "w3")
    check(r.returncode != 0 and "自分の下書きだけ" in r.stderr and why in r.stderr, (list(files), r.stderr))
    # taken back in a later commit: the push goes through, with the two commits in it
    run(["git", "-C", c3, "checkout", "-q", "origin/main", "--", "."])
    extra = [n for n in files if run(["git", "-C", c3, "cat-file", "-e", "origin/main:" + n]).returncode]
    r = put(c3, {n: None for n in extra}, "w3")
    check(r.returncode == 0, ("taken back", list(files), r.stderr))
    run(["git", "-C", c3, "fetch", "-q"])
# a link, another branch, a tag
os.symlink("mine.md", os.path.join(c3, *(A + "link.md").split("/")))
r = put(c3, {}, "w3")
check(r.returncode != 0 and "普通のファイルではありません" in r.stderr, r.stderr)
run(["git", "-C", c3, "reset", "-q", "--hard", "origin/main"])
for ref in ("HEAD:refs/heads/other", "HEAD:refs/tags/v1"):
    r = run(["git", "-C", c3, "push", "-q", "origin", ref], env=dict(env0, **{srv.WRITER_ENV: "w3"}))
    check(r.returncode != 0 and "送れません" in r.stderr, r.stderr)
# the others go on as before
run(["git", "-C", d1, "pull", "-q", "--no-rebase"])
r = put(d1, {A + "mine.md": post(draft=False), "会社.md": "# 会社案内\n"}, "w1")
check(r.returncode == 0, r.stderr)
# a merge of the server's changes is no change of the contributor
r = put(c3, {A + "after.md": post()}, "w3")
check(r.returncode != 0, "behind the server")
run(["git", "-C", c3, "pull", "-q", "--no-rebase"])
r = put(c3, {}, "w3")
check(r.returncode == 0, r.stderr)
# many reasons are cut, and an empty repository takes nothing but drafts
many = srv.check_drafts({"writer": {"役割": "寄稿者", "名前": "人3"}, "git_dir": repo, "updates": [("a", "b", f"refs/heads/x{n}") for n in range(30)]})
check(len(many) == 12 and "20 件" in many[-1], many)
got = srv.draft_problems(c3, "", "HEAD", "人3")
check("会社.md" in [p for p, _k, _w in got] and A + "after.md" not in [p for p, _k, _w in got], got)
run(["git", "-C", d, "pull", "-q", "--no-rebase"], env=e)

# a link that was pushed does not put a file of the server on a page, also in a copy made before
secret = os.path.join(root, "secret.md")
with open(secret, "w") as f:
    f.write("# SECRET-DATA\n")
run(["git", "-C", d, "config", "user.name", "山田 花子"])
run(["git", "-C", d, "reset", "-q", "--hard", "origin/main"])
os.symlink(secret, os.path.join(d, "link.md"))
with open(os.path.join(d, "サイト.toml"), "w", encoding="utf-8") as f:
    f.write(f"タイトル = \"x\"\n公開先 = \"folder\"\n公開フォルダー = '{root}/www'\n")
run(["git", "-C", d, "add", "-A"])
run(["git", "-C", d, "commit", "-q", "-m", "link"])
r = run(["git", "-C", d, "push", "-q", "origin", "HEAD:refs/heads/main"], env=e)
check(r.returncode == 0, r.stderr)
for old in (False, True):
    if old:
        run(["git", "-C", work, "config", "--unset-all", "core.symlinks"])
        os.remove(os.path.join(work, "link.md"))
        run(["git", "-C", work, "checkout", "-q", "--", "link.md"])
        check(os.path.islink(os.path.join(work, "link.md")), "the old state")
    r = shell("hanako", repo, "officepress-publish", work)
    check(json.loads(r.stdout)["status"] == "published", r)
    check(not os.path.islink(os.path.join(work, "link.md")), "a link in the working copy")
    with open(os.path.join(root, "www", "link.html"), encoding="utf-8") as f:
        check("SECRET-DATA" not in f.read(), "a file of the server is on a page")

shutil.rmtree(root, ignore_errors=True)
print("site server: ok")
