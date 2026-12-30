# Tests of 外観: the designs of a site (`site_designs`, `switch_design`) and its menus (`_menus`).
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_look.py
import json
import os
import random
import shutil
import subprocess
import sys
import tempfile

from officepress import _design as design
from officepress import _menus as menus
from officepress import _siteops as ops
from officepress import site


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


root = os.path.realpath(tempfile.mkdtemp(prefix="ow-look-"))


def put(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="") as f:
        f.write(text)


def get(path):
    with open(path, encoding="utf-8", newline="") as f:
        return f.read()


def contents(folder):
    out = {}
    for p in design._contents(folder).values():
        with open(p, "rb") as f:
            out[p] = f.read()
    return out


def new_site(name, toml='タイトル = "サンプル商店"\n'):
    s = os.path.join(root, name)
    put(os.path.join(s, "サイト.toml"), toml)
    put(os.path.join(s, "会社案内.md"), "---\ntitle: 会社案内\norder: 2\n---\n本文\n")
    put(os.path.join(s, "地図.md"), "---\ntitle: 地図\norder: 1\n---\n本文\n")
    put(os.path.join(s, "準備中.md"), "---\ntitle: 準備中\ndraft: true\n---\n本文\n")
    put(os.path.join(s, "記事/2026/2026-12-01-a.md"), "---\ntitle: A\ndate: 2026-12-01\ncategory: [お知らせ]\ntags: [冬]\n---\n本文\n")
    return s


def refused(fn, *args, **kw):
    try:
        fn(*args, **kw)
    except (ValueError, ops.SiteError):
        return True
    return False


# ---------------------------------------------------------------- the designs

s = new_site("designs")
D = os.path.join(s, "デザイン")
O = os.path.join(s, "ほかのデザイン")


def ids():
    return [d.id for d in design.site_designs(s)]


