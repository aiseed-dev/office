# Tests of the blocks of the text: the accordion, the steps, the FAQ and the balloon.
# Run by tools/ci-officepress.sh. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_blocks.py
import os
import re
import shutil
import sys
import tempfile

root = tempfile.mkdtemp(prefix="ow-blocks-")
os.environ.update(HOME=root, USERPROFILE=root, GIT_CONFIG_GLOBAL=os.path.join(root, "gitconfig"), GIT_CONFIG_NOSYSTEM="1")

from officepress import _blocks as blocks  # noqa: E402
from officepress import _sitecontent as content  # noqa: E402
from officepress import site  # noqa: E402


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def fill(body):
    said = []
    html = blocks.fill(body, said.append)
    return html.replace(blocks.STYLE, ""), said


def flat(html):
    return re.sub(r"\s*\n\s*", "", html)


# -- the HTML of each block

faq = "<p>前</p>\n<p>【FAQ】</p>\n<h3>問 1</h3>\n<p>答え 1</p>\n<h4>細目</h4>\n<p>続き</p>\n<h3 id=\"q2\">問 <b>2</b></h3>\n<p>答え 2</p>\n<p>【/FAQ】</p>\n<p>後</p>\n"
html, said = fill(faq)
check(not said and flat(html) == '<p>前</p><dl class="op-faq"><div class="op-faq-item"><dt>問 1</dt><dd><p>答え 1</p><h4>細目</h4><p>続き</p></dd></div>'
      '<div class="op-faq-item" id="q2"><dt>問 <b>2</b></dt><dd><p>答え 2</p></dd></div></dl><p>後</p>', (html, said))
check(blocks.fill(faq, print).count("<style>") == 1, "one style for the page")
html, said = fill("<p>【ＦＡＱ】</p><h3>問</h3><p>答え</p><p>【/faq】</p>")
check(not said and "op-faq-item" in html, "the letters of a Japanese keyboard")

html, said = fill("<p>【ステップ】</p>\n<p>始めに</p>\n<h2>一</h2>\n<p>あ</p>\n<h2>二</h2>\n<p>い</p>\n<p>【/ステップ】</p>\n")
check(not said and flat(html) == '<p>始めに</p><ol class="op-steps"><li><div class="op-step-title">一</div><p>あ</p></li>'
      '<li><div class="op-step-title">二</div><p>い</p></li></ol>', (html, said))

html, said = fill("<p>【アコーディオン】</p>\n<h3>題</h3>\n<blockquote><h2>引用の見出し</h2></blockquote>\n<p>【/アコーディオン】</p>\n")
check(not said and flat(html) == '<div class="op-accordion"><details><summary>題</summary><div class="op-accordion-body">'
      '<blockquote><h2>引用の見出し</h2></blockquote></div></details></div>', (html, said))

html, said = fill('<p>【ふきだし 名前=&quot;A &amp; B&quot; 画像=&quot;../a.png&quot; 向き=&quot;右&quot;】</p>\n<p>どうぞ</p>\n<p>【/ふきだし】</p>\n')
check(not said and flat(html) == '<div class="op-balloon op-balloon-right"><div class="op-balloon-who"><img src="../a.png" alt="" width="64" height="64">'
      '<span>A &amp; B</span></div><div class="op-balloon-text"><p>どうぞ</p></div></div>', (html, said))
# the lines without an empty line between are one paragraph
for joined in ('<p>【ふきだし 名前=&quot;店長&quot;】どうぞ<strong>今</strong>【/ふきだし】</p>', '<p>【ふきだし　名前＝“店長”】<br>\nどうぞ<strong>今</strong><br>\n【/ふきだし】</p>'):
    html, said = fill(joined)
    check(not said and "<span>店長</span>" in html and "<p>どうぞ<strong>今</strong></p>" in html, (html, said))
html, said = fill("<p>【ふきだし】</p><p>あ</p><p>【/ふきだし】</p>")
check(not said and "op-balloon-who" not in html, "a balloon without a speaker")

# a block in a block, and the same block twice
html, said = fill("<p>【FAQ】</p><h3>問</h3><p>【ふきだし】あ【/ふきだし】</p><p>【/FAQ】</p><p>【FAQ】</p><h3>問</h3><p>答え</p><p>【/FAQ】</p>")
check(not said and html.count("op-faq-item") == 2 and '<dd>\n<div class="op-balloon">' in html, (html, said))

# -- what is not a block stays as it was written, and the writer is told

for body, words in (
        ("<p>【FAQ】</p>\n<h3>問</h3>\n<p>答え</p>\n", "閉じる"),
        ("<p>答え</p>\n<p>【/FAQ】</p>\n", "始まり"),
        ("<p>【FAQ】</p>\n<ul><li><p>【/FAQ】</p>\n</li></ul>\n", "中と外")):
    html, said = fill(body)
    check(html == body and len(said) == 1 and words in said[0], (body, html, said))
