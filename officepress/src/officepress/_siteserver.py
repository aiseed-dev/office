"""The server side of the site app: who may do what over ssh.

All writers share one account on the server. Each writer's key is registered in that account's
`authorized_keys` with a forced command, so that the server knows which key is used and what
it may do:

    restrict,command="python3 -m officepress shell <id> --repo /srv/blog.git" ssh-ed25519 AAAA...

`shell` reads `SSH_ORIGINAL_COMMAND` and runs only the commands that the app needs (see
`ALLOWED`). It tells git who is pushing through the environment variable `OFFICEPRESS_WRITER`.
The `pre-receive` hook of the bare repository (`hook_pre_receive`) compares the author and the
committer of every pushed commit with that writer, so that nobody can send a change in another
writer's name.

The list of writers is the file `<repository without .git>.書く人.toml`, next to the bare
repository. It is outside the working tree and outside the git directory, so a push cannot
change it, and it exists before the repository does. Only the account's owner (the
administrator) can write it, with `officepress add-writer --record`. The role decides who
makes the site on the server (`SETUP_ROLES`), who publishes (`PUBLISH_ROLES`) and who reads
the messages of the contact forms (`INQUIRY_ROLES`). A contributor (`DRAFT_ROLES`) can save
only their own drafts: the hook looks at every file that a push changes (`draft_problems`).
The hook is built from a list of checks (`CHECKS`).
"""

from __future__ import annotations

import base64
import hashlib
import json
import os
import re
import shlex
import subprocess
import sys

__all__ = ["ROLES", "ALLOWED", "writers_path", "load_writers", "fingerprint", "add_writer",
           "authorized_line", "shell", "hook_pre_receive", "server_init", "HOOK_MARK", "WRITER_ENV"]

ROLES = ("管理者", "編集者", "投稿者", "寄稿者")
WRITER_ENV = "OFFICEPRESS_WRITER"
HOOK_MARK = "# officepress pre-receive hook"
_ID = re.compile(r"^[a-z0-9][a-z0-9_-]{0,31}$")
_BRANCH = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,100}$")
_ZERO = "0" * 40

# What a key may ask for over ssh (the first word of the command)
ALLOWED = ("git-receive-pack", "git-upload-pack", "officepress-check", "officepress-whoami",
           "officepress-setup-server", "officepress-publish", "officepress-inquiries",
           "officepress-members", "officepress-orders")
# The messages of the contact forms hold names and addresses (in WordPress, Flamingo shows them to
# the administrators only)
INQUIRY_ROLES = ("管理者", "編集者")
ORDER_ROLES = ("管理者", "編集者")      # as the messages: names and addresses (`_orders`)
MEMBER_ROLES = ("管理者",)       # who has `list_users` in WordPress
MAX_INPUT = 1024 * 1024
SETUP_ROLES = ("管理者",)
PUBLISH_ROLES = ("管理者", "編集者", "投稿者")      # who has `publish_posts` in WordPress
DRAFT_ROLES = ("寄稿者",)       # who can change only their own drafts


class ServerError(Exception):
    """A refusal or failure with a message for people."""


# ---------------------------------------------------------------- the list of writers


def writers_path(repo: str) -> str:
    p = os.path.realpath(os.path.expanduser(repo)).rstrip(os.sep)
    if p.endswith(".git"):
        p = p[:-4]
    return p + ".書く人.toml"


def _parse(text: str) -> dict:
    from .site import _mini_toml
    return {k: v for k, v in _mini_toml(text).items() if isinstance(v, dict)}


def load_writers(repo: str) -> dict:
    """id -> {"名前", "メール", "役割", "鍵"} ({} if there is no file)."""
    p = writers_path(repo)
    if not os.path.isfile(p):
        return {}
    with open(p, encoding="utf-8") as f:
        return _parse(f.read())


