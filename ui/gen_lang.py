#!/usr/bin/env python3
"""言語を1コマンドで増やす生成プログラム。

材料(訳)は `ui/i18n/<locale>.json` — **記号の鍵 → その言語の訳**:

    {"save": "保存", …}

**鍵は記号です**(2026-08-26 発注者「キーは英語の省略形で適当に決めれば
いい。そうすれば、英語の表現が少々変更されても変更する必要がない」)。
英語も訳の1つで、`ui/i18n/en.json` にあります。番号で指していた頃は、
鍵の並びが1つ動くと 13 言語の訳が全部ずれ、しかも数は合ったままなので
見張りが緑でした。
訳を書くのは人か AI(claude の定額 = Claude Code / サブエージェント)の仕事。

    python3 ui/gen_lang.py --todo             # 材料 ui/i18n/keys.json を出す
    python3 ui/gen_lang.py zh                 # ui/i18n/zh.json から生成・登録
    python3 ui/gen_lang.py --check            # 登録済み全言語の表を検査

生成するもの(すべて「手で書かない」ファイル):
- face/src/ribbon_<loc>.rs — リボン(標準のボタンは vendor の本家対訳、
  こちら独自のボタンは材料の訳)
- lang/src/i18n_<loc>.rs — 文言の対訳表
- lang/src/i18n_tables.rs / face/src/ribbon_tables.rs — 登録簿
- lang/src/lib.rs / ui/src/lib.rs の gen_lang:begin〜end 区間

検査(止まる条件): 訳の欠け・穴埋め {} の数の不一致・
vendor に無い標準ボタンの語。**表の揃わない言語は登録しない**(方針)。
"""
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
I18N_DIR = HERE / "i18n"
EN_TABLE = ROOT / "lang/src/i18n_en.rs"

sys.path.insert(0, str(HERE))
import gen_ribbon_locale as grl  # noqa: E402
import locales  # noqa: E402  綴りの正本(札・module・vendor はここだけが知る)


# ---- 材料の鍵(番号 → 原文)------------------------------------------------

def literal_at(src, i):
    j = i + 1
    while j < len(src):
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == '"':
            return j + 1, src[i:j + 1]
        j += 1
    raise ValueError("unterminated literal")


KEYS_JSON = I18N_DIR / "keys.json"


def keys_authority():
    """鍵の正本 `ui/i18n/keys.json` を読む。

    **鍵は英語です**(2026-08-26 の移行)。前は `lang/src/i18n_en.rs` が
    「日本語の鍵 → 英語」の表で、鍵の一覧もそこが持っていました。鍵が
    英語になったので、英語の対訳表という物が要らなくなり、鍵の一覧だけが
    ここに残りました。日本語は `ui/i18n/ja.json` の訳です。

    **番号はやめました**(2026-08-26 発注者「どうして番号で管理して
    いるのだ」)。訳は鍵で引きます。番号で指していたときは、鍵の並びが
    1つ動くと 13 言語の訳が全部ずれ、しかも数は合ったままなので見張りが
    緑でした。実際に一度ずらしました。
    """
    return json.loads(KEYS_JSON.read_text(encoding="utf-8"))


def unescape(lit):
    """Rust のソースリテラル → 実行時の文字列(\\n・\\"・行継続)"""
    body = lit[1:-1]
    out = []
    i = 0
    while i < len(body):
        c = body[i]
        if c == "\\":
            n = body[i + 1]
            if n == "\n":
                i += 2
                while i < len(body) and body[i] in " \t":
                    i += 1
                continue
            out.append({"n": "\n", "t": "\t", '"': '"', "\\": "\\"}.get(n, n))
            i += 2
            continue
        out.append(c)
        i += 1
    return "".join(out)


def escape(s):
    """実行時の文字列 → Rust のソースリテラル"""
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n") + '"'


def material():
    """材料: 記号の鍵と、そこに付く英語・日本語。

    **鍵は記号です**(2026-08-26)。英語も日本語も訳の1つで、
    `ui/i18n/en.json` と `ui/i18n/ja.json` にあります。`--todo` が訳す人に
    両方見せるのは、英語だけだと、こちら独自の機能は何のことか分からない
    からです。
    """
    ja_text = load_json_translations("ja")
    en_text = load_json_translations("en")
    rows = []
    for r in keys_authority():
        keys = r["key"]
        rows.append({
            "kind": r["kind"],
            "key": escape(keys),        # ソースのリテラルの形
            "sym": keys,
            "en": en_text.get(keys, keys),
            "ja": ja_text.get(keys, ""),
        })
    return rows