found = design.site_designs(s)
check([d.id for d in found] == ["", "blog", "company", "docs"] and [d.active for d in found] == [True, False, False, False], found)
check(all(os.path.isfile(d.screenshot) for d in found[1:]), "every base design has its picture")
# a base design as it comes is replaced without a trace
check(design.switch_design(s, "blog") == {"title": "ブログ", "kept": ""} and ids() == ["blog", "company", "docs", ""], ids())
check(design.site_designs(s)[0].active and not design.site_designs(s)[0].own, "blog is in use")
check(design.switch_design(s, "company")["kept"] == "" and not os.path.exists(O) and ids()[0] == "company", ids())
check("hero" in get(os.path.join(D, "style.css")), "the files of company")
# other line ends (git on Windows) are not a change
css = get(os.path.join(D, "style.css"))
put(os.path.join(D, "style.css"), css.replace("\n", "\r\n"))
put(os.path.join(D, ".DS_Store"), "x")
check(ids() == ["company", "blog", "docs", ""], "line ends")
# neither is another text of the notes, but they are not lost
put(os.path.join(D, design.DESIGN_NOTES), "# 店の注意\n")
check(ids() == ["company", "blog", "docs", ""], "the notes")
r = design.switch_design(s, "blog")
check(r["kept"] == "ほかのデザイン/会社・団体(変更あり)" and get(os.path.join(s, r["kept"], design.DESIGN_NOTES)) == "# 店の注意\n", r)
shutil.rmtree(O)
design.switch_design(s, "company")
# a changed design is put aside with all its files and comes back
put(os.path.join(D, "style.css"), css + ".mine { color: red }\n")
put(os.path.join(D, "絵/logo.svg"), "<svg/>")
now = design.site_designs(s)[0]
check((now.id, now.title, now.own, now.active) == ("デザイン", "会社・団体(変更あり)", True, True), now)
r = design.switch_design(s, "docs")
check(r == {"title": "手引き・お知らせ", "kept": "ほかのデザイン/会社・団体(変更あり)"}, r)
check(ids() == ["docs", r["kept"], "blog", "company", ""], ids())
check(get(os.path.join(O, "会社・団体(変更あり)", "絵/logo.svg")) == "<svg/>", "every file is kept")
kept = r["kept"]
check(design.switch_design(s, kept) == {"title": "会社・団体(変更あり)", "kept": ""} and not os.path.exists(O), ids())
check(get(os.path.join(D, "style.css")).endswith(".mine { color: red }\n") and os.path.isfile(os.path.join(D, "絵/logo.svg")), "it is back")
# back to the built-in layout; two designs of one name have two folders
check(design.switch_design(s, "")["kept"] == kept and not os.path.exists(D) and ids()[0] == "", ids())
design.switch_design(s, "company")
put(os.path.join(D, "style.css"), css + ".other { color: blue }\n")
check(design.switch_design(s, "blog")["kept"] == kept + "-2", os.listdir(O))
check([d.title for d in design.site_designs(s)][1:3] == ["会社・団体(変更あり)", "会社・団体(変更あり)-2"], design.site_designs(s))
# the name and the description of a theme of WordPress, and the picture
mine = os.path.join(O, "spring")
put(os.path.join(mine, "ページ.html"), '<html><head><link rel="stylesheet" href="{本文のCSS}"></head><body><nav>{メニュー}</nav>{本文}<i>春</i></body></html>')
put(os.path.join(mine, "style.css"), "/*\n * Theme Name: 春: 明るい\n * Description: お店向けです。 */\nbody { color: green }\n")
put(os.path.join(mine, "screenshot.png"), "png")
d = next(d for d in design.site_designs(s) if d.id == "ほかのデザイン/spring")
check((d.title, d.summary, os.path.basename(d.screenshot)) == ("春: 明るい", "お店向けです。", "screenshot.png"), d)
# looking at a design changes nothing
before = contents(s)
pv = ops.preview(s, design=d.id)
check("<i>春</i>" in get(pv["page"]) and "会社案内" in get(pv["page"]), "the site with the other design")
check(not os.path.exists(os.path.join(pv["out"], "screenshot.png")), "the picture is not published")
shutil.rmtree(pv["out"])
pv = ops.preview(s, design="")
check("<i>春</i>" not in get(pv["page"]) and "site-nav" in get(pv["page"]), "the built-in layout")
shutil.rmtree(pv["out"])
sample = design.preview_design(s, design=d.id)
check("<i>春</i>" in get(sample.top) and "年末年始の営業日について" in get(sample.top), "the sample with it")
shutil.rmtree(sample.out)
shutil.rmtree(design.preview_design(s, design="").out)
check(design.check_design(s, d.id).ok, str(design.check_design(s, d.id)))
check(before == contents(s), "a preview changed the site")
# the designs that wait are no pages of the site
rep = site.build(s, os.path.join(root, "out"))
check(not [b for b in rep.built + rep.copied if "ほかのデザイン" in b or "春" in b], rep.built)
check(not [a for a in ops.list_articles(s) if "デザイン" in a.path], "nor in the list")
# a name that is not a design; a change that fails leaves the old one
check(refused(design.switch_design, s, "no") and refused(ops.preview, s, design="../x"), "unknown design")
use = design.use_design
design.use_design = lambda *a: (_ for _ in ()).throw(OSError("disk full"))
put(os.path.join(D, "style.css"), "mine")
state = contents(s)
try:
    design.switch_design(s, "docs")
    check(False, "no error")
except OSError:
    pass
design.use_design = use
check(state == contents(s), "the old design is in use after a failure")
check(not [n for n in os.listdir(s) if n.startswith(".design-")], os.listdir(s))

# ---------------------------------------------------------------- a menu as a list

L = lambda text: [{"label": x.strip(), "link": x.strip() + ".md", "sub": x.startswith(" ")} for x in text.split(",")]
T = lambda items: ",".join((" " if x["sub"] else "") + x["label"] for x in items)
m = L("a, b, c,d,e, f")
check(T(menus.move_item(m, 0, True)) == "d,a, b, c,e, f" and T(menus.move_item(m, 4)) == "a, b, c,e, f,d", "with what is under it")
check(T(menus.move_item(m, 1, True)) == "a, c, b,d,e, f" and T(menus.move_item(m, 2)) == "a, c, b,d,e, f", "among its own")
check(not menus.can_move(m, 0) and not menus.can_move(m, 1) and not menus.can_move(m, 2, True) and not menus.can_move(m, 4, True)
      and not menus.can_move(m, 5, True), "the ends")