def _save_writers(repo: str, writers: dict):
    lines = ["# 書く人の一覧です。officepress add-writer が書きます。手では書き換えません。\n"]
    for wid, w in writers.items():
        lines.append(f"\n[{wid}]\n名前 = \"{w['名前']}\"\nメール = \"{w['メール']}\"\n役割 = \"{w['役割']}\"\n"
                     f"鍵 = \"{w.get('鍵', '')}\"\n")
    p = writers_path(repo)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    tmp = p + ".tmp"
    with open(tmp, "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(lines))
    os.replace(tmp, p)


def fingerprint(public_key: str) -> str:
    """`SHA256:...` of a public key line (`ssh-ed25519 AAAA... comment`), as ssh-keygen shows it."""
    parts = public_key.strip().split()
    if len(parts) < 2 or not re.match(r"^(ssh-|ecdsa-|sk-)", parts[0]):
        raise ServerError("これは公開鍵ではありません(`ssh-ed25519 AAAA…` の形の 1 行です)")
    try:
        blob = base64.b64decode(parts[1], validate=True)
    except ValueError:
        raise ServerError("公開鍵の文字が正しくありません")
    return "SHA256:" + base64.b64encode(hashlib.sha256(blob).digest()).decode().rstrip("=")


# where the .deb puts its Python (packaging/make-officepress.sh)
PACKAGE_PYTHON = "/opt/officepress/python/bin/python3"


def packaged() -> bool:
    """True when this Python is the one inside the aiseed press package (`.deb`, `.dmg` or
    `setup.exe`). The package puts the file `officepress-app` in the folder of its Python."""
    return os.path.isfile(os.path.join(sys.prefix, "officepress-app"))


def default_python() -> str:
    """The command that runs a Python with `officepress` on this machine."""
    return sys.executable if packaged() else "python3"


def authorized_line(public_key: str, writer_id: str, repo: str, python: str | None = None,
                    work: str | None = None) -> str:
    """The `authorized_keys` line of a writer. `python` is the server's Python (it may be
    `env NAME=value /path/python`); it is written as it is. The default is `default_python()`."""
    python = python or default_python()
    if any(re.search(r"[\x00-\x1f\x7f]", x) for x in (python, writer_id, repo, work or "")):
        raise ServerError("パスに、改行などの制御文字は使えません")       # one line is one key
    parts = public_key.strip().split()
    key = " ".join(parts[:2])
    cmd = f"{python} -m officepress shell {writer_id} --repo {shlex.quote(repo)}"
    if work:
        cmd += f" --work {shlex.quote(work)}"
    return 'restrict,command="' + cmd.replace("\\", "\\\\").replace('"', '\\"') + '" ' + key


def add_writer(public_key: str, writer_id: str, repo: str, name: str, email: str,
               role: str | None = None, python: str | None = None, work: str | None = None,
               record: bool = False, append_to: str | None = None) -> dict:
    """Makes the `authorized_keys` line for a writer. With `record`, also writes the writer
    in the list on this server (it is checked first: the id, the name and the key must be new).
    With `append_to`, adds the line to that file (the account's `~/.ssh/authorized_keys`).
    Returns `id`, `fingerprint`, `role`, `line` and `recorded`."""
    if not _ID.match(writer_id or ""):
        raise ServerError("書く人の ID は、英小文字・数字・- と _ だけで、32 字までにしてください")
    name = " ".join((name or "").split())
    if not name or re.search(r'["\x00-\x1f\x7f]', name):
        raise ServerError("書く人の名前を書いてください(\" は使えません)")
    email = (email or "").strip()
    if not re.match(r"^[^\s@\"]+@[^\s@\"]+$", email):
        raise ServerError("メールアドレスの形が正しくありません")
    if role is not None and role not in ROLES:
        raise ServerError("役割は " + "・".join(ROLES) + " のどれかです")
    if not os.path.isabs(repo):
        raise ServerError("リポジトリーは絶対パスで書いてください")
    fp = fingerprint(public_key)
    line = authorized_line(public_key, writer_id, repo, python, work)      # refuses before anything is written
    writers = load_writers(repo)
    if record:
        if writer_id in writers:
            raise ServerError(f"ID「{writer_id}」はもう使われています")
        if any(w["名前"] == name for w in writers.values()):
            raise ServerError(f"名前「{name}」はもう使われています")
        if any(fp in w.get("鍵", "").split() for w in writers.values()):
            raise ServerError("この公開鍵は、もう別の書く人に登録されています")
        role = role or ("投稿者" if writers else "管理者")
        writers[writer_id] = {"名前": name, "メール": email, "役割": role, "鍵": fp}
        _save_writers(repo, writers)
    role = role or ("投稿者" if writers else "管理者")
    if append_to:
        path = os.path.expanduser(append_to)
        os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
        with open(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600), "a", encoding="utf-8", newline="\n") as f:
            f.write(line + "\n")
        os.chmod(path, 0o600)        # a file that was there
    return {"id": writer_id, "fingerprint": fp, "role": role, "line": line, "recorded": record,
            "writers_file": writers_path(repo) if record else ""}


