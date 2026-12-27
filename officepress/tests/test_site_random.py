# A site of many kinds of real-looking pages, and random sequences of the operations on it.
# After every step: the files the step did not name are byte-identical, a second build gives the
# same bytes, no link of the built site points at nothing without reason, feed.xml is XML, and
# git status is clean after a save. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_random.py
#   SITE_SEED=7 SITE_STEPS=200 ...   (another sequence, a longer one)
import datetime
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import xml.dom.minidom
from html.parser import HTMLParser
from urllib.parse import quote, unquote, urlsplit

root = tempfile.mkdtemp(prefix="ow-random-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
os.environ.pop("OFFICEWORK_SSH_CONFIG", None)

from officepress import site  # noqa: E402

SEED = int(os.environ.get("SITE_SEED", "1"))
STEPS = int(os.environ.get("SITE_STEPS", "30"))
rnd = random.Random(SEED)
NOW = datetime.datetime(2026, 12, 24, 12, 0)
HISTORY: list = []


def check(cond, msg):
    if not cond:
        print(f"NG (SITE_SEED={SEED}): {msg}", file=sys.stderr)
        for h in HISTORY[-12:]:
            print("  " + h, file=sys.stderr)
        sys.exit(1)


s = os.path.join(root, "site")
os.makedirs(s)


def git(*a):
    r = subprocess.run(["git", "-C", s, "-c", "core.quotepath=off", *a], capture_output=True, text=True,
                       encoding="utf-8")
    check(r.returncode == 0, f"git {a}: {r.stderr}")
    return r.stdout


def path_of(rel):
    return os.path.join(s, *rel.split("/"))


def write(rel, data):
    os.makedirs(os.path.dirname(path_of(rel)), exist_ok=True)
    with open(path_of(rel), "wb") as f:
        f.write(data.encode("utf-8") if isinstance(data, str) else data)


def read(rel):
    with open(path_of(rel), "rb") as f:
        return f.read()


def snapshot(top=None, skip=("公開", ".git")):
    top = top or s
    out = {}
    for r, dirs, files in os.walk(top):
        dirs[:] = [d for d in dirs if not (r == top and d in skip)]
        for n in files:
            p = os.path.join(r, n)
            with open(p, "rb") as f:
                out[os.path.relpath(p, top).replace(os.sep, "/")] = f.read()
    return out


PNG = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000001000000010806000000"
                    "1f15c4890000000d49444154789c6360000002000001e221bc330000000049454e44ae426082")
WORDS = ["春の新作", "営業時間", "お知らせ", "Holiday hours", "第3回 勉強会", "C# と F#", "100% 果汁", "（予告）展示会",
         "Q&A", 'いわゆる "朝市"', "注意: 休業日", "[重要] <臨時> & お願い", "駐車場の案内", "ひかり商事の歩み", "a+b=c", "年末年始", "café menu"]
PARAGRAPH = ("当社では、地域の皆さまに向けて、毎月の催しと営業の予定をお知らせしています。"
             "くわしい日程は、店頭の掲示と、このページでご確認ください。")
TAGS = ["春", "夏", "催し", "a b", "新商品", "Ａ", "a", "C#/F#", "100%", "..", "q?x=1"]
CATS = ["お知らせ", "催し", "製品", "社内", "案内/地図", "#1"]


class Art:
    n = 0

    def __init__(self):
        Art.n += 1
        self.id = Art.n
        self.mark = f"目印{self.id:04d}番"
        self.rel = ""
        self.draft = False
        self.future = False
        self.trashed = ""          # its path in the trash
        self.links = []            # (article it links to, as written)
        self.lost_names = False    # renamed before it was ever recorded: old links cannot follow
        self.recorded = False
        self.comments = []         # the words of its approved comments


arts: list = []


def published(a):
    return not (a.trashed or a.draft or a.future)


