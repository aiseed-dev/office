# Tests of the contact forms of a site of one person (`_cloudforms`): the program that receives a form on
# Cloudflare gives the same answers as the one for a server, and the messages come to this PC and leave
# Cloudflare. No network: a stand-in for cf_publish answers as the API does, with a D1 database in
# SQLite. The program itself runs in Node.js; without it that part is skipped (not in GitHub Actions).
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_cloudforms.py
import json
import os
import pathlib
import random
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import types
from urllib.parse import urlencode

root = os.path.realpath(tempfile.mkdtemp(prefix="ow-cloudforms-"))
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / Cloudflare settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID"):
    os.environ.pop(k, None)

from officepress import _cloudforms as cloud  # noqa: E402
from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _mailcheck as mailcheck  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import site  # noqa: E402


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a, **k):
    try:
        fn(*a, **k)
    except site.SiteError as e:
        return str(e)
    check(False, f"{fn.__name__}{a} was accepted")


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, t):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)


# ---------------------------------------------------------------- a stand-in for Cloudflare
ACCOUNT, TOKEN, DB = "0123456789abcdef0123456789abcdef", "TOKEN-SECRET-abcdefghijklmnop", "11111111-2222-3333-4444-555555555555"
d1 = sqlite3.connect(":memory:")
d1.row_factory = sqlite3.Row
state = {"databases": [{"name": "officepress-hanako-blog-old", "uuid": "x"}], "project": None, "calls": [], "fail": "", "no_d1": False, "sent": None,
         "lose_delete": False}


class PagesError(Exception):
    pass


def api(client, method, url, json=None, **kw):
    state["calls"].append((method, url, json))
    if state["fail"]:
        raise PagesError(f"network error: {state['fail']} after 3 retries: {method} {url}")
    path = url.partition(ACCOUNT)[2]
    if path.startswith("/d1/") and state["no_d1"]:
        raise PagesError(f'API error: {url}\n[{{"code": 10000, "message": "Authentication error"}}]')
    if path.startswith("/d1/database?name="):
        return [d for d in state["databases"] if path.partition("=")[2] in d["name"]]
    if path == "/d1/database" and method == "POST":
        state["databases"].append({"name": json["name"], "uuid": DB})
        return state["databases"][-1]
    if path == f"/d1/database/{DB}/query":
        if json["sql"].startswith("DELETE") and state["lose_delete"]:
            raise PagesError(f"network error: lost after 3 retries: {method} {url}")
        rows = [dict(r) for r in d1.execute(json["sql"])]
        return [{"results": rows, "success": True}]
    if path == "/pages/projects/hanako-blog" and method == "GET":
        return state["project"]
    if path == "/pages/projects/hanako-blog" and method == "PATCH":
        for k, v in json["deployment_configs"]["production"].items():
            state["project"]["deployment_configs"]["production"][k] = v
        return state["project"]
    raise AssertionError((method, url))


class Pages:
    def __init__(self, account, token):
        check((account, token) == (ACCOUNT, TOKEN), "the kept values")
        self.base, self.client = f"https://api/accounts/{account}/pages", None

    def project_exists(self, project):
        return state["project"] is not None

    def create_project(self, project):
        state["project"] = {"name": project, "deployment_configs": {"production": {}}}

    def upload_token(self, project):
        return "jwt"

    def deploy(self, project, manifest, branch, special):
        state["sent"] = (project, manifest, branch, special)
        return {"url": f"https://1a2b3c.{project}.pages.dev"}


def collect(folder, exclude=()):
    return {"/" + p.relative_to(folder).as_posix(): p for p in sorted(folder.rglob("*")) if p.is_file() and p.name not in exclude}


def load_env_file():
    for line in read(os.path.join(home, ".config", "cloudflare", "pages.env")).splitlines():
        os.environ.setdefault(*line.split("=", 1))


plain = []
fake, pages = types.ModuleType("cf_publish"), types.ModuleType("cf_publish.pages")
fake.pages, fake.deploy = pages, lambda out, project, **k: plain.append(project) or types.SimpleNamespace(url="https://1.hanako-blog.pages.dev")
for name, value in {"Pages": Pages, "PagesError": PagesError, "_request": api, "_ok": lambda r: r, "load_env_file": load_env_file, "collect": collect,
                    "Path": pathlib.Path, "SPECIAL_FILES": ("_headers", "_redirects"), "file_hash": lambda data, suffix: f"{len(data)}{suffix}{hash(data)}",
                    "upload_assets": lambda token, by_hash: len(by_hash)}.items():
    setattr(pages, name, value)