# ---------------------------------------------------------------- the forced command


def _refuse(msg: str, code: int = 126) -> int:
    print("officepress: " + msg, file=sys.stderr)
    return code


def role_refusal(what: str, roles: tuple, role: str) -> str:
    """Why a writer with this role may not do `what` ("" if the role may)."""
    return "" if role in roles else f"{what}のは、{'、'.join(roles)}だけです。あなたの役割は「{role}」です"


def publish_refusal(role: str) -> str:
    return role_refusal("公開できる", PUBLISH_ROLES, role)


def _git_path(repo: str, given: str) -> bool:
    """True if `given` (the path in a git command) is the repository itself."""
    g = given
    if g.startswith("/~/"):
        g = "~/" + g[3:]
    g = os.path.expanduser(g)
    return os.path.realpath(g) == os.path.realpath(repo)


def shell(writer_id: str, repo: str, work: str | None = None, command: str | None = None,
          python: str | None = None) -> int:
    """The forced command of a writer's key. Reads `SSH_ORIGINAL_COMMAND` (or `command`), runs
    what is allowed and returns the exit code. Everything else is refused (exit code 126)."""
    cmd = os.environ.get("SSH_ORIGINAL_COMMAND") if command is None else command
    if not os.path.isabs(repo):
        return _refuse("サーバーの設定が正しくありません(--repo は絶対パスです)")
    writers = load_writers(repo)
    w = writers.get(writer_id)
    if w is None:
        return _refuse(f"この鍵の書く人「{writer_id}」は、書く人の一覧にありません。管理者に知らせてください")
    if not cmd:
        return _refuse("この鍵では、ログインして使うことはできません。アプリから使ってください")
    try:
        argv = shlex.split(cmd)
    except ValueError:
        argv = []
    if not argv or argv[0] not in ALLOWED:
        return _refuse("このコマンドは使えません: " + cmd[:80].replace("\n", " "))
    env = dict(os.environ)
    env[WRITER_ENV] = writer_id
    from . import _siteops
    work = work or _siteops._default_work_copy(repo)
    word, args = argv[0], argv[1:]
    if word in ("git-receive-pack", "git-upload-pack"):
        if len(args) != 1 or not _git_path(repo, args[0]):
            return _refuse("このリポジトリーは使えません(サイトのリポジトリーだけです)")
        os.execvpe("git", ["git", word[4:], repo], env)
        return 127  # not reached
    if word == "officepress-check":
        import shutil
        if not shutil.which("git"):
            return _refuse("サーバーに git が入っていません", 127)
        print("git-ok")
        print(json.dumps({"id": writer_id, "name": w["名前"], "email": w["メール"], "role": w["役割"]},
                         ensure_ascii=False))
        return 0
    if word == "officepress-whoami":
        print(json.dumps({"id": writer_id, "name": w["名前"], "email": w["メール"], "role": w["役割"]},
                         ensure_ascii=False))
        return 0
    if word == "officepress-setup-server":
        if len(args) not in (1, 2) or not _BRANCH.match(args[0]) or (len(args) == 2 and args[1] != work):
            return _refuse("officepress-setup-server は、ブランチ名と(あれば)設定のとおりの作業コピーだけを受け付けます")
        no = role_refusal("サーバーにサイトを作れる", SETUP_ROLES, w["役割"])
        if no:
            # every writer does this step of the first setup: a site that is there is only reported
            if not (_is_bare(repo) and os.path.isdir(os.path.join(work, ".git"))):
                return _refuse(no + "。管理者がサイトを作った後に、もう一度試してください")
            print(f"bare: exists\nwork: exists\nwork_copy: {work}\nrepository: {repo}")
            return 0
        try:
            for k, v in server_init(repo, work, args[0], python).items():
                print(f"{k}: {v}")
        except ServerError as e:
            return _refuse(str(e), 1)
        return 0
    if word == "officepress-publish":
        if any(a not in ("--no-update",) for a in args):
            return _refuse("officepress-publish は --no-update だけを受け付けます")
        no = publish_refusal(w["役割"])
        if no:
            return _refuse(no)
        os.environ[WRITER_ENV] = writer_id
        r = _siteops.serve_publish(work, update="--no-update" not in args)
        print(json.dumps(r, ensure_ascii=False))
        return 0 if r["status"] == "published" else 1
    if word == "officepress-inquiries":
        no = role_refusal("受信メッセージを見られる", INQUIRY_ROLES, w["役割"])
        if no:
            return _refuse(no)
        from . import _inquiries
        try:
            print(json.dumps(_inquiries.command(repo, args), ensure_ascii=False))
        except (_siteops.SiteError, OSError, ValueError) as e:
            return _refuse(str(e), 1)
        return 0
    if word == "officepress-members":
        no = role_refusal("会員を見られる", MEMBER_ROLES, w["役割"])
        if no:
            return _refuse(no)
        from . import _members
        try:
            data = json.loads(sys.stdin.buffer.read(MAX_INPUT)) if args == ["add"] else None
            print(json.dumps(_members.command(repo, work, args, data), ensure_ascii=False))
        except (_siteops.SiteError, OSError, ValueError) as e:
            return _refuse(str(e), 1)
        return 0
    if word == "officepress-orders":
        no = role_refusal("注文と在庫数を扱える", ORDER_ROLES, w["役割"])
        if no:
            return _refuse(no)
        from . import _orders
        try:
            data = json.loads(sys.stdin.buffer.read(MAX_INPUT)) if args and args[0] in _orders.WITH_DATA else None
            print(json.dumps(_orders.command(repo, work, args, data, w["名前"]), ensure_ascii=False))
        except (_siteops.SiteError, OSError, ValueError) as e:
            return _refuse(str(e), 1)
        return 0
    return _refuse("このコマンドは使えません")