check(T(menus.nest_item(m, 4)) == "a, b, c,d, e, f" and T(menus.nest_item(m, 0)) == T(m) and m[4]["sub"] is False, "nest")
check(T(menus.lift_item(m, 1)) == "a, c,b,d,e, f" and T(menus.lift_item(m, 0)) == T(m), "lift")
check(T(menus.remove_item(m, 0)) == "b,c,d,e, f" and T(menus.remove_item(m, 1)) == "a, c,d,e, f", "remove")
check(menus.problems(L("a, b,b, b")) == [] and menus.problems(L("a, b, b,a")) == [(2, "twice"), (3, "twice")], "labels")
check(menus.problems([{"label": " ", "link": "", "sub": True}]) == [(0, "parent"), (0, "label"), (0, "link")], "empty")

# ---------------------------------------------------------------- サイト.toml

s = new_site("menus", '# 店のサイト\nタイトル = "サンプル商店"\n禁止の語 = """\n[メニュー]\n"x" = "y"\n"""\n')
toml = os.path.join(s, "サイト.toml")
start = get(toml)
r = menus.read_menu(s)
check(r["default"] and [(x["label"], x["link"]) for x in r["items"]]
      == [("ホーム", "index.html"), ("記事一覧", "archive.html"), ("地図", "地図.md"), ("会社案内", "会社案内.md")], r)
c = menus.menu_choices(s)
check([x["label"] for x in c["pages"]] == ["ホーム", "記事一覧", "地図", "会社案内"] and len(c["categories"]) == 1, c)
rep = site.build(s, os.path.join(root, "m1"))
check(os.path.isfile(os.path.join(root, "m1", *c["categories"][0]["link"].split("/"))), "the page of the category is there")
default_top = get(os.path.join(root, "m1", "index.html"))
# writing the default menu shows the same site
r = menus.write_menu(s, r["items"])
check(not r["default"] and get(toml).startswith(start), get(toml))
site.build(s, os.path.join(root, "m2"))
check(get(os.path.join(root, "m2", "index.html")) == default_top, "the default menu, written")
# taking it away gives the file and the default back
check(menus.delete_menu(s)["default"] and get(toml).strip() == start.strip(), get(toml))
check(menus.delete_menu(s)["default"], "nothing to remove")

text = ('タイトル = "店"\r\n\r\n# 上のメニュー\r\n[メニュー]\r\n# 最初\r\nホーム = "index.html"   # トップ\r\n'
        "会社 = '会社案内.md'\r\n\"外\" = \"https://example.com/a?b=c\"\r\n\r\n# 会社の下\r\n[メニュー.\"会社\"]\r\n地図 = \"地図.md\"\r\n\r\n"
        '# カテゴリーの説明\r\n[カテゴリー]\r\nお知らせ = "店の知らせ"\r\n\r\n[メニュー2]\r\n規約 = "無い.html"')
s = new_site("keeps", text)
toml = os.path.join(s, "サイト.toml")
r = menus.read_menu(s)
check([(x["label"], x["sub"], x["missing"]) for x in r["items"]] == [("ホーム", False, False), ("会社", False, False),
      ("地図", True, False), ("外", False, False)] and not r["default"], r)
check(menus.read_menu(s, 2)["items"][0]["missing"], "a page that is not there")
menus.write_menu(s, r["items"])
check(get(toml) == text, "writing the same menu changes no byte")
# the order, a label and a new item: the other lines stay
items = menus.move_item(r["items"], 0, True)
items[2] = dict(items[2], label="トップ")
items.append({"label": 'A "b" = c', "link": "準備中.md", "sub": False})
check(items[0]["label"] == "会社" and items[2]["label"] == "トップ", items)
r = menus.write_menu(s, items)
want = text.replace("# 最初\r\nホーム = \"index.html\"   # トップ\r\n会社 = '会社案内.md'\r\n", "会社 = '会社案内.md'\r\n# 最初\r\n\"トップ\" = \"index.html\"   # トップ\r\n") \
    .replace('a?b=c"\r\n', 'a?b=c"\r\n"A ”b” ＝ c" = "準備中.md"\r\n')