sys.modules.update({"cf_publish": fake, "cf_publish.pages": pages})

# ---------------------------------------------------------------- the start
S = os.path.join(root, "サイト")
site.setup_personal(S, "花子の店", "山田 花子", "hanako-blog")
toml = os.path.join(S, "サイト.toml")
write(toml, read(toml) + '禁止の語 = """\n当選\n"""\n\n[メニュー]\n"トップ" = "index.html"\n')
f = forms.save_form(S, forms.new_form("contact"))
page = forms.add_form_page(S, f.id)
check("トークン" in refused(site.start_forms, S), "no token yet")
site.save_cloudflare(ACCOUNT, TOKEN)
r = site.build(S, os.path.join(root, "out"))
check("<form" not in read(os.path.join(root, "out", "お問い合わせ.html")) and any("受け取りを始める" in w for w in r.warnings), r.warnings)
check("受け取りを始める" in refused(site.fetch_inquiries, S) and site.list_inquiries(S) == [], "nothing is received yet")
site.publish(S)
check(plain == ["hanako-blog"] and state["sent"] is None, "without a form that is received, only files are sent")

state["no_d1"] = True
e = refused(site.start_forms, S)
check("「D1」の「編集」" in e and "Authentication" in e and ACCOUNT not in e and site.load_settings(S).form_database == "", e)
state["no_d1"], state["fail"] = False, "down"
e = refused(site.start_forms, S)
check("つながりません" in e and ACCOUNT not in e, e)
state["fail"] = ""
before = read(toml)
check(site.start_forms(S) == "created" and [d["name"] for d in state["databases"]][1:] == ["officepress-hanako-blog"], state["databases"])
s = site.load_settings(S)
line = f'フォームのデータベース = "{DB}"\n'
check(s.form_database == DB and not s.problems and s.menu and read(toml) == before.replace("[メニュー]", line + "[メニュー]"), read(toml))
check(site.start_forms(S) == "exists" and read(toml).count(line) == 1 and len(state["databases"]) == 2, "again")
write(toml, read(toml).replace(DB, "wrong"))
check(cloud.database(site.load_settings(S)) == "" and site.start_forms(S) == "exists" and read(toml).count(line) == 1, "a wrong ID is replaced")

# ---------------------------------------------------------------- the publish
r = site.publish(S)
check(r.status == "published" and r.url == "https://hanako-blog.pages.dev/" and plain == ["hanako-blog"], (r.error, r.url))
project, manifest, branch, special = state["sent"]
check(project == "hanako-blog" and branch == "main" and "/お問い合わせ.html" in manifest and not any("_worker" in p or "MANIFEST" in p for p in manifest), manifest)
check(json.loads(special["_routes.json"]) == {"version": 1, "include": ["/officepress-form"], "exclude": []}, special["_routes.json"])
bundle = special["_worker.bundle"].decode("utf-8")
check('{"main_module": "_worker.js"}' in bundle and "application/javascript+module" in bundle and "/*SITE*/" not in bundle and "SECRET" not in bundle, bundle[:600])
conf = state["project"]["deployment_configs"]["production"]
check(conf == {"d1_databases": {"OFFICEPRESS_FORMS": {"id": DB}}, "compatibility_date": cloud.COMPATIBILITY_DATE}, conf)
state["calls"].clear()
site.publish(S)
check(not [c for c in state["calls"] if c[0] == "PATCH"], "the project is changed only when it has to be")
text = read(os.path.join(S, "公開", "お問い合わせ.html"))
check('<form action="/officepress-form"' in text, "the form is on the page")
check(not [w for w in r.warnings if "example.com" in w or "メール" in w], r.warnings)       # no mails: nothing about them
write(os.path.join(S, *mailcheck.FILE.split("/")), "有効 = true\n")
check(not mailcheck.applies(types.SimpleNamespace(on=True, skip=[]), s, f), "no mail to confirm an address")
os.remove(os.path.join(S, *mailcheck.FILE.split("/")))

# ---------------------------------------------------------------- the program, compared with Python
MIXED = """<label>名前 [text* a.b class:big minlength:2 maxlength:9 placeholder "山田"]</label>
[email* mail][url site][tel phone][number* n min:-2 max:1.5e1][number m min:-2 max:15][range r][date d min:2026-02-01 max:2026-12-31]
[select* one first_as_label "選ぶ" "赤|a@example.com" "<青>"][select many multiple include_blank "x" "y & z"]
[checkbox* c "一" "二 checked" "三"][checkbox e exclusive "甲" "乙"][radio q default:1 "はい" "いいえ"]
[textarea* long 30x4/20][hidden secret "変えない"][acceptance ok]<b>同意</b>します[/acceptance][acceptance no invert optional "不要"]
[submit "送る"] [[text not-a-tag]] $& $1"""
found = []
for kind in forms.KINDS:
    found.append(forms.new_form(kind))
    found[-1].title += " 2"
    forms.save_form(S, found[-1])