def make_body(a, rel):
    parts = [a.mark]
    kinds = ["long", "table", "list", "code", "html", "picture", "links", "quote"]
    for k in rnd.sample(kinds, rnd.randint(2, 6)):
        if k == "long":
            parts.append(PARAGRAPH * rnd.randint(3, 20))
        elif k == "table":
            parts.append("| 品名 | 価格 |\n|---|---:|\n| りんご | 120 |\n| みかん \\| 箱 | 1,200 |")
        elif k == "list":
            parts.append("- 一つ目\n  - その中\n- 二つ目\n\n1. 順番\n2. 次")
        elif k == "code":
            parts.append("```\n[コードの中](nothing.md) ![x](none.png) <a href=\"no\">\n]]> & < >\n```")
        elif k == "html":
            parts.append('<div class="columns columns-2">\n<p>左</p>\n<p>右</p>\n</div>')
        elif k == "picture":
            name = f"画像/2026/写真 {a.id}-{len(parts)}.png"
            write(name, PNG + str(a.id).encode())
            link = os.path.relpath(path_of(name), os.path.dirname(path_of(rel))).replace(os.sep, "/")
            parts.append(f"![写真](<{link}>)" if rnd.random() < 0.5 else f"![写真]({quote(link)})")
        elif k == "links":
            others = [o for o in arts if o.rel and not o.trashed]
            if others:
                o = rnd.choice(others)
                link = os.path.relpath(path_of(o.rel), os.path.dirname(path_of(rel))).replace(os.sep, "/")
                parts.append(f"詳しくは [こちら]({quote(link)}) をご覧ください。")
                a.links.append((o, quote(link)))
        elif k == "quote":
            parts.append("> 引用した文です。\n> 二行目です。")
    return "\n\n".join(parts) + "\n"


def hand_written():
    """A page as a person would write it: front matter in odd but legal ways."""
    a = Art()
    title = rnd.choice(WORDS) + str(a.id)
    day = rnd.randint(1, 20)
    fmt = rnd.choice(["md", "md", "md", "adoc", "html"])
    name = rnd.choice([f"2026-12-{day:02d}-{title}", f"{title} の記事", f"page {a.id} (改)", f"メモ#{a.id}",
                       f"割引 20%{a.id}"])
    name = name.replace("/", "-")
    if os.name == "nt":     # Windows has no such file names
        name = re.sub(r'[<>:"|?*]', "", name)
    folder = rnd.choice(["記事/2026", "記事/2026", "お店/案内 と地図", ""])
    rel = f"{folder}/{name}.{fmt}" if folder else f"{name}.{fmt}"
    a.draft = rnd.random() < 0.1
    cats = rnd.sample(CATS, rnd.randint(0, 2))
    tags = rnd.sample(TAGS, rnd.randint(0, 3))
    date = f"2026-12-{day:02d}"
    if fmt == "md":
        head = [rnd.choice([f'title: "{title}"', f"title: {title}", f"title: '{title}'", f'"title": {title}',
                            f"title : {title}  # 題名"]),
                rnd.choice([f"date: {date}", f"date: 2026/12/{day} 09:30", f"date: {date} # 日付"])]
        for key, vals in (("category", cats), ("tags", tags)):
            if vals:
                head.append(rnd.choice([f"{key}: [{', '.join(vals)}]", f"{key}: " + ", ".join(vals),
                                        f"{key}:\n" + "\n".join(f"- {v}" for v in vals),
                                        f"{key}:\n" + "\n".join(f"  - {v}" for v in vals),
                                        f"{key}: [{vals[0]}," + "".join(f"\n  {v}," for v in vals[1:]) + "\n  ]"]))
        if a.draft:
            head.append(rnd.choice(["draft: true", "draft: yes", "下書き: はい", "draft: True # まだ"]))
        if rnd.random() < 0.2:
            head.append("# 手で足したメモ")
        rnd.shuffle(head)
        # a comment or a list item must not move to the front
        text = "---\n" + "\n".join(head) + "\n---\n\n" + make_body(a, rel)
    elif fmt == "adoc":
        extra = ""
        others = [o for o in arts if o.rel and not o.trashed]
        if others and rnd.random() < 0.6:
            o = rnd.choice(others)
            link = quote(os.path.relpath(path_of(o.rel), os.path.dirname(path_of(rel))).replace(os.sep, "/"))
            extra += f"\nlink:{link}[こちら]\n"
            a.links.append((o, link))
        if rnd.random() < 0.5:
            pic = f"画像/2026/図 {a.id}.png"
            write(pic, PNG + str(a.id).encode())
            link = quote(os.path.relpath(path_of(pic), os.path.dirname(path_of(rel))).replace(os.sep, "/"))
            extra += f"\nimage::{link}[図]\n"
        head = f"= {title}\n:date: {date}\n" + (f":category: {', '.join(cats)}\n" if cats else "") \
            + (f":tags: {', '.join(tags)}\n" if tags else "") + (":draft: true\n" if a.draft else "")
        text = head + f"\n{a.mark}\n\n{PARAGRAPH}\n\n|===\n|品名 |価格\n\n|りんご |120\n|===\n" + extra
    else:
        extra = ""
        others = [o for o in arts if o.rel and not o.trashed]
        if others and rnd.random() < 0.6:
            o = rnd.choice(others)
            link = quote(os.path.relpath(path_of(o.rel), os.path.dirname(path_of(rel))).replace(os.sep, "/"))
            extra += f'<p><a href="{link}">こちら</a></p>\n'
            a.links.append((o, link))
        text = (f'<!DOCTYPE html>\n<html>\n<head>\n<meta charset="utf-8">\n<title>{title}</title>\n'
                f'<meta name="date" content="{date}">\n'
                + (f'<meta name="keywords" content="{", ".join(cats)}">\n' if cats else "")
                + (f'<meta name="tags" content="{", ".join(tags)}">\n' if tags else "")
                + ('<meta name="draft" content="true">\n' if a.draft else "")
                + f"</head>\n<body>\n<h1>{title}</h1>\n<p>{a.mark}</p>\n{extra}</body>\n</html>\n")
    if rnd.random() < 0.3:
        text = text.replace("\n", "\r\n")
    if rnd.random() < 0.3:
        text = text.rstrip("\r\n")
    if rnd.random() < 0.1 and fmt == "md":
        text = "\ufeff" + text
    write(rel, text)
    a.rel = rel
    arts.append(a)
    return a