# ---------------------------------------------------------------- the repository and its hook


def _git(*args, cwd=None, check=True):
    r = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8",
                       env=dict(os.environ, LC_ALL="C", GIT_TERMINAL_PROMPT="0"))
    if check and r.returncode != 0:
        raise ServerError(f"git {args[0]}: {(r.stderr or r.stdout).strip()}")
    return r


def _is_bare(repo: str) -> bool:
    return _git("-C", repo, "rev-parse", "--is-bare-repository", check=False).returncode == 0


def server_init(repo: str, work: str, branch: str = "main", python: str | None = None) -> dict:
    """Makes the bare repository (with the `pre-receive` hook) and the working copy for builds.
    Safe to run again. Returns `bare` and `work` ("created" | "exists") and `hook`
    ("installed" | "exists"), `work_copy` and `repository`."""
    import shutil
    if not shutil.which("git"):
        raise ServerError("サーバーに git が入っていません")
    out = {}
    if _is_bare(repo):
        out["bare"] = "exists"
    else:
        os.makedirs(os.path.dirname(os.path.abspath(repo)), exist_ok=True)
        _git("init", "-q", "--bare", "-b", branch, repo)
        out["bare"] = "created"
    # nobody can rewrite or remove what has been saved
    _git("-C", repo, "config", "receive.denyNonFastForwards", "true")
    _git("-C", repo, "config", "receive.denyDeletes", "true")
    hook = os.path.join(repo, "hooks", "pre-receive")
    body = f"#!/bin/sh\n{HOOK_MARK}\nexec {shlex.quote(python or sys.executable)} -m officepress hook pre-receive\n"
    if os.path.exists(hook):
        with open(hook, encoding="utf-8", errors="replace") as f:
            old = f.read()
        if HOOK_MARK not in old:
            raise ServerError(f"{hook} はもうあり、officepress の物ではありません")
        out["hook"] = "exists" if old == body else "installed"
    else:
        out["hook"] = "installed"
    if out["hook"] == "installed":
        os.makedirs(os.path.dirname(hook), exist_ok=True)
        with open(hook, "w", encoding="utf-8", newline="\n") as f:
            f.write(body)
        os.chmod(hook, 0o755)
    if os.path.isdir(os.path.join(work, ".git")):
        out["work"] = "exists"
    else:
        # A link that was pushed must not put a file of the server on a page: git writes the text of a
        # link instead of making it
        r = _git("clone", "-q", "-c", "core.symlinks=false", "--", repo, work, check=False)
        if r.returncode != 0:
            raise ServerError("git clone: " + (r.stderr or r.stdout).strip())
        out["work"] = "created"
    if _git("-C", work, "rev-parse", "--verify", "-q", "HEAD", check=False).returncode != 0:
        _git("-C", work, "symbolic-ref", "HEAD", f"refs/heads/{branch}")
    out["work_copy"] = work
    out["repository"] = repo
    return out