mixed = forms.new_form("contact")
mixed.title, mixed.form, mixed.messages = "いろいろ", MIXED, {"invalid_required": "<必須> $& です", "validation_error": "\"直して\" $1"}
found.append(forms.save_form(S, mixed))
where = {x.id: [f"記事/{i} の.html" if i else "index.html"] for i, x in enumerate(found)}
VALUES = {
    "text": ["", " ", "山", "山田 花子", "a\r\nb", "長い" * 6, "x\u2028y", "<b>&\"'", "\x07ベル", "$&", "👍" * 5],
    "email": ["", "a@example.com", "ａ＠example.com", "a@b", "a b@example.com", "x" * 3000], "url": ["", "https://example.com/", "example.com", "tel:03"],
    "tel": ["", "03-1234-5678", "０３ー１２３４ー５６７８", "+81 3 1234 5678", "12", "abc"],
    "number": ["", "3", "-2", "-3", "99", "１２", "1e1", ".5", "x"], "range": ["", "50", "101"],
    "date": ["", "2026-02-28", "2026-02-30", "2025-01-01", "2027-01-01", "2026/3/1", "0000-01-01"],
    "textarea": ["", "一行\r\n二行", "長" * 21, "</textarea>", " 前後 "], "acceptance": ["", "1"], "hidden": ["", "変えた"], "submit": ["送る"]}
rnd = random.Random(20261228)


def typed(form, good=False) -> list:
    """What a browser may send for the form: [(name, value)]."""
    out = []
    for t in forms.form_tags(form):
        if not t.name or (not good and rnd.random() < .1):
            continue
        if t.type in ("select", "checkbox", "radio"):
            pool = t.values + ([] if good else ["", "無い"])
            out += [(t.name, v) for v in rnd.sample(pool, min(len(pool), rnd.choice((1, 1, 1, 2)) if t.many or not good else 1))]
        else:
            out.append((t.name, {"email": "a@example.com", "tel": "03-1234-5678", "acceptance": "1", "date": "2026-05-05", "number": "3", "range": "50"}
                        .get(t.type, "山田 花子") if good else rnd.choice(VALUES[t.type])))
    return out


cases = []
for form in found:
    cases += [(form, typed(form, good), good) for good in [True] * 10 + [False] * 120]
HARNESS = """
import { readFileSync, writeFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
const [, , program, casesFile, outFile] = process.argv;
const worker = (await import("file://" + program.replaceAll("\\\\", "/").replace(/^(?=[A-Za-z]:)/, "/"))).default;
const { schema, cases, pages } = JSON.parse(readFileSync(casesFile, "utf8"));
const db = new DatabaseSync(":memory:");
for (const s of schema) db.exec(s);
const statement = (sql, args = []) => ({
  bind: (...a) => statement(sql, a),
  async run() { const st = db.prepare(sql); return { results: sql.startsWith("SELECT") ? st.all(...args) : (st.run(...args), []) }; },
});
const env = {
  OFFICEPRESS_FORMS: { prepare: (sql) => statement(sql), batch: (all) => Promise.all(all.map((s) => s.run())) },
  ASSETS: { async fetch(r) { const p = decodeURIComponent(new URL(r.url).pathname); return p in pages ? new Response(pages[p]) : new Response("none", { status: 404 }); } },
};
const answers = [];
for (const c of cases) {
  if (c.clear) db.exec("DELETE FROM inbox");
  if (c.fill) for (let i = 0; i < c.fill; i++) db.prepare("INSERT INTO inbox (key, at, ip, data) VALUES ('0', ?, 'other', '')").run(c.at ?? Date.now());
  const headers = { "Content-Type": "application/x-www-form-urlencoded", "CF-Connecting-IP": c.ip ?? "192.0.2.1", "User-Agent": "試し".length + "Browser", ...c.headers };
  const r = await worker.fetch(new Request("https://hanako-blog.pages.dev" + (c.path ?? "/officepress-form"), c.method ? { method: c.method } : { method: "POST", body: c.body, headers }), env);
  answers.push({ status: r.status, to: r.headers.get("Location"), text: await r.text(), rows: c.look ? db.prepare("SELECT * FROM inbox ORDER BY id").all() : [] });
}
writeFileSync(outFile, JSON.stringify(answers));
"""


