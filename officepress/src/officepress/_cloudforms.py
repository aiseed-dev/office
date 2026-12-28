"""The contact forms of a site of one person: received on Cloudflare, read on this PC.

There is no server of one's own. The site is published with a small program (`_cloudforms.js`), which
Cloudflare Pages runs for the address of the forms only; every other address stays a plain file. A form
that is accepted is a row in a D1 database in the writer's own Cloudflare account. When the writer opens
受信メッセージ, `fetch` takes the rows with the API of Cloudflare, writes them as files next to the
site folder (`_inquiries.store_path`: not in git, not on the site) and then deletes them there.

`start` makes the database, once, when the writer asks for it, and keeps its ID in サイト.toml
(`フォームのデータベース`). Until then the forms are not on the pages. The token of this PC needs the
permission "D1: Edit" besides "Cloudflare Pages: Edit". No mail is sent.
"""

from __future__ import annotations

import datetime as _dt
import json
import os
import re
import secrets

from . import _forms as forms
from . import _inquiries as inq
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

BINDING = "OFFICEPRESS_FORMS"           # the name of the database in the program
MOST = 1000                             # how many messages wait on Cloudflare at most
BATCH = 100
SCHEMA = ("CREATE TABLE IF NOT EXISTS inbox (id INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT NOT NULL, "
          "at INTEGER NOT NULL, ip TEXT NOT NULL, data TEXT NOT NULL)",
          "CREATE INDEX IF NOT EXISTS inbox_at ON inbox (at)")
COMPATIBILITY_DATE = "2026-12-01"
_UUID = re.compile(r"^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
_KEY = re.compile(r"^[0-9a-f]{8}$")


def database(s) -> str:
    """The ID of the database of the forms, or "" if this site does not receive them on Cloudflare."""
    id = s.form_database.strip()
    return id if ops._personal(s) and not s.form_action.strip() and _UUID.match(id) else ""


# ---------------------------------------------------------------- the API of Cloudflare


class _Api:
    """The API with the token of this PC. The words of an error never have the account or the token."""

    def __init__(self):
        if not ops._cloudflare_present():
            raise SiteError("この PC に Cloudflare のトークンがありません。「最初の準備」で、Cloudflare につないでください")
        try:
            from cf_publish import pages
        except ImportError:
            raise SiteError("Cloudflare に公開する部品(cf-publish)が入っていません")
        pages.load_env_file()
        self.cf = pages
        self.pages = pages.Pages(os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"])
        self.d1 = self.pages.base.removesuffix("/pages") + "/d1/database"

    def ask(self, method: str, url: str, **kw):
        try:
            return self.cf._ok(self.cf._request(self.pages.client, method, url, **kw))
        except self.cf.PagesError as e:
            if not str(e).startswith("API error"):
                raise SiteError("Cloudflare につながりません。ネットワークの接続を確かめてください")
            why = str(e).splitlines()[-1][:300]         # the line before has the address with the account
            if url.startswith(self.d1):
                raise SiteError("Cloudflare が、お問い合わせのデータベースを使わせませんでした。API トークンに、"
                                f"「D1」の「編集」(Edit)の権限があるかを確かめてください({why})")
            raise SiteError(f"Cloudflare が断りました({why})")

    def sql(self, id: str, sql: str) -> list:
        got = self.ask("POST", f"{self.d1}/{id}/query", json={"sql": sql})
        return got[0].get("results", []) if got else []


# ---------------------------------------------------------------- the start


def start(folder: str) -> str:
    """Makes the database for the forms in the writer's Cloudflare account and writes its ID into
    サイト.toml. Safe to run again: a database that is there is used. Returns "created" or "exists".
    The forms are on the site after the next publish."""
    f = ops._site_folder(folder)
    s = _site.load_settings(f)
    if not ops._personal(s):
        raise SiteError("フォームを Cloudflare で受け取れるのは、個人のサイトだけです")
    if s.form_action.strip():
        raise SiteError("サイト.toml に「フォームの送り先」があるので、フォームはそのサーバーが受け取ります")
    project = s.cloudflare_project.strip()
    if not project:
        raise SiteError("サイト.toml: Cloudflareのプロジェクト is not set")
    api = _Api()
    name = f"officepress-{project}"
    # `name=` also finds the names that only contain it
    there = next((d for d in api.ask("GET", f"{api.d1}?name={name}") or [] if d.get("name") == name), None)
    id = str((there or api.ask("POST", api.d1, json={"name": name})).get("uuid", ""))
    if not _UUID.match(id):
        raise SiteError("Cloudflare から、データベースの番号が返りませんでした")
    for sql in SCHEMA:
        api.sql(id, sql)
    if s.form_database.strip() != id:
        _keep(f, id)
    return "exists" if there else "created"


def _keep(f: str, id: str):
    """Writes the ID into サイト.toml, before its first table. The other lines stay as they are."""
    path = _site.settings_path(f)
    with open(path, encoding="utf-8-sig", newline="") as fh:
        text = fh.read()
    lines = text.splitlines(keepends=True)
    eol = "\r\n" if "\r\n" in text else "\n"
    line, at, end = f'フォームのデータベース = "{id}"{eol}', len(lines), len(lines)
    for a, b, _table, key, _v in _site._toml_entries(text):
        if key is None or key in ("フォームのデータベース", "form_database"):
            at, end = a, a if key is None else b
            break
    if at and not lines[at - 1].endswith("\n"):
        lines[at - 1] += eol
    lines[at:end] = [line]
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8", newline="") as fh:
        fh.write("".join(lines))
    os.replace(tmp, path)


# ---------------------------------------------------------------- the publish


def program(folder: str, pages: dict) -> str:
    """The program for the forms on `pages` (id of a form -> the pages it is on)."""
    found = {f.id: f for f in forms.list_forms(folder, [])}
    config = {"path": forms.DEFAULT_ACTION, "binding": BINDING, "trap": forms.TRAP, "maxBody": inq.MAX_BODY, "most": MOST,
              "perAddress": inq.PER_ADDRESS, "perSite": inq.PER_SITE,
              "forms": {id: {**forms.template(found[id], forms.DEFAULT_ACTION), "pages": where} for id, where in pages.items() if id in found}}
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "_cloudforms.js"), encoding="utf-8") as fh:
        text = fh.read()
    return text.replace("/*SITE*/ {}", json.dumps(config), 1)