def load_json_translations(loc):
    """`ui/i18n/<loc>.json` を {keys: 訳} で読む。無ければ空。"""
    p = I18N_DIR / f"{loc}.json"
    if not p.exists():
        return {}
    return json.loads(p.read_text(encoding="utf-8"))


def holes(s):
    """穴埋めの並び({}・{:…})。訳と原文で一致しなければならない"""
    return re.findall(r"\{\{|\}\}|\{[^}]*\}", s)


# ---- 生成 -------------------------------------------------------------------

def mod_name(loc):
    """ロケール札 → Rust の module 名。変換の正本は ui/locales.py —
    小文字落とし(pt-BR → i18n_pt_BR 警告、2026-08-11)は札の側で保証される"""
    return locales.module(loc)


def registered():
    """生成済みの言語(en + ribbon/i18n の対が揃っているもの)。
    正本(locales.TAGS)に無い物が生えていたら止める — 綴り違いの
    ファイルが静かにもう1組できるのが、この正本が防ぐ事故そのもの"""
    langs = []
    # **リボンの表は face(gpui を持たない層)へ移った**(2026-08-15)。
    # ここを直し忘れると langs が空になり、**13言語の登録が丸ごと消える**
    # (実際に一度消した — 静かに空にするので気づきにくい)
    for p in sorted((ROOT / "face/src").glob("ribbon_*.rs")):
        if p.name == "ribbon_tables.rs":
            continue
        m = p.stem[len("ribbon_"):]
        loc = m.replace("_", "-")
        if loc not in locales.TAGS:
            sys.exit(f"正本に無いロケールのファイルがあります: {p.name}"
                     f"(ui/locales.py の TAGS に足すか、ファイルを消す)")
        langs.append(loc)
    return langs


def table_langs():
    """**対訳表を持つ言語**(`lang/src/i18n_<loc>.rs` がある物)。

    リボンの登録簿と分かれています。**en はリボンだけ持ちます** —
    鍵が英語なので対訳表が要りません(2026-08-26)。1つの一覧で両方を
    賄っていたときは、en の表を消したとたんリボンの登録からも落ちて、
    英語のリボンが出なくなりました。
    """
    return [l for l in registered()
            if (ROOT / f"lang/src/i18n_{mod_name(l)}.rs").exists()]


def write_registries():
    langs = table_langs()
    # lang 側
    body = [
        "//! 文言の対訳表の登録簿。**このファイルは ui/gen_lang.py が生成する。**",
        "//! 手で書かない — 言語を足すときは gen_lang.py を回す。",
        "",
        "/// 表の揃った言語(ja は鍵そのものなので載らない)",
        "pub const LANGS: &[&str] = &[" + ", ".join(f'"{l}"' for l in langs) + "];",
        "",
        "pub fn table(lang: &str) -> Option<&'static [(&'static str, &'static str)]> {",
        "    match lang {",
    ]
    for l in langs:
        body.append(f'        "{l}" => Some(crate::i18n_{mod_name(l)}::TABLE),')
    body += ["        _ => None,", "    }", "}", ""]
    (ROOT / "lang/src/i18n_tables.rs").write_text("\n".join(body), encoding="utf-8")

    # ui 側。**リボンは en も持ちます**(対訳表と一覧が違う)
    langs = registered()
    body = [
        "//! リボンの表の登録簿。**このファイルは ui/gen_lang.py が生成する。**",
        "//! 手で書かない — 言語を足すときは gen_lang.py を回す。",
        "",
        "use super::ribbon::Tab;",
        "",
        "pub fn tabs(lang: &str) -> Option<(&'static [Tab], &'static [Tab])> {",
        "    // 言語のファイルは語の対だけ。表は localized が骨組みへ差し込んで組む",
        "    let (lang, words, by_id) = match lang {",
    ]
    for l in langs:
        m = mod_name(l)
        body.append(
            f'        "{l}" => ("{l}", crate::ribbon_{m}::WORDS, crate::ribbon_{m}::WORDS_BY_ID),')
    body += [
        "        _ => return None,",
        "    };",
        "    Some(super::ribbon::localized(lang, words, by_id))",
        "}",
        "",
    ]
    (ROOT / "face/src/ribbon_tables.rs").write_text("\n".join(body), encoding="utf-8")

    # lib.rs の目印区間
    def patch(path, lines):
        src = open(path, encoding="utf-8").read()
        begin = src.index("// gen_lang:begin")
        begin = src.index("\n", begin) + 1
        end = src.index("// gen_lang:end")
        open(path, "w", encoding="utf-8").write(src[:begin] + lines + src[end:])

    # A few Euro-Office labels of the Japanese table carry zero-width spaces on purpose,
    # so its module keeps clippy's invisible_characters lint off
    ja_allow = ("// Generated by ui/gen_lang.py; a few Euro-Office labels carry zero-width spaces on purpose\n"
                "#[allow(clippy::invisible_characters)]\n")
    patch(ROOT / "lang/src/lib.rs",
          "".join((ja_allow if mod_name(l) == "ja" else "") + f"pub mod i18n_{mod_name(l)};\n"
                  for l in table_langs())
          + "pub mod i18n_tables;\n")
    patch(ROOT / "face/src/lib.rs",
          "".join(f"pub mod ribbon_{mod_name(l)};\n" for l in registered()))