def run(program: str, all_cases: list, pages_: dict):
    """The answers of the program in Node.js, or None without a Node.js that has SQLite."""
    write(os.path.join(root, "js", "worker.mjs"), program)
    write(os.path.join(root, "js", "harness.mjs"), HARNESS)
    write(os.path.join(root, "js", "cases.json"), json.dumps({"schema": cloud.SCHEMA, "cases": all_cases, "pages": pages_}))
    node = shutil.which("node")
    if not node or subprocess.run([node, "-e", "require('node:sqlite')"], capture_output=True).returncode:
        return None
    p = [os.path.join(root, "js", n) for n in ("harness.mjs", "worker.mjs", "cases.json", "out.json")]
    r = subprocess.run([node, *p], capture_output=True, text=True, encoding="utf-8")
    check(r.returncode == 0, r.stderr[-1500:])
    return json.loads(read(p[3]))


def body(form, given, **more) -> str:
    return urlencode([("_form", form.id), ("_page", where[form.id][0]), *more.items(), *given])


def page_of(form, middle=None) -> str:
    return f"<html><head lang=\"ja\"></head><body>前 {middle or forms.render(form, '/officepress-form', where[form.id][0])} 後</body></html>"


# Cloudflare Pages shows a.html at /a
pages_ = {"/" + ("" if where[x.id][0] == "index.html" else where[x.id][0][:-5]): page_of(x) for x in found}
sent_cases = [{"body": body(x, given), "clear": True, "look": True} for x, given, _good in cases]
first, extra = found[0], typed(found[0], True)
sent_cases += [
    {"path": "/other", "method": "GET"}, {"method": "GET"}, {"body": "a=1", "headers": {"Content-Type": "text/plain"}},
    {"body": "a=" + "x" * inq.MAX_BODY}, {"body": body(first, extra).replace(first.id, "toString", 1)},
    {"body": body(first, extra).replace("index.html", "other.html", 1)}, {"body": "&".join(["a=1"] * 301)},
    {"body": body(first, extra, _confirm_url="x"), "clear": True, "look": True},
    *[{"body": body(first, extra), "clear": i == 0, "look": True} for i in range(inq.PER_ADDRESS[0] + 1)], {"body": body(first, extra), "ip": "192.0.2.2"},
    {"body": body(first, extra), "clear": True, "fill": inq.PER_SITE[0]}, {"body": body(first, extra), "clear": True, "fill": cloud.MOST - 1, "at": 1, "look": True},
    {"body": body(first, extra)}]
got = run(cloud.program(S, where), sent_cases, pages_)
if got is None:
    check(not os.environ.get("GITHUB_ACTIONS") or os.name == "nt", "Node.js with SQLite is not installed")
    print("the program: skipped (no Node.js 22.13 or later)")
else:
    accepted = 0
    for (form, given, good), a in zip(cases, got):
        as_sent: dict = {}
        for k, v in given:
            as_sent.setdefault(k, []).append(v.encode("utf-8", "replace").decode("utf-8"))
        values = forms.read_sent(form, as_sent)
        codes = forms.validate(form, values)
        address = "https://hanako-blog.pages.dev/" + site.quote("" if form is first else where[form.id][0][:-5], safe="/")
        if codes:
            check(not good or form is found[-1], (form.title, given, codes))
            said = form.message("accept_terms" if set(codes.values()) == {"accept_terms"} else "validation_error")
            want = page_of(form, forms.render(form, "/officepress-form", where[form.id][0], values, {n: form.message(c) for n, c in codes.items()}, said))
            want = want.replace('<head lang="ja">', f'<head lang="ja"><base href="{address}">')
            check(a["status"] == 200 and a["text"] == want and a["rows"] == [], f"{form.title} {given}\n--- program\n{a['text']}\n--- Python\n{want}")
        else:
            accepted += 1
            check(a["status"] == 303 and a["to"] == f"{address}#wpcf7-{form.id}-sent" and len(a["rows"]) == 1, (form.title, given, a))
            data = json.loads(a["rows"][0]["data"])
            check([[n, v] for n, _k, v in data["fields"]] == [[n, v] for n, v in values.items()] and data["form"] == form.title, (data, values))
            check(a["rows"][0]["ip"] == "192.0.2.1" and re.fullmatch("[0-9a-f]{8}", a["rows"][0]["key"]), a["rows"])
    check(accepted >= 70 and len(cases) - accepted > 500, f"{accepted} of {len(cases)} were accepted")
    rest = got[len(cases):]
    check([a["status"] for a in rest[:7]] == [404, 405, 415, 413, 404, 404, 400] and rest[0]["text"] == "none", [a["status"] for a in rest[:7]])
    fail = forms.MESSAGES["mail_sent_ng"]
    check(rest[7]["status"] == 200 and fail in rest[7]["text"] and json.loads(rest[7]["rows"][0]["data"])["trapped"] is True, rest[7])
    limit = rest[8:8 + inq.PER_ADDRESS[0] + 1]
    check([a["status"] for a in limit] == [303] * inq.PER_ADDRESS[0] + [200] and fail in limit[-1]["text"] and len(limit[-1]["rows"]) == 5, "one address")
    check(rest[14]["status"] == 303 and [a["status"] for a in rest[15:]] == [200, 303, 200], [a["status"] for a in rest[14:]])