def _norm(s: str) -> str:
    return " ".join(s.split())


def check_identity(ctx: dict) -> list:
    """Every new commit must be written by the writer whose key pushed it (author and
    committer: name and e-mail)."""
    w = ctx["writer"]
    problems = []
    for c in ctx["commits"]:
        for who, name, mail in (("作った人", c["an"], c["ae"]), ("記録した人", c["cn"], c["ce"])):
            if _norm(name) != _norm(w["名前"]) or mail.strip().lower() != w["メール"].strip().lower():
                problems.append(
                    f"{c['sha'][:8]} の{who}が「{name} <{mail}>」になっています。"
                    f"この鍵の書く人は「{w['名前']} <{w['メール']}>」です。"
                    f"アプリの「名前」を「{w['名前']}」にして(メールは {w['メール']})、もう一度保存してください")
                break
    return problems


TRASH = "ごみ箱/"


def draft_refusal(path: str, author: str, draft: bool, name: str, base: str) -> tuple:
    """Why the writer `name` may not change this file, as (kind, sentence); ("", "") if it is
    their own draft. `base` is the folder of the posts. kind: "place" (not a post), "author",
    "draft" (it is not a draft)."""
    from .site import PAGE_SUFFIXES
    p = path[len(TRASH):] if path.startswith(TRASH) else path
    if not p.startswith(base + "/") or not p.lower().endswith(PAGE_SUFFIXES) \
            or any(x.startswith(".") or not x for x in p.split("/")):
        return "place", f"「{path}」は、投稿ではありません"
    if not author or _norm(author) != _norm(name):
        return "author", f"「{path}」の投稿者は「{author}」です" if author else f"「{path}」に、投稿者がありません"
    if not draft:
        return "draft", f"「{path}」は、下書きではありません"
    return "", ""