def check_table(loc):
    """i18n_<loc>.rs が鍵の正本と同じ鍵集合か・穴埋めが揃っているか。"""
    m = mod_name(loc)
    if True:
        src = open(ROOT / f"lang/src/i18n_{m}.rs", encoding="utf-8").read()
        pairs = []
        i = src.find("pub const TABLE")
        while True:
            i = src.find('("', i)
            if i < 0:
                break
            j, key = literal_at(src, i + 1)
            k = src.find('"', j)
            j2, val = literal_at(src, k)
            pairs.append((key, val))
            i = j2
        keys = {unescape(k) for k, _ in pairs}
        want = {r["key"] for r in keys_authority() if r["kind"] == "msg"}
        if keys != want:
            miss = sorted(want - keys)[:5]
            extra = sorted(keys - want)[:5]
            sys.exit(f"{loc}: 鍵がずれています(欠け {len(want-keys)} 例 {miss} / "
                     f"余分 {len(keys-want)} 例 {extra})")
    # **穴埋めは英語の訳と比べます。** 鍵は記号なので穴がありません
    # (2026-08-26)。前は鍵が文そのものだったので鍵と比べていました
    english = load_json_translations("en")
    for k, v in pairs:
        keys, translation = unescape(k), unescape(v)
        if not translation.strip() and english.get(keys, "").strip():
            sys.exit(f"{loc}: 空の訳があります: {keys}")
        if holes(english.get(keys, "")) != holes(translation):
            sys.exit(f"{loc}: 穴埋めが合いません: {keys}"
                     f"({english.get(keys, '')[:34]} → {translation[:34]})")
    return len(pairs)


def load_translations(loc):
    """訳の JSON を読み、材料に対して検査する(欠け・空・穴埋め)"""
    mat = material()
    tr_path = I18N_DIR / f"{loc}.json"
    if not tr_path.exists():
        sys.exit(f"訳の材料がありません: {tr_path}(--todo で鍵を出し、訳を書く)")
    got = json.load(open(tr_path, encoding="utf-8"))
    missing = [r["sym"] for r in mat if r["sym"] not in got]
    if missing:
        sys.exit(f"{loc}: 訳の欠けが {len(missing)} 個({missing[:5]} …)")
    bad = []
    for r in mat:
        t = got[r["sym"]]
        # **穴埋めは英語の訳と比べます。** 鍵は記号なので穴がありません
        # **空白だけの訳もあります**(字下げの「    」など)。英語も
        # 空白だけなら、それは正しい訳です
        if not t.strip() and r["en"].strip():
            bad.append(f"空の訳: {r['sym']}")
        elif holes(r["en"]) != holes(t):
            bad.append(f"穴埋めが合いません: {r['sym']}({r['en'][:34]} → {t[:34]})")
    if bad:
        sys.exit(f"{loc}: 検査で {len(bad)} 件:\n  " + "\n  ".join(bad[:20]))
    return mat, got


def ribbon_text(loc):
    """What gen_ribbon_locale.py writes for face/src/ribbon_<loc>.rs."""
    import io
    from contextlib import redirect_stdout, redirect_stderr
    old_argv = sys.argv
    sys.argv = ["gen_ribbon_locale.py", loc]
    buf = io.StringIO()
    try:
        with redirect_stdout(buf), redirect_stderr(io.StringIO()):
            grl.main()
    finally:
        sys.argv = old_argv
    return buf.getvalue()