check(get(toml) == want, get(toml))
check([x["missing"] for x in r["items"]] == [False, False, False, False, True], "a draft is not on the site")
# a new name of the parent takes its table along; the last item under it takes the table away
items = [dict(x) for x in r["items"]]
items[0]["label"] = "私たち"
menus.write_menu(s, items)
check('# 会社の下\r\n[メニュー.私たち]\r\n地図 = "地図.md"\r\n' in get(toml) and '"私たち" = "会社案内.md"\r\n' in get(toml), get(toml))
menus.write_menu(s, menus.lift_item(items, 1))
check("メニュー.私たち" not in get(toml) and '"外" = ' in get(toml) and '# カテゴリーの説明\r\n[カテゴリー]' in get(toml), get(toml))
check([(x["label"], x["sub"]) for x in menus.read_menu(s)["items"]][:2] == [("私たち", False), ("地図", False)], get(toml))
menus.write_menu(s, [{"label": "規約", "link": "会社案内.md"}, {"label": "RSS", "link": "feed.xml"}], 2)
check(get(toml).endswith('[メニュー2]\r\n規約 = "会社案内.md"\r\n"RSS" = "feed.xml"\r\n'), get(toml))
check(menus.write_menu(s, [], 1) == {"items": [], "default": False}, "an empty menu is a menu")
check(refused(menus.write_menu, s, L("a, b"), 2) and refused(menus.write_menu, s, L(" a")) and refused(menus.write_menu, s, L("a,a")), "refused")
put(toml, "壊れた行\n")
check(refused(menus.write_menu, s, L("a")) and get(toml) == "壊れた行\n", "a file that cannot be read is not written")

# any change of a menu is read back as it was written, and nothing else changes
rnd = random.Random(int(os.environ.get("SEED", "1")))
s = new_site("random", text)
toml = os.path.join(s, "サイト.toml")
names = ["会社", "ホーム", "a.b", "c d", "# e", "[f]", "'g'", "メニュー", "トップ", "true", "1", "日\u3000本"]
for step in range(300):
    which = rnd.choice([1, 1, 1, 2])
    items = menus.read_menu(s, which)["items"]
    for _ in range(rnd.randint(1, 3)):
        k = rnd.randrange(len(items)) if items else 0
        do = rnd.choice(["add", "add", "move", "down", "nest", "lift", "remove", "label", "link"])
        if do == "add" or not items:
            items = items + [{"label": rnd.choice(names), "link": rnd.choice(["地図.md", "index.html#x", "https://a.example/?q=1&r=2"]), "sub": False}]
        elif do in ("label", "link"):
            items[k] = dict(items[k], **{do: rnd.choice(names)})
        else:
            fn = {"move": menus.move_item, "nest": menus.nest_item, "lift": menus.lift_item, "remove": menus.remove_item,
                  "down": lambda x, i: menus.move_item(x, i, True)}[do]
            items = fn(items, k)
    if which == 2:
        items = [dict(x, sub=False) for x in items]
    if menus.problems(items):
        continue
    other = menus.read_menu(s, 3 - which)
    keep = site.load_settings(s).category_notes
    if rnd.random() < 0.05:
        menus.delete_menu(s, which)
    else:
        got = menus.write_menu(s, items, which)["items"]
        key = lambda xs: [(menus.clean(x["label"]), menus.clean_link(x["link"]), x["sub"]) for x in xs]
        check(key(got) == key(items), (step, items, got, get(toml)))
        text_now = get(toml)
        menus.write_menu(s, got, which)
        check(get(toml) == text_now, (step, "writing again changed the file"))
    check(menus.read_menu(s, 3 - which) == other and site.load_settings(s).category_notes == keep
          and not site.load_settings(s).problems, (step, get(toml), site.load_settings(s).problems))
    check("\n" not in get(toml).replace("\r\n", "") and "# カテゴリーの説明\r\n[カテゴリー]" in get(toml), get(toml))

# ---------------------------------------------------------------- the commands
s = new_site("cli")
env = dict(os.environ, PYTHONIOENCODING="utf-8")


def cli(*args):
    return subprocess.run([sys.executable, "-m", "officepress", *args], capture_output=True, text=True, encoding="utf-8", env=env)


r = cli("design-switch", s, "docs", "--json")
check(r.returncode == 0 and json.loads(r.stdout) == {"title": "手引き・お知らせ", "kept": ""}, r)
r = cli("design-list", s)
check(r.stdout.startswith("* docs: ") and '  "": 標準' in r.stdout, r)
check(json.loads(cli("menu", s, "--json").stdout)["default"], "menu")
check(cli("design-switch", s, "x").returncode != 0, "an unknown design")

shutil.rmtree(root, ignore_errors=True)
print("look: ok")