def draft_problems(git_dir: str, old: str, new: str, name: str) -> list:
    """The files that differ between the commits `old` ("" for nothing) and `new` and are not
    drafts of the writer `name`, before and after the change: [(path, kind, sentence)]. Only the
    two states count: a change that was taken back in a later commit is no change. kind: see
    `draft_refusal`, or "server" when the file on the server is the one that may not be changed."""
    from . import _siteops

    def git(*args) -> bytes:
        return subprocess.run(["git", *args], cwd=git_dir, input=b"", capture_output=True, check=True).stdout

    def split(data: bytes) -> list:
        return data.decode("utf-8", "surrogateescape").split("\0")
    old = old or git("hash-object", "-t", "tree", "--stdin").decode().strip()      # nothing: the empty tree
    # the folder of the posts, by the settings that are on the server already
    base = _siteops.article_base(lambda n: next((git("cat-file", "blob", e.split()[2]) for e in split(
        git("ls-tree", "-z", old, "--", n)) if e), None))
    parts = split(git("diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", old, new))
    out = []
    for info, path in zip(parts[::2], parts[1::2]):
        mode0, mode1, sha0, sha1, _status = info[1:].split()
        for before, mode, sha in ((True, mode0, sha0), (False, mode1, sha1)):
            if mode == "000000":
                continue            # it was not there, or it is removed
            if mode not in ("100644", "100755"):
                kind, why = "place", f"「{path}」は、普通のファイルではありません"
            else:
                kind, why = draft_refusal(path, "", True, name, base)
                if kind != "place":
                    a = _siteops._info_of(path, git("cat-file", "blob", sha).decode("utf-8", "replace"))
                    kind, why = draft_refusal(path, a.author, a.draft, name, base)
            if kind:
                out.append((path, "server" if before else kind, why))
                break
    return out


def check_drafts(ctx: dict) -> list:
    """A contributor changes nothing but their own drafts, on the branch of the site."""
    w = ctx["writer"]
    if w["役割"] not in DRAFT_ROLES:
        return []
    gd = ctx["git_dir"]
    branch = _git("symbolic-ref", "-q", "HEAD", cwd=gd, check=False).stdout.strip()
    problems = []
    for old, new, ref in ctx["updates"]:
        if ref != branch:
            problems.append(f"{ref} には送れません")
            continue
        problems += [why for _p, _k, why in draft_problems(gd, "" if old == _ZERO else old, new, w["名前"])]
    if len(problems) > 10:
        problems[10:] = [f"ほか {len(problems) - 10} 件"]
    return [f"{w['役割']}が保存できるのは、自分の下書きだけです。"] + problems if problems else []


# Each check takes ctx and returns a list of problems. ctx has `git_dir`, `writer`, `writer_id`,
# `updates` [(old, new, ref)] and `commits`.
CHECKS = [check_identity, check_drafts]


def hook_pre_receive(stdin_lines: list, git_dir: str | None = None) -> int:
    """The `pre-receive` hook: refuses a push that the key's writer may not make. Prints the
    reasons on stderr (git shows them to the writer as `remote: ...`)."""
    gd = os.path.realpath(git_dir or os.environ.get("GIT_DIR") or ".")
    writers = load_writers(gd)
    if not writers_path_exists(gd):
        return 0        # no list of writers: nothing is checked (a repository for tests or one PC)
    wid = os.environ.get(WRITER_ENV, "")
    w = writers.get(wid)
    if w is None:
        print("この鍵の書く人が分かりません。サイトの鍵(管理者が登録した物)で送ってください", file=sys.stderr)
        return 1
    updates = []
    for line in stdin_lines:
        parts = line.split()
        if len(parts) == 3:
            updates.append((parts[0], parts[1], parts[2]))
    commits = []
    for old, new, ref in updates:
        if new == _ZERO:
            print(f"{ref} は消せません", file=sys.stderr)
            return 1
        r = _git("log", "--format=%H%x1f%an%x1f%ae%x1f%cn%x1f%ce", new, "--not", "--all", cwd=gd, check=False)
        for ln in r.stdout.splitlines():
            f = ln.split("\x1f")
            if len(f) == 5:
                commits.append(dict(zip(("sha", "an", "ae", "cn", "ce"), f)))
    ctx = {"git_dir": gd, "writer": w, "writer_id": wid, "updates": updates, "commits": commits}
    problems = []
    for chk in CHECKS:
        problems += chk(ctx)
    if problems:
        print("送った変更は、サーバーが断りました。", file=sys.stderr)
        for p in problems:
            print("  " + p, file=sys.stderr)
        return 1
    return 0


def writers_path_exists(repo: str) -> bool:
    return os.path.isfile(writers_path(repo))