def check_ribbon(loc):
    """Fail when the committed ribbon table differs from the generator's."""
    p = ROOT / f"face/src/ribbon_{mod_name(loc)}.rs"
    if not p.exists():
        return
    if p.read_text(encoding="utf-8") != ribbon_text(loc):
        sys.exit(f"{p.relative_to(ROOT)} differs from what the generator writes: "
                 f"run python3 ui/gen_lang.py {loc} (a word that must differ "
                 "goes into PINS in ui/gen_ribbon_locale.py)")


def generate(loc):
    mat, got = load_translations(loc)

    m = mod_name(loc)
    # 文言の表。**en も書きます**(2026-08-26 に鍵を記号にしたので、
    # 英語も訳の1つに戻りました)
    if True:
        body = [
            f"//! 画面の文言の {loc} の対訳表 — **鍵は英語の文そのもの**。",
            "//! このファイルは ui/gen_lang.py が生成する(訳の材料は"
            f" ui/i18n/{loc}.json)。手で書かない。",
            "",
            "pub const TABLE: &[(&str, &str)] = &[",
        ]
        for r in mat:
            if r["kind"] != "msg":
                continue
            body.append(f"    ({r['key']}, {escape(got[r['sym']])}),")
        body += ["];", ""]
        (ROOT / f"lang/src/i18n_{m}.rs").write_text("\n".join(body), encoding="utf-8")

    # リボン(標準のボタンは vendor、独自のボタンは材料の訳)。
    #
    # **重ねるのは gen_ribbon_locale.py の側でやります**(2026-08-21)。
    # 前はここで `OVERRIDES` に材料の訳を重ねていたので、あちらを単独で
    # 回したときと**違う物が出ていました**。`ribbon_gen_check.py` は単独で
    # 回すので、`OVERRIDES` だけ直すと食い違い、`ui/i18n` だけ直すと
    # こちらが勝つ、という取り合いになっていました(同じ日に2回踏んだ)。
    #
    # いまは `grl.i18n_の訳()` が `ui/i18n/<言語>.json` を直に読みます。
    # ここは呼ぶだけです。
    (ROOT / f"face/src/ribbon_{m}.rs").write_text(ribbon_text(loc), encoding="utf-8")

    write_registries()
    n = check_table(loc)
    print(f"{loc}: 文言 {n} 句 + リボンを生成・登録しました")


def main():
    I18N_DIR.mkdir(exist_ok=True)
    if "--todo" in sys.argv:
        mat = material()
        out = [{"key": r["sym"], "kind": r["kind"]} for r in mat]
        p = I18N_DIR / "keys.json"
        # 終わりに改行を付けます(付けないと、次に手で書いたときに
        # 差分が「最後の行が変わった」に見えます)
        p.write_text(json.dumps(out, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        print(f"{p} に {len(out)} 句(訳は ui/i18n/<locale>.json に"
              ' [{"i": 番号, "t": "訳"}] で)')
        return
    if "--validate" in sys.argv:
        # 生成せず訳だけ検査(並列の翻訳作業向け — 共有ファイルに触れない)
        for loc in [a for a in sys.argv[1:] if not a.startswith("-")]:
            loc = locales.canonical(loc)
            load_translations(loc)
            print(f"{loc}: 訳は完全です(生成は gen_lang.py {loc} で)")
        return
    if "--check" in sys.argv:
        # The ribbon takes the words of Euro-Office, whose source is not in the repository
        # (GitHub does not have it): the tables of the messages are checked there all the same
        ribbon = (grl.ROOT / "documenteditor/main/locale").is_dir()
        if not ribbon:
            print("NOT RUN: the ribbon tables are not compared, vendor/web-apps is not here")
        for l in ["en"] + [l for l in registered() if l != "en"]:
            n = check_table(l)
            if ribbon:
                check_ribbon(l)
            print(f"{l}: OK({n} 句)")
        return
    locs = [locales.canonical(a) for a in sys.argv[1:] if not a.startswith("-")]
    if not locs:
        sys.exit("使い方: gen_lang.py <locale>… | --todo | --check")
    for loc in locs:
        generate(loc)


if __name__ == "__main__":
    main()