html, said = fill("<p>【FAQ】</p><p>【ステップ】</p><h3>一</h3><p>あ</p><p>【/FAQ】</p>")
check(len(said) == 1 and "【/ステップ】" in said[0] and "<p>【ステップ】</p>" in html and "op-faq" in html, (html, said))
html, said = fill("<p>【FAQ】</p><p>見出しが無い</p><p>【/FAQ】</p>")
check(len(said) == 1 and "見出し" in said[0] and html.strip() == "<p>見出しが無い</p>", (html, said))
html, said = fill("<p>【ふきだし 名=&quot;店長&quot; 向き=&quot;上&quot;】あ【/ふきだし】</p>")
check(len(said) == 2 and "「名」" in said[0] and "「上」" in said[1] and "op-balloon-text" in html, (html, said))
for body in ("<p>【お知らせ】</p>\n", "<p>質問は【FAQ】を見てください。</p>\n", "<p><code>【FAQ】</code></p>\n",
             "<pre><code>【FAQ】\n\n【/FAQ】</code></pre>\n", "<!-- <p>【FAQ】</p> -->\n"):
    check(fill(body) == (body, []), body)
check(blocks._balanced("<p>a<br><img src='x'></p>") and not blocks._balanced("</li><li>"), "balanced")

# -- a site: Markdown, AsciiDoc and HTML give the same blocks, and the picture of a balloon is a file of the site

S = os.path.join(root, "サイト")
MD = """はじめに。

【ふきだし 名前="店長" 画像="../画像/a.png"】

いらっしゃいませ。

【/ふきだし】

【ステップ】

### 選ぶ

- 一つ
- 二つ

### 送る

[選び方](../b.md)

【/ステップ】

【FAQ】

### 送料は

500 円です。

【/FAQ】

【アコーディオン】

### 保証

1 年です。

【/アコーディオン】
"""
ADOC = MD.replace("### ", "==== ").replace("- ", "* ").replace("[選び方](../b.md)", "xref:../b.adoc[選び方]")
PNG = bytes.fromhex("89504e470d0a1a0a0000000d4948445200000001000000010806000000" "1f15c4890000000d49444154789c6360606060000000050001a5f645400000000049454e44ae426082")
for rel, data in (("サイト.toml", "タイトル = \"見本\"\nURL = \"https://example.com/\"\n"), ("a/m.md", "---\ntitle: 一\n---\n\n" + MD), ("b.md", "---\ntitle: b\n---\n\nb\n"),
                  ("a/n.adoc", "= 二\n\n" + ADOC.replace("b.adoc", "b.md")), ("a/h.html", "<title>三</title><body><p>【FAQ】</p><h2>問</h2><p>答え</p><p>【/FAQ】</p></body>"),
                  ("画像/a.png", PNG), ("画像/使わない.png", PNG)):
    p = os.path.join(S, *rel.split("/"))
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(data if isinstance(data, bytes) else data.encode("utf-8"))
r = site.build(S)
check(not r.warnings and not r.broken_links, (r.warnings, r.broken_links))
out = os.path.join(S, site.load_settings(S).output)


def built(rel):
    with open(os.path.join(out, *rel.split("/")), encoding="utf-8") as f:
        return f.read()


found = []
for rel in ("a/m.html", "a/n.html"):
    page = built(rel)
    found.append(re.search(r'<div class="op-balloon">.*</details>', page, re.S).group(0))
    check(page.count(blocks.STYLE) == 1 and "【" not in page, rel)
check(found[0] == found[1] and '<a href="../b.html">' in found[0], found)
check("op-faq-item" in built("a/h.html"), "an HTML page")
check(os.path.isfile(os.path.join(out, "画像", "a.png")), "the picture of the balloon is published")
check("op-" not in built("b.html"), "a page without blocks has nothing of them")
used = {i["path"]: i["used_by"] for i in content.list_images(S)}
check(sorted(used["画像/a.png"]) == ["a/m.md", "a/n.adoc"] and not used["画像/使わない.png"], used)
with open(os.path.join(S, "a", "m.md"), "a", encoding="utf-8") as f:
    f.write("\n【FAQ】\n")
r = site.build(S)
check(len(r.warnings) == 1 and r.warnings[0].startswith("a/m.md: ") and "【/FAQ】" in r.warnings[0], r.warnings)

# -- what the app puts in is a block without anything to tell, in both kinds of files

from officework import Document  # noqa: E402

for suffix, start in ((".md", "---\ntitle: x\n---\n\n本文\n"), (".adoc", "= x\n\n本文\n")):
    for name in blocks.NAMES:
        p = os.path.join(S, "new" + suffix)
        with open(p, "w", encoding="utf-8") as f:
            f.write(start)
        d = Document(p)
        d.insert_blocks(1, blocks.new_block(name, 'てん"長】', "画像/a.png", True))
        d.save(p)
        r = site.build(S)
        os.unlink(p)
        check(len(r.warnings) == 1 and not r.broken_links, (name, suffix, r.warnings))       # that of a/m.md
        page = built("new.html")
        check(re.search(r'class="op-(accordion|steps|faq|balloon op-balloon-right)"', page) and "【" not in page, (name, suffix, page))

check(blocks.speakers([("a/m.md", MD), ("a/n.adoc", ADOC), ("c.md", '【ふきだし 名前="客" 向き="右"】\n【ふきだし】\n')])
      == [("店長", "画像/a.png", "左"), ("客", "", "右")], "speakers")

shutil.rmtree(root, ignore_errors=True)
print("ok")