# ---------------------------------------------------------------- the messages come to this PC
T0 = 1798459200000          # 2026-12-28 21:00 in Japan


def row(n, name="山田", trapped=False, at=T0, key=None):
    data = {"form": "お問い合わせ", "form_id": f.id, "page": "お問い合わせ.html", "url": "https://hanako-blog.pages.dev/x", "trapped": trapped, "agent": "B",
            "fields": [["your-name", "text", name], ["reply", "email", "a@example.com"], ["your-subject", "text", f"題 {n}"], ["c", "checkbox", ["一", "二"]]]}
    d1.execute("INSERT INTO inbox (key, at, ip, data) VALUES (?, ?, ?, ?)", (key or f"{n:08x}", at + n * 1000, "192.0.2.1", json.dumps(data)))


def left() -> int:
    return d1.execute("SELECT count(*) FROM inbox").fetchone()[0]


row(1)
row(2, trapped=True)
row(3, "当選しました")
row(4, key="../../x")
check(site.fetch_inquiries(S) == 3 and left() == 1, f"{left()} left")       # the row of nobody stays
store = os.path.join(root, "サイト.問い合わせ")
items = site.list_inquiries(S)
check([i["state"] for i in items] == ["spam", "spam", "inbox"] and len(os.listdir(store)) == 3, items)
i = items[-1]
check((i["id"], i["date"], i["name"], i["email"], i["subject"], i["mail"]) == ("20261228-210001-00000001", "2026-12-28 21:00:01", "山田", "a@example.com", "題 1", {}), i)
check(i["fields"][3] == ["c", ["一", "二"]] and site.status(S)["changed"] == [p for p in site.status(S)["changed"] if "問い合わせ/" not in p["path"]], i)
if os.name != "nt":
    check(os.stat(store).st_mode & 0o777 == 0o700 and os.stat(os.path.join(store, i["id"] + ".json")).st_mode & 0o777 == 0o600, "only the writer can read them")
d1.execute("DELETE FROM inbox")
check(site.set_inquiries(S, [i["id"]], "trash") == 1 and site.fetch_inquiries(S) == 0, "to the trash")

# more than one request, and a deletion that is lost: nothing is lost, and nothing comes twice
for n in range(10, 260):
    row(n)
state["lose_delete"] = True
check("つながりません" in refused(site.fetch_inquiries, S) and left() == 250 and len(os.listdir(store)) == 103, "the first hundred are here")
state["lose_delete"] = False
check(site.fetch_inquiries(S) == 150 and left() == 0 and len(os.listdir(store)) == 253, "the others")
state["fail"] = "down"
check("つながりません" in refused(site.fetch_inquiries, S) and len(site.list_inquiries(S)) == 253, "without the network, those of this PC")
state["fail"] = ""
check(site.delete_inquiries(S, [i["id"]]) == 1 and len(site.list_inquiries(S)) == 252, "deleted for good")

# another way to receive: a server of one's own
write(toml, read(toml) + "")
write(toml, 'フォームの送り先 = "https://form.example.jp/f"\n' + read(toml))
check(cloud.database(site.load_settings(S)) == "" and "フォームの送り先" in refused(site.start_forms, S), "the address of a server comes first")
team = os.path.join(root, "team")
write(os.path.join(team, "サイト.toml"), f'公開先 = "cloudflare"\nフォームのデータベース = "{DB}"\n')
check(cloud.database(site.load_settings(team)) == "" and "個人のサイト" in refused(site.start_forms, team), "only for one person")

d1.close()
shutil.rmtree(root, ignore_errors=True)
print("site cloudforms: ok")
