"""The messages of the operations in Japanese, for the screens of the app.

The operations (`site`, `_siteops` and the modules beside them) are also used from Python and from
the command line, and there a message stays as it is written in the code: many of them are English.
The screens of the app are Japanese, so they pass every message through `ja()`.

`{}` in a key stands for a part that changes (a path, a date, a name); `{0}`, `{1}` … are those
parts in the Japanese text. A part can be a message itself. `tests/test_site_messages.py` reads the
code and fails for a message that has no entry here.
"""

from __future__ import annotations

import functools
import re

TERMS = {"category": "カテゴリー", "tag": "タグ", "categories": "カテゴリー", "tags": "タグ",
         "this PC": "この PC", "the server": "サーバー"}

MESSAGES = {
    # the comments
    "the file of comments cannot be read: {}": "コメントのファイルを読めません: {0}",
    "the file of comments must be a list of objects, each with an id": "コメントのファイルの形が正しくありません",
    "two comments of the file have the same id": "コメントのファイルに、同じ番号のコメントが 2 つあります",
    "the state is approved, pending, spam or trash": "コメントの状態の指定が正しくありません",
    "no comment {} in the file": "コメントがありません: {0}",
    # the designs
    "{}/ is already there and has files in it; use overwrite to put the base design over it":
        "{0} のフォルダーがもうあり、中にファイルがあります",
    "{} is not a folder": "{0} はフォルダーではありません",
    "there is no design {} for this site": "このサイトで使えるデザインに、{0} はありません",
    "{}/ is not in {}": "{1} に、{0} のフォルダーがありません",
    "there is no base design {}; they are: {}": "用意されたデザインに、{0} はありません。あるのは {1} です",
    "{}: there is no {}": "{0}: {1} がありません",
    "{}: {} (line {}) has links in it, and it is inside a link":
        "{0}: {2} 行目の {1} にはリンクが入りますが、別のリンクの中に書かれています",
    "{}: url({}) is in the variable {}, and {} uses it: the path is read from there; write the url where it is used":
        "{0}: 変数 {2} の url({1}) は、使っている {3} の場所から読まれます。url は、使う所に書いてください",
    "{}: {} (line {}) is not inside any of {}, so it cannot repeat":
        "{0}: {2} 行目の {1} は、くり返せる要素({3})の中にないので、くり返せません",
    "{}: the part around {} (line {}) holds the whole page or the body, so the whole of it would repeat":
        "{0}: {2} 行目の {1} を囲む部分に、ページ全体か本文が入っているので、全体がくり返されます",
    "{}: two parts with {} follow each other (line {}), and each repeats on its own; write data-item=\"{}\" in the tag "
    "of the element around both":
        "{0}: {2} 行目で、{1} の部分が 2 つ続いていて、別々にくり返されます。両方を囲む要素のタグに data-item=\"{3}\" を書いてください",
    "{}: only the files {} are used as templates; this one is copied as it is":
        "{0}: テンプレートになるのは {1} だけです。このファイルは、そのまま写します",
    # the contact forms and the menu
    "the state is inbox, spam or trash": "メッセージの状態の指定が正しくありません",
    "no server: the site folder has no origin": "このサイトには、サーバーの設定がありません",
    "the server returned {}": "サーバーの処理が失敗しました(終了コード {0})",
    "{}: the menu cannot be written without changing another setting":
        "{0}: ほかの設定を変えずにメニューを書けません。ファイルを直接直してください",
    "{}: the menu cannot be written with these labels": "{0}: このラベルでは、メニューを書けません",
    "the second menu has one level only": "2 つ目のメニューには、下の階層を作れません",
    "an item of the menu has no label: {}": "メニューに、ラベルの無い項目があります: {0}",
    "an item of the menu has no link: {}": "メニューに、リンクの無い項目があります: {0}",
    "two items of the menu have the same label: {}": "メニューに、同じラベルの項目が 2 つあります: {0}",
    "the first item cannot be under another one: {}": "最初の項目は、下の階層に置けません: {0}",
    # posts, pages, pictures, categories and the trash
    "every place needs a choice": "すべての所で、残す文を選んでください",
    "not a file of the site: {}": "サイトのファイルではありません: {0}",
    "not a folder: {}": "フォルダーではありません: {0}",
    "there is a file already: {}": "同じ名前のファイルがもうあります: {0}",
    "there is a page with that name already: {}": "同じ名前のページがもうあります: {0}",
    "no such page: {}": "ページがありません: {0}",
    "no such article: {}": "投稿がありません: {0}",
    "no such file: {}": "ファイルがありません: {0}",
    "no such picture: {}": "画像がありません: {0}",
    "not in the trash: {}": "ゴミ箱にありません: {0}",
    "the name is empty": "名前を入れてください",
    "the title is empty": "タイトルを入れてください",
    "Windows keeps the name {} for itself": "{0} は Windows が使う名前なので、付けられません",
    "kind is 'category' or 'tag'": "カテゴリーかタグを指定してください",
    "write one name (without commas)": "名前は 1 つだけ、コンマを入れずに書いてください",
    "{}: the {} could not be rewritten; change it in the file": "{0}: {1}を書き替えられませんでした。ファイルを直接直してください",
    "{} has no version {}": "{0} に、版 {1} はありません",
    "the date '{}' cannot be read (write 2026-12-21)": "日付「{0}」が読めません。2026-12-21 のように書いてください",
    "a page cannot be put in this folder: {}": "このフォルダーには、ページを置けません: {0}",
    "only a Markdown article keeps these in its front matter": "この項目を持てるのは、Markdown の投稿だけです",
    "a picture can be put into a Markdown or AsciiDoc article only": "画像を入れられるのは、Markdown と AsciiDoc の投稿だけです",
    "the picture must be png, jpg, gif, webp or svg": "使える画像は、png、jpg、gif、webp、svg です",
    "the picture cannot be read: {}": "画像を読めません: {0}",
    # saving and publishing
    "Merge the changes of the server": "サーバーの変更を取り込む",
    "Ask for the writer's name, then call set_writer": "ユーザーの名前が決まっていません",
    "Recorded on this PC": "この PC に記録しました",
    "Recorded on this PC only: no server is set (the site folder has no origin)":
        "サーバーの設定が無いので、この PC だけに記録しました",
    "The changes are recorded on this PC. The server could not be reached; save again later":
        "変更をこの PC に記録しました。サーバーにつながらないので、後でもう一度保存してください",
    "The changes are recorded on this PC. They could not be sent to the server":
        "変更をこの PC に記録しました。サーバーには送れませんでした",
    "The changes are recorded on this PC. Save again": "変更をこの PC に記録しました。もう一度保存してください",
    "The server refused the changes. They are recorded on this PC":
        "サーバーが変更を断りました。変更は、この PC に記録してあります",
    "The same lines were changed by someone else. Nothing is lost; choose which to keep and call resolve_conflicts":
        "同じ行を、ほかの人も直しています。どちらを残すか選んでください",
    "There is nothing to save yet": "まだ保存する物がありません",
    "Saved and shared": "保存して、サーバーに送りました",
    "Nothing has changed": "変わった所はありません",
    "the server changed again and again while saving": "保存している間に、サーバーの内容が何度も変わりました",
    "the merge failed: {}": "サーバーの変更を取り込めませんでした: {0}",
    "git merge-file failed: {}": "文をまとめられませんでした: {0}",
    "{}: the choice must be 'ours', 'theirs', 'both' or {'text': ...}": "{0}: 残す文の指定が正しくありません",
    "The server does not let this writer publish. The changes are saved: {}":
        "このユーザーは公開できません。変更は保存してあります: {0}",
    "The server could not publish: {}": "サーバーで公開できませんでした: {0}",
    "The site could not be published: {}": "サイトを公開できませんでした: {0}",
    "Published": "公開しました",
    "Written": "書き出しました",
    "The site could not be written: {}": "サイトを書き出せませんでした: {0}",
    "サイト.toml: a site of one person (使い方 = \"個人\") is published to cloudflare (公開先)":
        "サイト.toml: 個人のサイト(使い方 = \"個人\")の「公開先」は、cloudflare にしてください",
    "サイト.toml: 公開先 '{}' is not known (use folder or cloudflare)":
        "サイト.toml: 公開先「{0}」は使えません。folder か cloudflare にしてください",
    "サイト.toml: 公開フォルダー is not set": "サイト.toml: 「公開フォルダー」が決まっていません",
    "サイト.toml: Cloudflareのプロジェクト is not set": "サイト.toml: 「Cloudflareのプロジェクト」が決まっていません",
    "--if-due is for a server; a site of one person is published with `publish`":
        "予約の時刻に公開する処理は、サーバー用です。個人のサイトでは使えません",
    "{} is not a site folder from the server (no git repository). Make it with setup_clone / `setup-clone`":
        "{0} は、サイトの写しではありません。「最初の準備」を進めてください",
    "{} is not the server's working copy of the site (no git repository)": "{0} は、サーバーにあるサイトの写しではありません",
    "{} is not the server's working copy of the site": "{0} は、サーバーにあるサイトの写しではありません",
    "nothing has been saved to the server yet": "サーバーに、まだ何も保存されていません",
    "the publish folder {} must not hold the working copy": "公開のフォルダー {0} の中に、サイトの写しを置けません",
    "the Cloudflare token is not on {} (CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID in the environment or "
    "~/.config/cloudflare/pages.env)": "{0}に、Cloudflare のトークンがありません",
    "cf-publish is not installed on {}: pip install 'officepress[cloudflare]'":
        "{0}に、Cloudflare へ公開する部品(cf-publish)が入っていません",
    # the first setup
    "the command '{}' is not installed": "「{0}」のコマンドが入っていません",
    "'{}' did not finish in {} seconds": "「{0}」の処理が、{1} 秒で終わりませんでした",
    "git {}: {}": "git の処理({0})が失敗しました: {1}",
    "git clone: {}": "サイトを写せませんでした: {0}",
    "a passphrase is not supported on Windows yet: make the key without one":
        "Windows では、パスフレーズ付きの鍵をまだ作れません。パスフレーズなしで作ってください",
    "the public key could not be made from the key (passphrase?): {}":
        "鍵から公開鍵を作れませんでした。鍵にパスフレーズがあるかもしれません: {0}",
    "the address has no path (write site@host:/srv/blog.git)":
        "アドレスに、サーバーの中の場所がありません。site@host:/srv/blog.git のように書いてください",
    "the server could not make the repository: {}": "サーバーに、サイトの置き場所を作れませんでした: {0}",
    "{} is a different repository ({})": "{0} には、別のサイト({1})があります",
    "{} is another repository (not a site of one person)": "{0} には、個人のサイトではない別の git リポジトリーがあります",
    "{} is not empty": "{0} は空ではありません",
    "the address is https:// and the name of the site": "アドレスは、https://hanako-blog.pages.dev/ のように入れてください",
    "サイト.toml: URL is not set": "サイト.toml に「URL」がありません",
    "the project name is made of lowercase letters, digits and - (up to 58)":
        "公開の名前には、英語の小文字、数字、- を使います(58 文字まで)",
    "the title of the site and the writer's name are needed": "サイトのタイトルと、ユーザーの名前を入れてください",
    "the account ID is 32 letters and digits (0-9, a-f)": "アカウント ID は、0〜9 と a〜f の 32 文字です",
    "this is not an API token": "API トークンの形ではありません",
    "a folder on this PC": "この PC のフォルダーです",
    "git is not installed on the server": "サーバーに git が入っていません",
    # the build and the settings
    "URL is not set in the settings: feed.xml has relative links":
        "サイトの設定に URL がありません。更新の知らせ(feed.xml)のリンクに、サイトのアドレスが付きません",
    "the output folder must not be the site folder itself": "出力のフォルダーに、サイトのフォルダーは使えません",
    "{}: cannot be read: {}": "{0}: 読めません: {1}",
    "{}: the date '{}' cannot be read, so the page is a fixed page": "{0}: 日付「{1}」が読めないので、固定ページにしました",
    "{}: order '{}' is not a number": "{0}: 順序「{1}」が数字ではありません",
    "{} comes from a page; the page of the shop is not made": "{0} は同じ名前のページから作ったので、ショップのページは作りません",
    "{} comes from the page index; the front page is not made":
        "{0} は同じ名前のページから作ったので、トップページは作りません",
    "{} comes from a page; the archive is not made": "{0} は同じ名前のページから作ったので、投稿の一覧は作りません",
    "{} comes from a page; the list of the folder is not made": "{0} は同じ名前のページから作ったので、フォルダーの一覧は作りません",
    "一覧.{}: there is no page in the folder": "一覧.{0}: フォルダーに、公開するページがありません",
    "一覧.{}: this folder cannot have a list": "一覧.{0}: このフォルダーの一覧は作れません",
    "一覧.{}: 並べ方 '{}' is not known (use 日付 or 順番)": "一覧.{0}: 並べ方「{1}」は使えません。日付 か 順番 にしてください",
    "言語.{}: there is no page in the folder {}/": "言語.{0}: フォルダー {1} に、公開するページがありません。この言語のページは作りません",
    "言語.{}: '{}' is not a language code (en, zh-Hant ...)": "言語.{0}: 「{1}」は言語の記号ではありません。en、zh-Hant のように書きます",
    "{}: 言語.{}: this is the language of the site itself": "{0}: 言語.{1}: サイトの「言語」と同じです。ほかの言語だけを書きます",
    "言語.{}: 日付の書式 has a wrong value": "言語.{0}: 「日付の書式」の値が正しくありません",
    "{}/ has no place for the links to the other languages ({})": "{0} に、ほかの言語へのリンクを出す印({1})がありません",
    "the site has no language {} (サイト.toml: [言語.{}])": "サイトに、言語「{0}」の設定がありません。サイト.toml に [言語.{0}] を書いてください",
    "this page is in that language already": "このページは、もうその言語です",
    "{} already exists; the {} {} has no page": "{0} がもうあるので、{1}「{2}」のページは作りません",
    "these {} names differ only in case or width: {}": "大文字と小文字、全角と半角だけが違う{0}があります: {1}",
    "{} is missing: the pages use the built-in layout": "{0} が無いので、決まったレイアウトで作りました",
    "{} replaces the file the build made at the same path": "{0} を、同じ場所に作ったファイルの代わりに使いました",
    "{}: SNSの画像: there is no file '{}'": "{0}: SNSの画像: ファイル「{1}」がありません",
    "{}: 使い方 '{}' is not known (use 個人 or チーム)": "{0}: 使い方「{1}」は使えません。個人 か チーム にしてください",
    "{}: 言語.{}.メニュー.{}: the menu has no entry '{}'": "{0}: 言語.{1}.メニュー.{2}: メニューに「{3}」がありません",
    "{}: メニュー.{}: the menu has no entry '{}'": "{0}: メニュー.{1}: メニューに「{2}」がありません",
    "{}: {} must be a table": "{0}: 「{1}」は、[{1}] の表の形で書いてください",
    "{}: unknown key {}": "{0}: 「{1}」という設定はありません",
    "{}: {} has a wrong value": "{0}: 「{1}」の値が正しくありません",
    "{}: line {}: {}": "{0}: {1} 行目: {2}",
    "line {}: {}": "{0} 行目: {1}",
    "not a setting: {}": "設定の形ではありません: {0}",
    "the text is not closed": "文字の終わりの引用符がありません",
    "the list is not closed": "一覧の終わりの ] がありません",
    # the system
    "[Errno 2] {}: {}": "ファイルかフォルダーがありません: {1}",
    "[Errno 13] {}: {}": "使う権限がありません: {1}",
    "[Errno 17] {}: {}": "もうあります: {1}",
    "[Errno 28] {}": "ディスクの空きがありません",
    "[Errno 30] {}": "書き込めない場所です",
}


@functools.lru_cache(maxsize=1)
def _table() -> list:
    """(pattern, Japanese), the entries with the most fixed text first, so that a general one
    ("{}: {} …") does not take the text of a special one."""
    out = []
    for key, text in MESSAGES.items():
        fixed = key.split("{}")
        out.append((len("".join(fixed)), re.compile("(.+?)".join(re.escape(x) for x in fixed), re.S), text))
    return [(p, text) for _n, p, text in sorted(out, key=lambda x: -x[0])]


def ja(message) -> str:
    """The message in Japanese. A message that is not in the table (one that is Japanese already, or
    the words of git or ssh) comes back as it is."""
    text = str(message)
    if text in TERMS:
        return TERMS[text]
    for pattern, japanese in _table():
        m = pattern.fullmatch(text)
        if m:
            parts = [ja(x) for x in m.groups()]
            return re.sub(r"\{(\d)\}", lambda n: parts[int(n.group(1))], japanese)
    m = re.fullmatch(r"(\S+\.(?:toml|md|adoc|html): )(.+)", text, re.S)      # the file, and what is wrong in it
    return m.group(1) + ja(m.group(2)) if m else text