# ---------------------------------------------------------------- invariants


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []

    def handle_starttag(self, tag, attrs):
        self.links += [v for k, v in attrs if k in ("href", "src") and v]


OUT = os.path.join(s, "公開")


def build_and_check():
    rep = site.build(s, now=NOW)
    first = snapshot(OUT, ())
    site.build(s, now=NOW)
    check(snapshot(OUT, ()) == first, "building again changed bytes")
    fresh = tempfile.mkdtemp(dir=root)
    site.build(s, fresh, now=NOW)
    again = snapshot(fresh, ())
    shutil.rmtree(fresh)
    check(again == first, f"a build into an empty folder differs: {sorted(k for k in set(first) | set(again) if first.get(k) != again.get(k))}")
    by_url = {a.rel.rsplit(".", 1)[0] + ".html": a for a in arts if published(a)}
    for url, a in by_url.items():
        check(url in first, f"the page of {a.rel} is missing: {rep.warnings}")
        html = first[url].decode("utf-8")
        check(a.mark in html, f"the text of {a.rel} is lost")
        check("title:" not in html and "&quot;title&quot;" not in html, f"the front matter shows: {a.rel}")
        for words in a.comments:
            check(words in html, f"a comment of {a.rel} is lost")
    for a in arts:
        if not published(a):
            check(not any(a.mark in first[u].decode("utf-8", "replace") for u in first if u.endswith((".html", ".xml"))),
                  f"an unpublished page shows: {a.rel} {a.trashed} draft={a.draft}")
    xml.dom.minidom.parseString(first["feed.xml"])
    # every link of the built pages leads somewhere, or the link is to a page that is not published
    excused = set()
    for a in arts:
        for target, link in a.links:
            if not published(target) or target.lost_names:
                excused.add(unquote(link).rsplit("/", 1)[-1])
    for url, data in first.items():
        if not url.endswith(".html"):
            continue
        p = Links()
        p.feed(re.sub(r"<base [^>]*>", "", data.decode("utf-8")))      # 404.html: the top of the site, where it is
        for link in p.links:
            sp = urlsplit(link)
            if sp.scheme or sp.netloc or not sp.path or link == "no":
                continue
            target = os.path.normpath(os.path.join(os.path.dirname(url), unquote(sp.path))).replace(os.sep, "/")
            if target in first:
                continue
            check(os.path.basename(unquote(link)) in excused, f"{url}: the link {link} leads nowhere ({rep.broken_links})")