def _bundle(text: str) -> bytes:
    """The program as Cloudflare Pages takes it (`_worker.bundle`): what wrangler sends."""
    mark = "----officepress" + secrets.token_hex(16)
    return (f'--{mark}\r\nContent-Disposition: form-data; name="metadata"\r\n\r\n{json.dumps({"main_module": "_worker.js"})}\r\n'
            f'--{mark}\r\nContent-Disposition: form-data; name="_worker.js"; filename="_worker.js"\r\n'
            f"Content-Type: application/javascript+module\r\n\r\n{text}\r\n--{mark}--\r\n").encode("utf-8")


def deploy(folder: str, out_dir: str, s, pages: dict) -> str:
    """Sends the built site with the program of the forms (`cf_publish.deploy` sends files only).
    Returns the address of the deployment."""
    api = _Api()
    cf, project = api.cf, s.cloudflare_project.strip()
    try:
        files = cf.collect(cf.Path(out_dir), [_site.MANIFEST])
        special = {}
        for name in cf.SPECIAL_FILES:
            p = files.pop("/" + name, None)
            if p is not None:
                special[name] = p.read_bytes()
        special["_worker.bundle"] = _bundle(program(folder, pages))
        # only this address runs the program: the pages stay free and unlimited
        special["_routes.json"] = json.dumps({"version": 1, "include": [forms.DEFAULT_ACTION], "exclude": []}).encode()
        manifest, by_hash = {}, {}
        for where, p in files.items():
            h = cf.file_hash(p.read_bytes(), p.suffix.lstrip("."))
            manifest[where], by_hash[h] = h, p
        if not api.pages.project_exists(project):
            api.pages.create_project(project)
    except cf.PagesError as e:
        raise SiteError(str(e).splitlines()[-1][:300])
    _bind(api, project, database(s))
    try:
        cf.upload_assets(api.pages.upload_token(project), by_hash)
        return api.pages.deploy(project, manifest, "main", special).get("url", "")
    except cf.PagesError as e:
        raise SiteError(str(e).splitlines()[-1][:300])


def _bind(api: _Api, project: str, id: str):
    """Lets the program of the project use the database."""
    where = f"{api.pages.base}/projects/{project}"
    now = ((api.ask("GET", where) or {}).get("deployment_configs") or {}).get("production") or {}
    new = {}
    if ((now.get("d1_databases") or {}).get(BINDING) or {}).get("id") != id:
        new["d1_databases"] = {BINDING: {"id": id}}
    if not now.get("compatibility_date"):
        new["compatibility_date"] = COMPATIBILITY_DATE
    if new:
        api.ask("PATCH", where, json={"deployment_configs": {"production": new}})


# ---------------------------------------------------------------- the messages


def _item(s, row: dict) -> dict:
    """A row of the database as a message of `_inquiries`."""
    data = json.loads(row["data"])
    when = _site.site_now(s, _dt.datetime.fromtimestamp(int(row["at"]) / 1000, _dt.timezone.utc))
    if not _KEY.match(row["key"]):
        raise ValueError("key")
    given = {str(n): v if isinstance(v, str) else [str(x) for x in v] for n, _kind, v in data["fields"]}
    kinds = {n: kind for n, kind, _v in data["fields"]}
    ip, agent = str(row["ip"]), str(data["agent"])
    item = {"id": f"{when:%Y%m%d-%H%M%S}-{row['key']}", "date": f"{when:%Y-%m-%d %H:%M:%S}", "form": str(data["form"]),
            "form_id": str(data["form_id"]), "page": str(data["page"]), "url": str(data["url"]), **inq.sender_of(given, kinds),
            "fields": [[n, v] for n, v in given.items()], "ip": ip, "agent": agent, "mail": {}}
    item["state"] = "spam" if data["trapped"] or inq.has_disallowed(s, item) else "inbox"
    return item


def fetch(folder: str) -> int:
    """Takes the messages from Cloudflare to this PC. A message is deleted there after its file is
    written here. Returns how many are new."""
    f = ops._site_folder(folder)
    s = _site.load_settings(f)
    id = database(s)
    if not id:
        raise SiteError("このサイトは、まだフォームを受け取っていません。「コンタクトフォーム」の画面の「受け取りを始める」を押してください")
    api, store, new, after = _Api(), inq.store_path(f), 0, 0
    os.makedirs(store, mode=0o700, exist_ok=True)
    while True:
        rows = api.sql(id, f"SELECT id, key, at, ip, data FROM inbox WHERE id > {after} ORDER BY id LIMIT {BATCH}")
        done = []
        for row in rows:
            after = max(after, int(row["id"]))
            try:
                item = _item(s, row)
            except (KeyError, TypeError, ValueError):
                continue                # not written by the program: it stays where it is
            path = os.path.join(store, item["id"] + ".json")
            if not os.path.exists(path):        # it is there if the last deletion did not go through
                inq._write(path, item)
                new += 1
            done.append(int(row["id"]))
        if done:
            api.sql(id, f"DELETE FROM inbox WHERE id IN ({', '.join(map(str, done))})")
        if len(rows) < BATCH:
            return new
