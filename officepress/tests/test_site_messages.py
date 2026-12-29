# Tests of the messages in Japanese: every message that can reach a screen of the app has a
# Japanese text, and the parts that change (a path, a date) are kept.
# Run by tools/ci-officepress.sh. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_messages.py
import ast
import glob
import os
import re
import sys

import officepress
from officepress import _messages
from officepress import _siteapp as app
from officepress import _siteops as ops

ja = _messages.ja
JAPANESE = re.compile(r"[\u3040-\u30ff\u4e00-\u9fff]")
# Only the command line uses these modules, or these messages
SKIP = ("_wpimport.py", "_wpbody.py", "_wxr.py", "_messages.py")
COMMAND_LINE = ("give the public key with --key or --key-file", '--now needs a time such as "2026-12-21 09:00"')
LISTS = ("problems", "warnings", "bad_repeats", "unused")
FIELDS = ("error", "message", "reason")


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def texts(n):
    """The texts an expression can give, with "{}" for each part that is not written in the code."""
    if isinstance(n, ast.Constant):
        return [n.value] if isinstance(n.value, str) else []
    if isinstance(n, ast.JoinedStr):
        return ["".join(v.value if isinstance(v, ast.Constant) else "{}" for v in n.values)]
    if isinstance(n, ast.BinOp) and isinstance(n.op, ast.Add):
        return [a + b for a in texts(n.left) or ["{}"] for b in texts(n.right) or ["{}"]]
    if isinstance(n, ast.IfExp):
        return texts(n.body) + texts(n.orelse)
    if isinstance(n, ast.BoolOp):
        return [x for v in n.values for x in texts(v)]
    if isinstance(n, (ast.List, ast.Tuple)):
        return [x for v in n.elts for x in texts(v)]
    if isinstance(n, ast.ListComp):
        return texts(n.elt)
    if isinstance(n, ast.Subscript):
        return texts(n.value)
    return []


def last(n):
    return n.attr if isinstance(n, ast.Attribute) else n.id if isinstance(n, ast.Name) else ""


def messages(tree):
    for n in ast.walk(tree):
        found = []
        if isinstance(n, ast.Raise) and isinstance(n.exc, ast.Call) and last(n.exc.func) != "AttributeError":
            found = n.exc.args[:1]
        elif isinstance(n, ast.Call) and last(n.func) == "append" and last(n.func.value) in LISTS:
            found = n.args
        elif isinstance(n, ast.AugAssign) and last(n.target) in LISTS:
            found = [n.value]
        elif isinstance(n, ast.Assign) and len(n.targets) == 1:
            to, value = n.targets[0], n.value
            pairs = zip(to.elts, value.elts) if isinstance(to, ast.Tuple) and isinstance(value, ast.Tuple) else [(to, value)]
            found = [v for t, v in pairs if isinstance(t, ast.Attribute) and t.attr in FIELDS]
        elif isinstance(n, ast.Dict):
            found = [v for k, v in zip(n.keys, n.values) if isinstance(k, ast.Constant) and k.value == "detail"]
        for x in found:
            for text in texts(x):
                yield n.lineno, text


# -- every message of the code
seen = 0
used = set()
missing = []
for path in sorted(glob.glob(os.path.join(os.path.dirname(officepress.__file__), "*.py"))):
    name = os.path.basename(path)
    if name in SKIP:
        continue
    with open(path, encoding="utf-8") as fh:
        tree = ast.parse(fh.read())
    for line, text in messages(tree):
        words = re.sub(r"\{\}", "", text)
        if not re.search(r"[A-Za-z]{2,}'?,? [A-Za-z']{2,}|^[A-Z][a-z]+$", words) or text in COMMAND_LINE:
            continue
        parts = [f"p{i}q" for i in range(text.count("{}"))]
        given = text
        for x in parts:
            given = given.replace("{}", x, 1)
        out = ja(given)
        seen += 1
        if out == given or not JAPANESE.search(out) or re.search(r"\b[a-z]{2,} (is|are|not|the|of|has|cannot|must)\b", out):
            missing.append(f"{name}:{line}: {text!r} -> {out!r}")
check(not missing, "no Japanese text in _messages.py for:\n" + "\n".join(missing))
check(seen > 90, f"only {seen} messages were found")

# -- the table: each part is a part of the message
for key, text in _messages.MESSAGES.items():
    n = key.count("{}")
    check(all(int(i) < n for i in re.findall(r"\{(\d)\}", text)), f"{key!r}: {text!r}")
    check(JAPANESE.search(text), key)
    # a general entry does not take the text of a special one
    given, i = key, 0
    while "{}" in given:
        given, i = given.replace("{}", f"p{i}q", 1), i + 1
    check(ja(given) == re.sub(r"\{(\d)\}", lambda m: f"p{m.group(1)}q", text), f"{key!r}: {ja(given)!r}")

# -- the parts are kept, and a message in a message is Japanese too
check(ja("no such page: 会社/概要.md") == "ページがありません: 会社/概要.md", ja("no such page: 会社/概要.md"))
check(ja("サイト.toml: line 3: the text is not closed") == "サイト.toml: 3 行目: 文字の終わりの引用符がありません",
      ja("サイト.toml: line 3: the text is not closed"))
check(ja("a.html already exists; the tag 花 has no page") == "a.html がもうあるので、タグ「花」のページは作りません", "tag")
check(ja("these category names differ only in case or width: A, a").startswith("大文字と小文字、全角と半角だけが違うカテゴリーが"), "terms")
check(ja("サイト.toml: 一覧.x: 並べ方 'a' is not known (use 日付 or 順番)").startswith("サイト.toml: 一覧.x: 並べ方「a」は使えません"), "the file in front")
check(ja("page.html: there is no {本文}") == "page.html: {本文} がありません", ja("page.html: there is no {本文}"))
check(ja("The server could not publish: the server returned 3") ==
      "サーバーで公開できませんでした: サーバーの処理が失敗しました(終了コード 3)", ja("The server could not publish: the server returned 3"))
check(ja(FileNotFoundError(2, "No such file or directory", "/x/y")) == "ファイルかフォルダーがありません: '/x/y'", "OSError")

# -- a text that is Japanese already, and the words of another program, stay
for text in ("投稿がありません: a.md", "fatal: bad object", "", "2 行目"):
    check(ja(text) == text, text)

# -- what the screens say
r = ops.SaveResult(status="error", error="the title is empty")
check(app.explain_save(r) == "保存できませんでした。 (タイトルを入れてください)", app.explain_save(r))
p = ops.PublishResult(status="failed", error="nothing has been saved to the server yet")
check(app.explain_publish(p) == "サーバーで公開できませんでした。 (サーバーに、まだ何も保存されていません)", app.explain_publish(p))
rows = app.history_rows([{"date": "2026-12-28T10:00:00", "author": "花子", "message": "Merge the changes of the server"}])
check(rows[0][2] == "サーバーの変更を取り込む", rows)

print("site messages: ok")