def status():
    return git("status", "--porcelain", "-uall", "--", ".", ":(exclude)公開")


def save():
    r = site.save_draft(s)
    check(r.status in ("saved", "nothing"), f"save: {r.status} {r.error}")
    check(status() == "", "not clean after a save: " + status())
    for a in arts:
        a.recorded = True


# ---------------------------------------------------------------- operations


def live():
    return [a for a in arts if not a.trashed]


def op_new():
    others = [o for o in arts if published(o)]
    a = Art()
    title = rnd.choice(WORDS) + str(a.id)
    day = rnd.randint(1, 20)
    p = site.new_article(s, title, rnd.sample(CATS, rnd.randint(0, 2)), f"2026-12-{day:02d}",
                         draft=False, tags=rnd.sample(TAGS, rnd.randint(0, 2)))
    a.rel = os.path.relpath(p, s).replace(os.sep, "/")
    arts.append(a)
    body = a.mark + "\n\n" + PARAGRAPH + "\n"
    if others:
        o = rnd.choice(others)
        link = quote(os.path.relpath(path_of(o.rel), os.path.dirname(p)).replace(os.sep, "/"))
        body += f"\n[前の記事]({link})\n"
        a.links.append((o, link))
    with open(p, "ab") as f:
        f.write(body.encode("utf-8"))
    return f"new {a.rel}", {a.rel}


def op_hand():
    before = set(snapshot())
    a = hand_written()
    return f"hand {a.rel}", set(snapshot()) - before


def op_meta():
    cand = [a for a in live() if a.rel.endswith(".md")]
    if not cand:
        return None
    a = rnd.choice(cand)
    before = read(a.rel)
    kw = {}
    if rnd.random() < 0.5:
        kw["tags"] = rnd.sample(TAGS, rnd.randint(0, 3))
    if rnd.random() < 0.4:
        kw["categories"] = rnd.sample(CATS, rnd.randint(0, 2))
    if rnd.random() < 0.3:
        kw["title"] = rnd.choice(WORDS) + str(a.id)
    if rnd.random() < 0.4 or not kw:
        kw["draft"] = not a.draft
        a.draft = kw["draft"]
    got = site.set_article_meta(s, a.rel, **kw)
    for key, want in kw.items():
        check(getattr(got, key) == want, f"meta {a.rel} {key}: {getattr(got, key)!r} != {want!r}\n{read(a.rel)!r}")
    after = read(a.rel)
    check((b"\r\n" in before) == (b"\r\n" in after) and after.count(b"\n") - after.count(b"\r\n") ==
          (before.count(b"\n") - before.count(b"\r\n") if b"\r\n" in before else after.count(b"\n")),
          f"meta changed the line ends: {a.rel} {before!r} {after!r}")
    body = before.split(b"---", 2)[2].strip()
    check(body in after, f"meta lost the body of {a.rel}")
    return f"meta {a.rel} {kw}", {a.rel}


def op_rename():
    cand = live()
    if not cand:
        return None
    a = rnd.choice(cand)
    before = set(snapshot())
    name = rnd.choice(["新しい名前", "Renamed Page", "改訂 版", "x"]) + str(rnd.randint(1, 10 ** 6))
    r = site.rename_page(s, a.rel, name)
    check(r["status"] == "renamed", r)
    if not a.recorded:
        a.lost_names = True
    old, a.rel = a.rel, r["path"]
    return f"rename {old} -> {a.rel}", before ^ set(snapshot())


def op_trash():
    cand = live()
    if len(cand) < 3:
        return None
    a = rnd.choice(cand)
    before = set(snapshot())
    r = site.trash(s, a.rel)
    check(r["status"] == "trashed", r)
    a.trashed = r["to"]
    return f"trash {a.rel}", before ^ set(snapshot())


def op_restore():
    cand = [a for a in arts if a.trashed]
    if not cand:
        return None
    a = rnd.choice(cand)
    before = set(snapshot())
    r = site.restore(s, a.trashed)
    check(r["status"] == "restored", r)
    old = a.rel
    a.trashed, a.rel, a.draft, a.recorded = "", r["path"], True, True
    return f"restore {old} -> {a.rel}", (before ^ set(snapshot())) | {a.rel}


def op_term():
    terms = site.list_terms(s)
    kind = rnd.choice(["category", "tag"])
    have = [t["name"] for t in terms["categories" if kind == "category" else "tags"]]
    if not have:
        return None
    old = rnd.choice(have)
    new = rnd.choice(CATS if kind == "category" else TAGS)
    r = site.rename_term(s, kind, old, new)
    return f"term {kind} {old} -> {new}", set(r["files"])


def op_picture():
    cand = [a for a in live() if a.rel.endswith((".md", ".adoc"))]
    if not cand:
        return None
    a = rnd.choice(cand)
    src = os.path.join(root, "in.png")
    with open(src, "wb") as f:
        f.write(PNG)
    r = site.add_image(s, a.rel, src)
    return f"picture {a.rel}", {a.rel, r["path"]}


def op_comment():
    cand = [a for a in live() if published(a)]
    if not cand:
        return None
    a = rnd.choice(cand)
    words = f"感想{len(HISTORY):04d}番"
    queue = os.path.join(root, f"queue{len(HISTORY)}.json")
    with open(queue, "w", encoding="utf-8") as f:
        json.dump([{"id": "1", "article": a.rel, "name": "客 <x>", "email": "k@example.com", "content": words,
                    "date": "2026-12-23 10:00:00"}], f)
    r = site.moderate_comment(s, queue, "1", "approved")
    check(r["status"] == "done", r)
    a.comments.append(words)
    return f"comment {a.rel}", {r["file"]}


def op_save():
    save()
    return "save", set()


def op_empty():
    if not any(a.trashed for a in arts):
        return None
    before = set(snapshot())
    r = site.empty_trash(s, confirmed=True)
    check(r["status"] == "emptied", r)
    for a in [a for a in arts if a.trashed]:
        arts.remove(a)
    # a link to a removed page stays broken
    for a in arts:
        for target, link in a.links:
            if target not in arts:
                target.trashed = "gone"
    return "empty", before ^ set(snapshot())


def op_revert():
    cand = [a for a in live() if a.recorded]
    rnd.shuffle(cand)
    for a in cand:
        versions = site.history(s, a.rel)
        if len(versions) > 1:
            old = rnd.choice(versions[1:])["commit"]
            r = site.restore_version(s, a.rel, old)
            check(r["status"] in ("restored", "nothing"), r)
            if r["status"] == "restored":
                check(site.diff(s, a.rel, old)["changed"] == 0, f"not the old version: {a.rel}")
            a.draft = [x for x in site.list_articles(s) if x.path == a.rel][0].draft
            return f"revert {a.rel} {old[:8]}", {a.rel}
    return None


OPS = [(op_comment, 3), (op_revert, 2), (op_new, 4), (op_hand, 3), (op_meta, 6), (op_rename, 4), (op_trash, 4), (op_restore, 3), (op_term, 2),
       (op_picture, 2), (op_save, 3), (op_empty, 1)]

# ---------------------------------------------------------------- run

git("init", "-q", "-b", "main")
site.set_writer(s, "山田 花子", "hanako@example.com")
write("会社.md", "---\ntitle: 会社案内\norder: 1\n---\n\n会社の案内です。\n")
write("サイト.toml", 'タイトル = "ひかり商店"\nURL = "https://example.jp/"\n時差 = "+0900"\n'
      '[メニュー]\n"ホーム" = "index.html"\n"会社" = "会社.md"\n\n[メニュー.会社]\n"一覧" = "archive.html"\n')
for _ in range(14):
    hand_written()
save()
build_and_check()

for step in range(STEPS):
    op = rnd.choices([o for o, _w in OPS], [w for _o, w in OPS])[0]
    before = snapshot()
    done = op()
    if done is None:
        continue
    what, named = done
    HISTORY.append(f"{step}: {what}")
    after = snapshot()
    changed = {k for k in set(before) | set(after) if before.get(k) != after.get(k)}
    check(changed <= named, f"files that were not named changed: {sorted(changed - named)}")
    build_and_check()
save()
build_and_check()

shutil.rmtree(root, ignore_errors=True)
print(f"random operations: ok (seed {SEED}, {STEPS} steps, {Art.n} pages)")
