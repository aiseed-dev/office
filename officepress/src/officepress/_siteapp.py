"""The site app: a screen on the operations of `officepress`.

    officepress app [folder]

It is a Flet program that runs in the aiseed office window (`officework.flet.run`), because
Flet's own window cannot edit a document: the body of an article is a `Doc`, with the Markdown
panel. Nothing is done only here. Every button calls a function of `officepress`
(`new_article`, `list_articles`, `set_article_meta`, `save_draft`, `resolve_conflicts`,
`preview`, `publish`, `history`, `setup_key`, `setup_check`, `setup_server`, `setup_clone`,
`set_writer`), so the same work can be done from Python or the command line.

The first part of this module is the screen model: plain functions that decide what the
screen shows (the list filter, the new-article form, the choices for a conflict, the words for
a result). It does not import Flet, so it is tested without a window (`test_site_app.py`).
The second part is the Flet program. `flet` is imported only when the app starts.

The labels are Japanese in one table (`T`): officework.flet has no translation of its own.
"""

from __future__ import annotations

import asyncio
import contextlib
import datetime as _dt
import html
import os
import pathlib
import re
import shutil
import subprocess
import sys
import unicodedata
import webbrowser
from dataclasses import dataclass, field

from . import _comments as comments
from . import _design as design
from . import _menus as menus
from . import _sitecontent as content
from . import _siteops as ops
from . import site as _site
from . import _edition as edition
from ._messages import ja

SiteError = ops.SiteError

# ---------------------------------------------------------------- the words

# The manual with pictures (its source is officepress/docs/manual). Opened only when asked for
MANUAL_URL = "https://aiai.aiseed.dev/officepress/"

T = {
    "title": "サイトの管理",
    "no_writer": "(名前が未設定)", "history": "履歴", "publish": "公開",
    # the menu at the left: the names and the order of WordPress
    "m_dashboard": "ダッシュボード", "m_home": "ホーム",
    "m_posts": "投稿", "m_all_posts": "投稿一覧", "m_add_post": "投稿を追加", "m_categories": "カテゴリー", "m_tags": "タグ",
    "m_media": "メディア", "m_library": "ライブラリ",
    "m_pages": "固定ページ", "m_all_pages": "固定ページ一覧", "m_add_page": "固定ページを追加",
    "m_comments": "コメント", "m_appearance": "外観", "m_themes": "テーマ", "m_menus": "メニュー",
    "m_users": "ユーザー", "m_profile": "プロフィール",
    "m_tools": "ツール", "m_history": "履歴", "m_settings": "設定", "m_setup": "最初の準備",
    "m_collapse": "メニューを閉じる", "hello": "こんにちは、{name} さん", "help": "ヘルプ", "open_manual": "手引きを開く",
    # the dashboard
    "glance": "概要", "n_posts": "{n}件の公開済みの投稿", "n_pages": "{n}件の公開済みページ", "n_comments": "{n}件のコメント",
    "activity": "アクティビティ", "soon": "公開間近", "recent": "最近公開", "recent_comments": "最近のコメント",
    "no_activity": "アクティビティがありません。", "comment_on": "{name} さんから「{title}」へ",
    "today": "今日", "tomorrow": "明日", "day": "{m}月{d}日", "day_year": "{y}年{m}月{d}日",
    "quick_draft": "クイックドラフト", "f_content": "内容", "quick_hint": "アイデアを書き留めてみましょう。",
    "save_quick": "下書き保存", "quick_ok": "下書きを作成しました。「下書きで保存」を押すと記録します。",
    "my_drafts": "最新の下書き", "all_drafts": "すべての下書きを表示", "no_drafts": "最近の下書きはありません。",
    # the list of posts and pages
    "v_all": "すべて", "v_publish": "公開済み", "v_future": "予約済み", "v_draft": "下書き", "v_changed": "未保存",
    "v_trash": "ゴミ箱", "col_author": "投稿者", "col_categories": "カテゴリー", "col_tags": "タグ", "col_comments": "コメント",
    "col_original": "元の場所", "all_dates": "すべての日付", "all_cats": "すべてのカテゴリー", "month": "{y}年{m}月",
    "filter": "絞り込み", "bulk": "一括操作", "apply": "適用", "bulk_trash": "ゴミ箱へ移動", "bulk_restore": "復元",
    "search_posts": "投稿を検索", "search_pages": "固定ページを検索", "f_search": "タイトルの文字",
    "n_items": "{n}個の項目", "page_of": "{i} / {n}", "edit": "編集", "quick_edit": "クイック編集", "row_trash": "ゴミ箱へ移動",
    "duplicate": "複製", "p_duplicate": "複製しています…", "duplicated": "「{title}」を下書きで複製しました。",
    "translate": "{language}版を追加", "open_translation": "{language}版を編集", "p_translate": "作っています…",
    "row_preview": "プレビュー", "update": "更新", "f_status": "ステータス", "none": "—",
    "no_posts": "投稿が見つかりませんでした。", "no_pages": "固定ページが見つかりませんでした。",
    "quick_md_only": "クイック編集は、Markdown のファイルだけで使えます。「編集」で開いてください。",
    "select_rows": "先に、行の左のチェックボックスで選んでください。", "select_action": "先に、一括操作を選んでください。",
    "trashed_n": "{n} 件をゴミ箱に移しました。", "restored_n": "{n} 件を下書きとして戻しました。",
    "updated": "更新しました。「下書きで保存」を押すと記録します。", "profile_ok": "名前を変えました。",
    "new_page": "固定ページを追加", "f_parent": "親のフォルダー(省略できます)",
    "save_draft": "下書きで保存", "preview": "プレビュー",
    "col_title": "タイトル", "col_date": "日付",
    "mark_draft": "下書き", "mark_scheduled": "予約済み", "mark_members": "会員だけ", "mark_changed": "未保存", "mark_new": "新規", "mark_deleted": "削除",
        # new article
    "new_title": "投稿を追加", "f_title": "タイトル", "f_date": "日付(例: 2026-12-21)",
    "f_categories": "カテゴリー(「,」で区切って入力)", "f_pick": "いまあるカテゴリーから選ぶ",
    "create": "作って書き始める", "cancel": "キャンセル", "back": "戻る",
    "err_title": "タイトルを入れてください。",
    "err_date": "日付が読めません。2026-12-21 のように書いてください。",
    # editor
    "f_tags": "タグ(「,」で区切って入力)",
    "to_posts": "‹ 投稿一覧", "to_pages": "‹ 固定ページ一覧", "panel": "設定", "panel_post": "投稿", "panel_page": "固定ページ",
    "f_new_category": "新しいカテゴリー", "add": "追加", "no_cats": "カテゴリーはまだありません。",
    "f_summary": "抜粋", "f_image": "アイキャッチ画像", "pick_image": "画像を選ぶ", "drop_image": "画像を外す",
    "image_help": "一覧や SNS で共有されたときに使います。", "f_members": "会員だけに見せる", "members_off": "「会員のログイン」のプラグインを有効化するまで、このページは公開されません。",
    "preview_members": "会員だけのページです。会員でない人には、タイトルとログインのリンクだけが見えます。",
    "note_draft": "下書きです。サイトには載りません。", "note_future": "予約済みです。この日付になるまで、サイトには載りません。",
    "note_publish": "次に「公開」を押したときに、サイトに載ります。",
    "panel_help": "ここの内容は、保存のときに投稿の先頭に書き込みます。",
    "meta_md_only": "タイトルとこのパネルの内容は、Markdown のファイルだけで変えられます。このファイルでは、本文に書いてください。",
    "f_new_name": "新しい名前", "rename": "名前を変える",
    "terms_help": "名前を変えると、その名前を持つ投稿をすべて書き換えて記録します。使っている名前に変えると、2 つが 1 つになります。",
    "no_terms": "まだありません。", "term_row": "{name}({n} 件)",
    "renamed_ok": "{n} 個のファイルを書き換えました。", "p_rename": "書き換えています…",
    "unsaved": "まだ保存していない変更があります。",
    # preview
    "preview_title": "公開の前に確かめる", "open_browser": "ブラウザーで開く",
    "do_publish": "この内容で公開する", "preview_pages": "作ったページ: {n} 枚",
    "preview_draft": "この投稿は下書きです。サイトには載りません。ここには、公開したときの見た目を出しています。",
    "publish_draft": "この投稿は下書きです。「この内容で公開する」を押すと、公開済みに変えて、サイトに載せます。",
    "preview_scheduled": "この投稿は予約済みです。日付が来るまでは、公開しても載りません。ここには、日付になったときの見た目を出しています。",
    "preview_broken": "つながらないリンクが {n} 件あります。",
    "preview_text": "ページの文字(デザインを当てた見た目は、ブラウザーで開くと見られます)",
    # conflict
    "conflict_title": "同じ所が直されています",
    "conflict_help": "別の人が、同じ投稿の同じ行を直していました。どちらの文を残すか、場所ごとに選んでください。",
    "ours": "自分の文", "theirs": "サーバーの文", "both": "両方", "continue": "この選択で続ける",
    "place": "{i} か所め", "file_choice": "このファイルは",
    "kind_deleted_by_us": "自分は削除しましたが、サーバーでは直されています。",
    "kind_deleted_by_them": "サーバーでは削除されましたが、自分は直しています。",
    "kind_both_added": "同じ名前の投稿を、両方が新しく作りました。",
    "kind_binary": "画像などのファイルです。どちらかを選びます。",
    "choose_all": "すべての場所で、残す文を選んでください。",
    "raw_md": "Markdown のまま見る", "raw_adoc": "AsciiDoc のまま見る", "empty_side": "(空)",
    # history
    "history_title": "履歴", "history_site": "サイト全体", "history_article": "この投稿だけ",
    "no_history": "まだ履歴がありません。", "more_files": " ほか {n} 件",
    "compare": "今との違い", "go_back": "この版に戻す", "diff_title": "今の内容との違い",
    "diff_old": "この版", "diff_new": "今", "diff_none": "違いはありません。",
    "reverted_ok": "前の版に戻しました。戻したことも履歴に残ります。", "p_diff": "比べています…", "p_revert": "戻しています…",
    "no_images": "画像はまだありません。",
    "used_by": "使っている投稿: {names}", "not_used": "どの投稿も使っていません。", "used_design": "デザインか設定で使っています。",
    # the trash
    "to_trash": "ゴミ箱へ移動", "restore": "復元",
    "trash_empty_list": "ゴミ箱は空です。", "trash_help": "戻した投稿は下書きになります。公開するときは、下書きの印を外します。",
    "trashed_ok": "ゴミ箱に移しました。一覧の上の「ゴミ箱」から戻せます。サーバーには、次の保存で送ります。",
    "restored_ok": "下書きとして戻しました({path})。",
    "empty_trash": "ゴミ箱を空にする", "empty_title": "ゴミ箱を空にしますか",
    "empty_ask": "ゴミ箱にある投稿と固定ページを、合わせて {n} 件、完全に削除します。アプリからは戻せません。",
    "empty_do": "完全に削除する", "emptied_ok": "{n} 件を完全に削除しました。",
    "p_trash": "ゴミ箱に移しています…", "p_restore": "戻しています…", "p_empty": "削除しています…",
    # 外観: the themes (the designs of the site) and the menus
    "themes_help": "サイトの見た目を選びます。今のテーマは、サイトのフォルダーの「デザイン」にあります。"
                   "「ほかのデザイン」に入れたフォルダーも、ここに並びます。",
    "active_theme": "有効: {name}", "activate": "有効化", "live_preview": "ライブプレビュー", "no_shot": "画像がありません",
    "theme_ok": "新しいテーマを有効化しました。「公開」を押すと、サイトの見た目が変わります。",
    "theme_kept": "前のテーマは「{path}」に残しました。", "p_theme": "テーマを替えています…",
    "theme_preview": "ライブプレビュー: {name}",
    "theme_preview_help": "見た目は、ブラウザーで開いて確かめます。サイトは、まだ変わりません。",
    "theme_preview_now": "見た目は、ブラウザーで開いて確かめます。",
    "open_site": "このサイトの投稿で開く", "open_sample": "見本の投稿で開く",
    "sample_help": "見本には、表、箇条書き、引用、画像、長いタイトルが入っています。",
    "theme_good": "直す所は見つかりませんでした。", "theme_faults": "直す所が {n} 件あります。",
    "fault_missing": "足りないファイル", "fault_mark": "知らない印", "fault_repeat": "繰り返せない印",
    "fault_link": "つながらないリンク", "fault_net": "ネットが要る物", "fault_other": "そのほか",
    "which_menu": "編集するメニューを選択:", "menu_1": "メニュー", "menu_2": "2 つ目のメニュー",
    "menu_auto": "いまは、固定ページから自動で作ったメニューです。「メニューを保存」を押すと、この並びに決まります。",
    "menu_no_place": "今のテーマには、2 つ目のメニューを出す場所がありません。",
    "menu_add": "メニュー項目を追加", "menu_structure": "メニュー構造", "menu_cats": "カテゴリー", "menu_custom": "カスタムリンク",
    "add_to_menu": "メニューに追加", "f_url": "URL", "f_link_text": "リンク文字列", "f_nav_label": "ナビゲーションラベル",
    "sub_item": "サブ項目", "up_one": "ひとつ上へ", "down_one": "ひとつ下へ", "under": "{name} 下の階層へ",
    "out_from": "{name} 下の階層から外す", "remove": "削除", "close": "閉じる",
    "menu_empty": "項目がありません。「メニュー項目を追加」から足してください。",
    "menu_missing": "サイトに無いページです(下書き、削除、名前の変更など)。",
    "save_menu": "メニューを保存", "delete_menu": "メニューを削除", "p_menu": "メニューを書いています…",
    "menu_saved": "メニューを保存しました。「公開」を押すと、サイトのメニューが変わります。",
    "menu_deleted": "メニューを削除しました。固定ページから自動で作るメニューに戻ります。",
    "menu_deleted_2": "2 つ目のメニューを削除しました。",
    "menu_unsaved": "メニューの変更を、まだ保存していません。「メニューを保存」を押してください。もう一度押すと、変更を捨てて移ります。",
    "err_menu_label": "ナビゲーションラベルを入れてください。", "err_menu_link": "「{name}」の URL を入れてください。",
    "err_menu_twice": "「{name}」が 2 つあります。別のラベルにしてください。",
    "err_menu_parent": "最初の項目は、下の階層に置けません。", "err_custom": "URL とリンク文字列を入れてください。",
    "select_items": "先に、チェックボックスで選んでください。",
    # comments
    "comments_help": "受け付けたコメントのファイル(JSON)の場所を入れます。このファイルはサイトのフォルダーの外に置きます。"
                     "「承認」したコメントだけが、次の公開でページに載ります。",
    "queue": "受け付けたコメントのファイル", "queue_open": "読み込む", "no_comments": "コメントはありません。",
    "approve": "承認", "unapprove": "保留", "spam": "スパム", "comment_trash": "ゴミ箱へ",
    "st_pending": "承認待ち", "st_approved": "承認済み", "st_spam": "スパム", "st_trash": "ゴミ箱",
    "st_rejected": "受け付けません", "proposed_approved": "承認待ち(承認の条件に合っています)",
    "proposed_trash": "禁止の語があります", "p_moderate": "記録しています…",
    # name
    "name_title": "ユーザーの名前", "name_help": "履歴に出る名前です。この PC のこのサイトだけに記録します。サーバーに登録された名前と同じにします(違うと、保存を断られます)。",
    "name_label": "名前", "name_ok": "決める", "err_name": "名前を入れてください。",
    # setup
    "setup_title": "最初の準備",
    "setup_intro": "サーバーとつなぐ準備を、上から順に進めます。済んだ所は、やり直しても安全です。",
    "s_server": "サーバーのアドレス(例: site@example.com:/srv/blog.git)",
    "s_folder": "この PC に写す場所", "s_passphrase": "鍵のパスフレーズ(省略できます)",
    "s1": "1. 自分の鍵を作る", "s1_btn": "鍵を作る",
    "s1_help": "鍵はこの PC の中で作り、秘密の鍵は外に出しません。パスフレーズは、ssh-agent に鍵を登録して使います。",
    "s2": "2. サーバーの管理者に公開鍵を渡す", "s2_copy_key": "公開鍵をコピー",
    "s2_copy_steps": "管理者の手順をコピー",
    "s2_help": "公開鍵は人に見せてかまいません。管理者が 1 回だけ、ユーザーの名前とメールアドレスといっしょにサーバーに登録します。",
    "s3": "3. 接続を確かめる", "s3_btn": "接続を確かめる",
    "s3_accept": "新しいサーバーの鍵を受け入れる",
    "s4": "4. サーバーにサイトを作る", "s4_btn": "サイトを作る",
    "s4_help": "サイトを作れるのは、管理者だけです。ほかの人が押すと、もうサイトがあるかを確かめます。",
    "s5": "5. この PC に写す", "s5_btn": "写す",
    "s6": "6. ユーザーの名前を決める", "s6_btn": "名前を決める",
    "s_done": "準備ができました。", "go_list": "投稿一覧へ",
    "ok_mark": "済", "todo_mark": "未", "need_server": "サーバーのアドレスを入れてください。",
    "need_folder": "写す場所を入れてください。",
    "key_made": "鍵を作りました。", "key_found": "この PC の鍵を使います。",
    "server_ok": "サーバーにサイトを作りました。", "server_exists": "サーバーにはもうサイトがあります。",
    "clone_ok": "この PC に写しました。", "clone_exists": "この PC にはもう写してあります。",
    "fingerprint": "サーバーの鍵の指紋",
    "copied": "コピーしました。", "copy_failed": "コピーできませんでした。選んでコピーしてください。",
    # how the site is kept: one person, or a team with a server
    "mode_help": "このサイトの使い方を選びます。",
    "mode_personal": "個人で使う", "mode_team": "チームで使う",
    "mode_personal_help": "1 人で、この PC で書きます。サーバーは要りません。この PC から Cloudflare Pages に公開します。"
                          "お問い合わせフォームも使えます。会員のログインと、ショップの注文は使えません。",
    "mode_team_help": "何人かで書きます。自社の Web サーバーで共有し、サーバーが公開します。"
                      "お問い合わせフォーム、会員のログイン、ショップの注文も使えます。",
    "mode_again": "使い方を選び直す",
    "p_intro": "上から順に進めます。済んだ所は、やり直しても安全です。",
    "p1": "1. サイトを作る", "p1_btn": "サイトを作る",
    "p1_help": "投稿を入れるフォルダーを、この PC に作ります。公開の名前は、サイトのアドレス(https://公開の名前.pages.dev)になります。",
    "f_site_title": "サイトのタイトル", "f_site_folder": "サイトのフォルダー", "f_writer": "ユーザーの名前",
    "f_project": "公開の名前(英小文字・数字・「-」。例: hanako-blog)",
    "p2": "2. Cloudflare につなぐ", "p2_btn": "保存して確かめる", "p2_open": "Cloudflare を開く",
    "p2_help": "Cloudflare の無料のアカウントを作り、アカウント ID と API トークンを写します。"
               "API トークンは Cloudflare の設定の「API トークン」(API tokens)で作ります。権限は「Cloudflare Pages」の「編集」(Edit)にします。"
               "お問い合わせフォームも使うときは、「D1」の「編集」(Edit)も足します。"
               "トークンはこの PC の中にだけ保存し、画面に出しません。",
    "p2_kept": "この PC には、もうトークンがあります。替えるときだけ、両方を入れます。空のまま押すと、いまのトークンを確かめます。",
    "f_account": "アカウント ID", "f_token": "API トークン",
    "p_need": "タイトル、ユーザーの名前、公開の名前を入れてください。",
    "p_bad_project": "公開の名前は、英小文字・数字・「-」だけで、58 字までにしてください。「-」は、最初と最後には使えません。",
    "p_not_empty": "このフォルダーには、もうファイルがあります。新しいフォルダーの名前を入れてください。",
    "p_made": "サイトを作りました。", "p_exists": "このサイトは、もう作ってあります。",
    "p_first": "先に、手順 1 でサイトを作ってください。",
    "p_bad_account": "アカウント ID の形が正しくありません。英数字 32 文字です。",
    "p_bad_token": "API トークンの形が正しくありません。空白を入れずに、全部を写してください。",
    "p_making": "サイトを作っています…", "p_asking": "Cloudflare に確かめています…",
    "due": "予約した日付が来た投稿があります。「公開」を押すと、サイトに載ります。",
    "p_save_personal": "保存しています…",
    "trashed_ok_personal": "ゴミ箱に移しました。一覧の上の「ゴミ箱」から戻せます。サイトからは、次に公開したときに消えます。",
    "name_help_personal": "履歴に出る名前です。この PC のこのサイトだけに記録します。",
    # the edition of the Store: the site goes into a folder, and the writer publishes it by hand
    "publish_draft_store": "この投稿は下書きです。「この内容で書き出す」を押すと、公開済みに変えて、書き出すファイルに入れます。",
    "do_publish_store": "この内容で書き出す", "p_publish_store": "書き出しています…",
    "not_a_site_store": "このフォルダーは、このアプリのサイトではありません。最初の準備を進めてください。",
    "p2_store": "2. サイトを公開する",
    "p2_help_store": "「公開」を押すと、公開するファイルをこの PC のフォルダーに書き出します。"
                     "そのフォルダーを Cloudflare の画面にドラッグすると、サイトが公開されます。Cloudflare の無料のアカウントが要ります。",
    "f_address": "サイトのアドレス(Cloudflare に出たアドレスと違うときは、直します)", "address_btn": "アドレスを変える",
    "address_ok": "アドレスを {address} にしました。もう一度「公開」を押して、書き出してください。",
    "x_title": "あとは Cloudflare の画面で公開します",
    "x_done": "書き出しました(投稿 {articles} 件、ページ {pages} 枚)。サイトは、まだ変わっていません。",
    "x_folder": "公開するフォルダー", "x_open": "フォルダーを開く", "x_open_failed": "フォルダーを開けませんでした。",
    "x_steps": "公開の手順",
    "x_1": "「Cloudflare を開く」を押して、サインインします。",
    "x_2": "初めてのときは、Pages で新しいプロジェクトを作り、ファイルをドラッグする方法を選びます。プロジェクトの名前は「{project}」にします。",
    "x_3": "2 回目からは、そのプロジェクトで「新しいデプロイ」(Create a new deployment)を選びます。",
    "x_4": "上の「公開するフォルダー」を、そのままドラッグして公開します。",
    # progress
    "no_publish": "{why}。変更をサーバーに送るときは、「戻る」を押してから、「下書きで保存」を押してください。",
    "limited_note": "あなたの役割では公開できません。公開は、ほかの人に頼んでください。",
    "limited_open": "変えられるのは、自分の下書きだけです。この投稿は、見るだけです。",
    "limited_open_page": "固定ページは変えられません。このページは、見るだけです。",
    "limited_screen": "あなたの役割(寄稿者)では、この画面を使えません。",
    "refused_title": "保存できない変更", "refused_help": "寄稿者が保存できるのは、自分の下書きだけです。次の変更は、サーバーに送れませんでした。"
                     "「この変更を取り消す」を押すと、ほかの変更を保存できます。",
    "undo_draft": "下書きに戻します。", "undo_server": "サーバーにある内容に戻します。", "undo_remove": "この PC から削除します。",
    "undo_do": "この変更を取り消す", "p_undo": "変更を取り消しています…",
    "undo_ok": "変更を取り消しました。「下書きで保存」を押すと、残りの変更をサーバーに送ります。",
    "p_save": "保存して、サーバーに送っています…", "p_publish": "公開しています…",
    "p_preview": "公開の前のページを作っています…", "p_load": "読み込んでいます…",
    "p_key": "鍵を作っています…", "p_check": "サーバーにつないでいます…",
    "p_server": "サーバーにサイトを作っています…", "p_clone": "この PC に写しています…",
    "p_resolve": "選んだ文で保存しています…", "p_history": "履歴を読んでいます…",
    "p_create": "投稿を作っています…", "p_image": "画像を入れています…",
    # pictures
    "add_image": "画像を入れる", "image_pick_title": "入れる画像を選んでください",
    "image_done": "画像を入れました({name})。カーソルがあった段落の後ろに入っています。",
    "image_resized": "大きい画像なので、長い辺を {n} ピクセルに小さくしました。",
    "image_cancel": "画像は選ばれませんでした。",
    "e_prefix": "うまくいきませんでした: ",
    "not_a_site": "このフォルダーは、サイトの写しではありません。最初の準備を進めてください。",
}


from . import _formapp as formapp  # noqa: E402  (they use the names of this module when a screen opens)
from . import _memberapp as memberapp  # noqa: E402
from . import _chatapp as chatapp  # noqa: E402
from . import _simpleapp as simpleapp  # noqa: E402
from . import _shopapp as shopapp  # noqa: E402
from . import _blockapp as blockapp  # noqa: E402
from . import _pluginapp as pluginapp  # noqa: E402
from . import _updateapp as updateapp  # noqa: E402
T.update(formapp.T)
T.update(pluginapp.T)
T.update(memberapp.T)
T.update(chatapp.T)
T.update(simpleapp.T)
T.update(shopapp.T)
T.update(blockapp.T)
T.update(updateapp.T)


def t(key: str, **kw) -> str:
    s = T.get(key + "_store", T[key]) if edition.store() else T[key]
    return s.format(**kw) if kw else s


# ---------------------------------------------------------------- the list


def all_categories(articles: list) -> list:
    """The categories used by the articles, in the order they first appear."""
    seen: list = []
    for a in articles:
        for c in a.categories:
            if c not in seen:
                seen.append(c)
    return seen


def filter_articles(articles: list, category: str | None = None, only_changed: bool = False,
                    query: str = "", status: str = "", month: str = "") -> list:
    """The articles to show: those of one category (None or "" shows all), only the ones that
    are not saved yet, whose title contains `query`, of one status (see `post_status`;
    "changed" is the same as `only_changed`) and of one month ("2026-12")."""
    out = []
    q = query.strip().lower()
    for a in articles:
        if category and category not in a.categories:
            continue
        if (only_changed or status == "changed") and not a.changed:
            continue
        if status and status != "changed" and post_status(a) != status:
            continue
        if month and (a.date is None or f"{a.date:%Y-%m}" != month):
            continue
        if q and q not in a.title.lower():
            continue
        out.append(a)
    return out


def post_status(a) -> str:
    """The status of an article, as WordPress names it: "draft", "future" (scheduled) or
    "publish"."""
    return "draft" if a.draft else "future" if getattr(a, "scheduled", False) else "publish"


def list_views(articles: list, trashed: int) -> list:
    """The links above the list: [(key, count)]. As in WordPress, "all" is always there and the
    others only when they have something. "changed" (not saved yet) is ours."""
    counts = {k: 0 for k in ("publish", "future", "draft", "changed")}
    for a in articles:
        counts[post_status(a)] += 1
        counts["changed"] += bool(a.changed)
    counts["trash"] = trashed
    return [("all", len(articles))] + [(k, n) for k, n in counts.items() if n]


def list_months(articles: list) -> list:
    """The months that have an article, the newest first: ["2026-12", ...]."""
    return sorted({f"{a.date:%Y-%m}" for a in articles if a.date}, reverse=True)


def language_name(code: str) -> str:
    """How the actions of the list call a language."""
    names = {"ja": "日本語", "en": "英語", "zh": "中国語", "ko": "韓国語", "fr": "フランス語", "de": "ドイツ語", "es": "スペイン語",
             "pt": "ポルトガル語", "it": "イタリア語", "vi": "ベトナム語", "th": "タイ語", "id": "インドネシア語"}
    return names.get(code.lower()) or names.get(code.split("-")[0].lower(), "") + f"({code})"


def sort_articles(articles: list, key: str, descending: bool) -> list:
    """The articles in the order of the "title" or the "date" (one without a date is the oldest)."""
    if key == "title":
        return sorted(articles, key=lambda a: (a.title.lower(), a.path), reverse=descending)
    return sorted(articles, key=lambda a: (a.date or _dt.datetime.min, a.path), reverse=descending)


PER_PAGE = 20       # the number of WordPress


def list_page(items: list, page: int) -> tuple:
    """One page of the list: (its items, the number of the page from 1, the number of pages)."""
    pages = max(1, -(-len(items) // PER_PAGE))
    page = min(max(1, page), pages)
    return items[(page - 1) * PER_PAGE:page * PER_PAGE], page, pages


_COLUMNS = {"author": 100, "categories": 120, "tags": 110, "comments": 70, "date": 140}
_TITLE_MIN = 290        # the actions of a row are on one line under the title


def list_columns(width: float, pages: bool = False) -> list:
    """The columns after the title that fit in `width`, in the order of WordPress. The title takes
    the rest and at least 290. In a narrow window the tags go first, then the comments, the
    author and the categories. Fixed pages have no categories and tags."""
    names = [n for n in _COLUMNS if not (pages and n in ("categories", "tags"))]
    for n in ("tags", "comments", "author", "categories"):
        if 32 + _TITLE_MIN + sum(_COLUMNS[x] + 8 for x in names) <= width:
            break
        if n in names:
            names.remove(n)
    return names


# The menu at the left, in the order of WordPress: (section, icon, [(screen, label)]). What
# the edition of the Store does not have is not shown.
MENU = [
    ("dashboard", "DASHBOARD", [("dashboard", "m_home"), ("updates", "m_updates")]),
    ("posts", "PUSH_PIN", [("posts", "m_all_posts"), ("new_post", "m_add_post"),
                           ("categories", "m_categories"), ("tags", "m_tags")]),
    ("media", "PERM_MEDIA", [("library", "m_library")]),
    ("pages", "DESCRIPTION", [("pages", "m_all_pages"), ("new_page", "m_add_page")]),
    ("comments", "MODE_COMMENT", [("comments", "m_comments")]),
    ("contact", "MAIL", [("forms", "m_forms"), ("new_form", "menu_new_form"), ("inquiries", "m_inquiries")]),
    ("products", "INVENTORY_2", [("products", "m_all_products"), ("new_product", "m_add_product")]),
    ("orders", "RECEIPT_LONG", [("orders", "m_orders")]),
    ("appearance", "BRUSH", [("themes", "m_themes"), ("menus", "m_menus")]),
    ("plugins", "EXTENSION", [("plugins", "m_installed")]),
    ("users", "PERSON", [("profile", "m_profile"), ("members", "m_members")]),
    ("tools", "BUILD", [("history", "m_history")]),
    ("settings", "SETTINGS", [("setup", "m_setup")]),
]


# The screens for a writer who may change only their own drafts, as WordPress shows them to a contributor
LIMITED_SCREENS = ("dashboard", "updates", "posts", "new_post", "profile", "history", "setup")


SHOP_SECTIONS = ("products", "orders")


def menu_for(limited: bool, shop: bool = False) -> list:
    """The menu, without the screens that the writer's role may not use. `shop`: the plugin ショップ is on."""
    menu = [m for m in MENU if shop or m[0] not in SHOP_SECTIONS]
    if edition.store():
        menu = [(sec, icon, [x for x in subs if x[0] not in edition.NO_SCREENS])
                for sec, icon, subs in menu if sec not in edition.NO_SECTIONS]
    if not limited:
        return menu
    kept = [(sec, icon, [x for x in subs if x[0] in LIMITED_SCREENS]) for sec, icon, subs in menu]
    return [m for m in kept if m[2]]


def menu_section(screen: str) -> str:
    """The section of the menu that a screen belongs to ("" for a screen outside of the menu)."""
    return next((sec for sec, _icon, subs in MENU if any(k == screen for k, _l in subs)), "")


def theme_faults(r) -> list:
    """The faults of a `DesignReport` as [(what, where)], for the screen of the preview."""
    out = [(t("fault_missing"), m) for m in r.missing] + [(t("fault_mark"), m) for m in r.unknown_marks]
    out += [(t("fault_repeat"), ja(m)) for m in r.bad_repeats]
    out += [(t("fault_link"), f"{f}: {link}") for f, link in r.broken_links]
    out += [(t("fault_net"), f"{f}: {link}") for f, link in r.external]
    return out + [(t("fault_other"), ja(w)) for w in r.warnings]


def menu_error(items: list) -> str:
    """Why the menu cannot be saved, in words, or ""."""
    for i, what in menus.problems(items):
        name = items[i].get("label") or items[i].get("link") or ""
        return t("err_menu_" + what, name=name) if what in ("link", "twice") else t("err_menu_" + what)
    return ""


def menu_kind(link: str) -> str:
    """The words at the right of an item, as in WordPress: what the item leads to."""
    if _site._is_external(link) or link.startswith(("/", "#")):
        return t("menu_custom")
    return t("menu_cats") if link.startswith("category/") else t("panel_page")


@dataclass
class Dashboard:
    """What the dashboard shows, with the numbers of WordPress (wp-admin/includes/dashboard.php)."""
    posts: int = 0
    pages: int = 0
    comments: int = 0
    soon: list = field(default_factory=list)       # the next 5 scheduled posts, the first to come first
    recent: list = field(default_factory=list)     # the last 5 published posts
    comments_new: list = field(default_factory=list)    # the last 5 comments: (article, comment)
    drafts: list = field(default_factory=list)     # the last 3 drafts of the writer
    more_drafts: bool = False                      # there are more than those


def dashboard(articles: list, found: list = (), writer: str = "") -> Dashboard:
    """The dashboard of a site. `articles` is the result of `list_articles` and `found` the
    approved comments as (article, comment). A draft without an author counts as the writer's."""
    posts = sorted((a for a in articles if a.kind == "article"), key=lambda a: (a.date, a.path), reverse=True)
    of = {k: [a for a in posts if post_status(a) == k] for k in ("publish", "future", "draft")}
    mine = [a for a in of["draft"] if not writer or a.author in ("", writer)]
    news = sorted(found, key=lambda x: (str(_site._parse_date(x[1]["date"]) or ""), x[1]["id"]), reverse=True)
    return Dashboard(posts=len(of["publish"]),
                     pages=sum(a.kind == "page" and post_status(a) == "publish" for a in articles),
                     comments=len(found), soon=of["future"][::-1][:5], recent=of["publish"][:5],
                     comments_new=news[:5], drafts=mine[:3], more_drafts=len(mine) > 3)


def day_text(d, now: _dt.datetime) -> str:
    """A date as the dashboard of WordPress writes it: 今日, 明日, without the year in this year;
    the time if the article has one."""
    if d is None:
        return ""
    days = (d.date() - now.date()).days
    text = t("today") if days == 0 else t("tomorrow") if days == 1 else \
        t("day" if d.year == now.year else "day_year", y=d.year, m=d.month, d=d.day)
    return f"{text} {d:%H:%M}" if d.hour or d.minute else text


def comment_state(item: dict) -> str:
    """The words for the state of a comment of `review_comments`."""
    if not item["decided"] and item["state"] in ("approved", "trash"):
        return t("proposed_" + item["state"])
    text = t("st_" + item["state"])
    return f"{text}: {item['reason']}" if item["reason"] else text


def state_marks(a) -> str:
    """The marks of one row: draft, not saved (new, edited, deleted)."""
    marks = []
    if a.draft:
        marks.append(t("mark_draft"))
    if getattr(a, "scheduled", False):
        marks.append(t("mark_scheduled"))
    if getattr(a, "members", False):
        marks.append(t("mark_members"))
    if a.changed:
        marks.append({"new": t("mark_new"), "deleted": t("mark_deleted")}.get(a.state, t("mark_changed")))
    return " ".join(marks)


def date_text(d) -> str:
    return d.strftime("%Y-%m-%d") if d else ""


def date_input(d) -> str:
    """A date as it is shown in a field: with the time, if the article has one."""
    return d.strftime("%Y-%m-%d %H:%M") if d and (d.hour or d.minute) else date_text(d)


def panel_state(status: str, date: str, now: _dt.datetime, page: bool = False) -> str:
    """What the fields of the panel make of the article: "draft", "future", "publish", or ""
    for a date that cannot be read. `now` is the local time of the site."""
    if status == "draft":
        return "draft"
    if page:
        return "publish"
    d = _site._parse_date((date or "").strip())
    if d is None:
        return ""
    return "future" if _site.is_scheduled(d, now) else "publish"


# ---------------------------------------------------------------- the new-article form


@dataclass
class NewArticle:
    ok: bool = False
    title: str = ""
    categories: list = field(default_factory=list)
    date: _dt.datetime | None = None
    errors: dict = field(default_factory=dict)     # field name -> message


@dataclass
class QuickChanges:
    values: dict = field(default_factory=dict)      # the arguments of `set_article_meta`
    errors: dict = field(default_factory=dict)      # field -> words


def quick_changes(a, title: str, categories, tags, date: str, status: str, page: bool = False,
                  members: bool | None = None, summary: str | None = None, image: str | None = None) -> QuickChanges:
    """What quick edit and the panel of the editor change: only the fields that differ from the
    article. `categories` and `tags` are a list, or text with "," between the names. A fixed page
    has the title and the status only."""
    out = QuickChanges()
    title = " ".join((title or "").split())
    if not title:
        out.errors["title"] = t("err_title")
    elif title != " ".join(a.title.split()):
        out.values["title"] = title
    if (status == "draft") != bool(a.draft):
        out.values["draft"] = status == "draft"
    if members is not None and members != a.members:
        out.values["members"] = members
    if summary is not None and " ".join(summary.split()) != a.summary:
        out.values["summary"] = summary
    if image is not None and image != a.image:
        out.values["image"] = image
    if page:
        return out
    date = (date or "").strip()
    if _site._parse_date(date) is None:
        out.errors["date"] = t("err_date")
    elif date != date_input(a.date):
        out.values["date"] = date
    for key, typed, now in (("categories", categories, a.categories), ("tags", tags, a.tags)):
        if isinstance(typed, list):
            new, old = typed, list(now)
        else:       # a name with a comma in it is not a change
            new, old = split_categories(typed), split_categories(", ".join(now))
        if new != old:
            out.values[key] = new
    return out


def split_categories(text: str) -> list:
    """Categories typed with "," or "、" between them, without blanks and repeats."""
    out: list = []
    for c in re.split(r"[,、]", text or ""):
        c = " ".join(c.split())
        if c and c not in out:
            out.append(c)
    return out


def validate_new_article(title: str, typed: str = "", picked: list | None = None,
                         date: str = "", today: _dt.date | None = None) -> NewArticle:
    """Checks the new-article form. The categories are the picked ones and the typed ones. An
    empty date is today."""
    r = NewArticle()
    r.title = " ".join((title or "").split())
    if not r.title:
        r.errors["title"] = t("err_title")
    for c in list(picked or []) + split_categories(typed):
        c = " ".join(str(c).split())
        if c and c not in r.categories:
            r.categories.append(c)
    if (date or "").strip():
        r.date = _site._parse_date(date.strip())
        if r.date is None:
            r.errors["date"] = t("err_date")
    else:
        d = today or _dt.date.today()
        r.date = _dt.datetime(d.year, d.month, d.day)
    r.ok = not r.errors
    return r


# ---------------------------------------------------------------- conflicts


def _blocks(merged: str) -> list:
    """The merged text as a list of ("text", lines) and ("hunk", ours, theirs)."""
    out: list = []
    cur = None
    side = None
    plain: list = []
    for line in merged.split("\n"):
        if line.startswith("<<<<<<< ") and cur is None:
            out.append(("text", plain))
            plain = []
            cur, side = ([], []), 0
        elif line.startswith("=======") and cur is not None and side == 0:
            side = 1
        elif line.startswith(">>>>>>> ") and cur is not None:
            out.append(("hunk", cur[0], cur[1]))
            cur = None
        elif cur is not None:
            cur[side].append(line)
        else:
            plain.append(line)
    out.append(("text", plain))
    return out


def compose_conflict(merged: str, picks: list) -> str:
    """The text of a file when each disputed place has a choice: `picks[i]` is "ours",
    "theirs" or "both" for the i-th place. The lines that did not clash stay as merged."""
    lines: list = []
    i = 0
    for b in _blocks(merged):
        if b[0] == "text":
            lines += b[1]
        else:
            p = picks[i]
            i += 1
            lines += b[1] if p == "ours" else b[2] if p == "theirs" else b[1] + b[2]
    return "\n".join(lines)


def conflict_choice(c, picks: list):
    """What `resolve_conflicts` takes for one conflicting file, from the writer's picks.

    Each place of the file has one pick. If all picks are the same, the short form is used
    ("ours", "theirs" or "both"). If they differ, the text is composed here and given as
    {"text": ...}. A file without places (deleted on one side, a picture) has one pick for the
    whole file."""
    if not c.hunks:
        return picks[0]
    if len(picks) != len(c.hunks) or any(p not in ("ours", "theirs", "both") for p in picks):
        raise ValueError("every place needs a choice")
    if len(set(picks)) == 1:
        return picks[0]
    return {"text": compose_conflict(c.merged, picks)}


def conflict_choices(conflicts: list, picks: dict) -> dict:
    """The `choices` argument of `resolve_conflicts`: path -> choice. `picks[path]` is the list
    of the picks of that file; a file with a missing pick raises ValueError."""
    out = {}
    for c in conflicts:
        p = picks.get(c.path)
        if not p or any(x is None for x in p):
            raise ValueError(t("choose_all"))
        out[c.path] = conflict_choice(c, list(p))
    return out


def source_format(path: str) -> str:
    """"md" or "adoc" for a file that is shown as a document in the conflict screen, else ""."""
    low = (path or "").lower()
    return "md" if low.endswith(".md") else "adoc" if low.endswith(".adoc") else ""


def hunk_in_front_matter(merged: str, index: int) -> bool:
    """True if the `index`-th disputed place of a Markdown file lies in its front matter (the
    lines between the two `---` at the top), which is shown as it is written."""
    lines = merged.split("\n")
    if not lines or lines[0].rstrip() != "---":
        return False
    seen = -1
    inside = False
    for line in lines[1:]:
        if line.startswith("<<<<<<< "):
            seen += 1
            inside = True
            if seen == index:
                return True
        elif line.startswith(">>>>>>> "):
            inside = False
        elif not inside and line.rstrip() in ("---", "..."):
            return False
    return False


def rendered_markdown(text: str, fmt: str) -> str:
    """A piece of an article as Markdown, for the Markdown control. A Markdown piece is as it
    is. An AsciiDoc piece goes through the engine (AsciiDoc to docx to Markdown), so that bold,
    links and lists show as they will on the page. If the engine cannot read it, the text is
    returned as it is."""
    if fmt != "adoc" or not text.strip():
        return text
    import tempfile
    d = tempfile.mkdtemp(prefix="ow-conflict-")
    try:
        from officework import Document
        src = os.path.join(d, "a.adoc")
        with open(src, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text if text.endswith("\n") else text + "\n")
        Document(src).save(os.path.join(d, "a.docx"))
        Document(os.path.join(d, "a.docx")).save(os.path.join(d, "a.md"))
        with open(os.path.join(d, "a.md"), encoding="utf-8") as fh:
            return fh.read().strip("\n")
    except Exception:
        return text
    finally:
        shutil.rmtree(d, ignore_errors=True)


def image_adoc(r: dict) -> str:
    """The piece of AsciiDoc that puts the picture of `add_image` into the open document (the
    document turns it into its own picture block, whatever the article's format is)."""
    return f"image::{r['link']}[{r['alt']}]\n"


def pick_slots(c) -> int:
    """How many choices a conflicting file needs."""
    return len(c.hunks) if c.hunks else 1


def pick_options(c) -> list:
    """The choices that make sense for the file: both is offered for text only."""
    if c.hunks or (not c.binary and c.ours is not None and c.theirs is not None):
        return ["ours", "theirs", "both"]
    return ["ours", "theirs"]


# ---------------------------------------------------------------- results in plain words


def explain_check(c: dict) -> str:
    """What a login test (`setup_check`) means, for the writer."""
    k = c.get("kind", "")
    detail = ja((c.get("detail") or "").strip())
    return {
        "ok": "サーバーにつながりました。",
        "key_not_registered": "サーバーが、この PC の鍵を受け付けませんでした。サーバーの管理者に、上の公開鍵を登録してもらってください。"
                              "登録が済んだら、もう一度「接続を確かめる」を押します。",
        "writer_not_listed": "この鍵のユーザーが、サーバーのユーザーの一覧にありません。サーバーの管理者に、上の手順で登録してもらってください。"
                             "登録が済んだら、もう一度「接続を確かめる」を押します。",
        "host_key": "このサーバーには、この PC から初めてつなぎます。サーバーの鍵の指紋を管理者に確かめてから、"
                    "「新しいサーバーの鍵を受け入れる」を押してください。",
        "unreachable": "サーバーにつながりません。アドレスと、ネットワークの接続を確かめてください。",
        "no_git": "サーバーに git が入っていません。サーバーの管理者に、git を入れてもらってください。",
    }.get(k, "つながりませんでした。" + (f" ({detail})" if detail else ""))


def explain_cloudflare(c: dict) -> str:
    """What `check_cloudflare` found, for the writer."""
    k = c.get("kind", "")
    detail = ja((c.get("detail") or "").strip())
    if k == "ok":
        return "Cloudflare につながりました。" + (
            "この公開の名前は、もう使っています。公開すると、そこにある内容が、このサイトに替わります。" if c.get("exists") else "")
    return {
        "no_token": "アカウント ID と API トークンを入れてください。",
        "refused": "Cloudflare が、このトークンを受け付けませんでした。アカウント ID と、トークンの権限"
                   "(「Cloudflare Pages」の「編集」)を確かめてください。",
        "unreachable": "Cloudflare につながりません。ネットワークの接続を確かめてください。トークンは保存しました。",
        "no_module": "Cloudflare に公開する部品(cf-publish)が入っていません。",
    }.get(k, "確かめられませんでした。") + (f" ({detail})" if detail else "")


def explain_save(r) -> str:
    """One sentence for the result of a save (`SaveResult`)."""
    s = r.status
    if s == "saved":
        if r.personal:
            return "保存しました。サイトには、公開したときに載ります。"
        if r.pushed:
            return "保存して、サーバーに送りました。"
        return "保存しました。このサイトにはサーバーの設定がないので、この PC だけに記録しています。"
    if s == "nothing":
        return "変わった所がないので、保存しませんでした。"
    if s == "offline":
        return "サーバーにつながりません。この PC には保存しました。つながるときに、もう一度保存すると送れます。"
    if s == "needs_name":
        return "ユーザーの名前が決まっていません。"
    if s == "refused":
        return "サーバーが、送った変更を断りました。この PC には保存しました。" + (f" {ja(r.error)}" if r.error else "")
    if s == "conflict":
        return "同じ所が直されています。どちらの文を残すか選んでください。"
    return "保存できませんでした。" + (f" ({ja(r.error)})" if r.error else "")


def explain_publish(r) -> str:
    """One sentence for the result of `publish`."""
    if r.status == "published":
        where = "Cloudflare Pages" if r.target == "cloudflare" else "サーバー"
        s = f"公開しました({where}に投稿 {r.articles} 件、ページ {r.pages} 枚)。"
        s += f" {r.url}" if r.url else ""
        # a form that nobody receives is worse than no form: said here, not only in the preview
        return s + "".join(" " + w + "。" for w in r.warnings if "officepress receive" in w)
    if r.status == "failed":
        if r.personal:
            if r.token_present is False:
                return "この PC に Cloudflare のトークンがありません。「最初の準備」で、Cloudflare につないでください。"
            return "公開できませんでした。変更は、この PC に保存してあります。" + (f" ({ja(r.error)})" if r.error else "")
        return "サーバーで公開できませんでした。" + (f" ({ja(r.error)})" if r.error else "")
    if r.status == "refused" and (r.save is None or r.save.status != "refused"):
        return ja(r.error) + "。変更は、サーバーに送ってあります。"
    if r.save is not None:
        return explain_save(r.save)
    return ja(r.message or r.error or "公開できませんでした。")


def history_rows(entries: list) -> list:
    """The rows of the history screen: (date, who, message, files). A save of many files names the
    first three and the number of the others."""
    rows = []
    for e in entries:
        d = e.get("date", "")
        files = list(e.get("files", []))
        names = ", ".join(files[:3]) + (t("more_files", n=len(files) - 3) if len(files) > 3 else "")
        rows.append((d[:16].replace("T", " "), e.get("author", ""), ja(e.get("message", "")), names))
    return rows


def page_text(html_text: str, limit: int = 4000) -> str:
    """The words of a built page, for a quick look in the window."""
    m = re.search(r"<body[^>]*>(.*)</body>", html_text, re.S | re.I)
    body = m.group(1) if m else html_text
    body = re.sub(r"<(script|style)[^>]*>.*?</\1>", "", body, flags=re.S | re.I)
    body = re.sub(r"</(p|div|h[1-6]|li|tr|section|article|header|footer|nav)>|<br\s*/?>", "\n", body, flags=re.I)
    body = re.sub(r"</(a|span|time|td|th)>", " ", body, flags=re.I)
    body = re.sub(r"<[^>]+>", "", body)
    lines = [" ".join(l.split()) for l in html.unescape(body).split("\n")]
    text = "\n".join(l for l in lines if l)
    return text if len(text) <= limit else text[:limit] + "…"


def is_site_clone(folder: str) -> bool:
    """True if the folder is a copy of a site repository: a git repository with a server set
    and a site settings file (サイト.toml)."""
    f = os.path.abspath(os.path.expanduser(folder or ""))
    if not os.path.isdir(os.path.join(f, ".git")) or _site.settings_path(f) is None:
        return False
    try:
        return ops._origin(f) is not None
    except SiteError:
        return False


def is_personal_site(folder: str) -> bool:
    """True if the folder is the site of one person: a git repository with `使い方 = "個人"`."""
    f = os.path.abspath(os.path.expanduser(folder or ""))
    return (os.path.isdir(os.path.join(f, ".git")) and _site.settings_path(f) is not None
            and ops.is_personal(f))


def is_site(folder: str) -> bool:
    """True if the app can open the folder: a copy of a team's site (not in the edition of the Store), or a
    site of one person."""
    return is_personal_site(folder) or (not edition.store() and is_site_clone(folder))


def copy_text(text: str) -> bool:
    """Puts `text` on the clipboard with the tool of the system. False if there is none."""
    if sys.platform == "darwin":
        tools = [["pbcopy"]]
    elif sys.platform == "win32":
        tools = [["clip"]]
    else:
        tools = [["wl-copy"], ["xclip", "-selection", "clipboard"], ["xsel", "--clipboard", "--input"]]
    data = text.encode("utf-16-le" if sys.platform == "win32" else "utf-8")
    for cmd in tools:
        if shutil.which(cmd[0]):
            try:
                cp = subprocess.run(cmd, input=data, capture_output=True, timeout=10, **_site.NO_CONSOLE)
            except (OSError, subprocess.TimeoutExpired):
                continue
            if cp.returncode == 0:
                return True
    return False


def open_folder(folder: str):
    """Shows the folder in the file manager of the system."""
    if sys.platform == "win32":
        os.startfile(folder)
    else:
        subprocess.Popen(["open" if sys.platform == "darwin" else "xdg-open", folder],
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def default_folder() -> str:
    return os.path.join(os.path.expanduser("~"), "サイト")


def _state_file() -> str:
    """The file that keeps the folder of the site used last (one line)."""
    if sys.platform == "win32":
        base = os.environ.get("APPDATA") or os.path.expanduser("~")
    else:
        base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "officepress", "last-folder")


def remember_folder(folder: str):
    """Keeps the folder for the next start without a folder (the icon of the menu)."""
    p = _state_file()
    try:
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8", newline="\n") as f:
            f.write(os.path.abspath(folder) + "\n")
    except OSError:
        pass    # only the next start is less convenient


def start_folder() -> str | None:
    """The site to open when no folder is given: the current folder, the folder used last, or
    the default folder, whichever is a site first. None: start with the first setup."""
    try:
        with open(_state_file(), encoding="utf-8") as f:
            last = f.read().strip()
    except (OSError, ValueError):
        last = ""
    for folder in (os.getcwd(), last, default_folder()):
        if folder and is_site(folder):
            return folder
    return None


NO_WINDOW = ("aiseed office が、この PC に入っていません。" + edition.NAME + " の画面は、aiseed office のウィンドウで動きます。\n\n"
             "%sは、次のページからダウンロードして入れてください。\n"
             "https://github.com/aiseed-dev/office/releases")


def no_window(platform: str = sys.platform) -> str:
    """What to say when aiseed office is not installed, with the command of this system."""
    if platform == "darwin":
        how = ("ターミナルで次のコマンドを動かすと入ります。\n"
               "brew install --cask aiseed-dev/tap/aiseed-office\n\nHomebrew を使わないとき")
    elif platform == "linux":
        how = ("Debian と Ubuntu では、ターミナルで次のコマンドを動かすと入ります。\n"
               "sudo apt install aiseed-office\n\nそのほかの PC で")
    else:
        how = "aiseed office "
    return NO_WINDOW % how


def show_problem(text: str):
    """Says why the app cannot start. Started from an icon there is no terminal, so a dialog of
    the desktop is tried too."""
    print(text, file=sys.stderr)
    if sys.stderr is not None and sys.stderr.isatty():
        return
    if sys.platform == "darwin":
        # the text goes in as an argument, so nothing in it is read as a script
        subprocess.run(["osascript", "-e", "on run argv", "-e",
                        f'display dialog (item 1 of argv) with title "{edition.NAME}" '
                        'buttons {"OK"} default button 1 with icon stop',
                        "-e", "end run", text], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return
    if sys.platform == "win32":
        import ctypes
        ctypes.windll.user32.MessageBoxW(None, text, edition.NAME, 0x10 | 0x10000)     # an error, in front
        return
    if sys.platform != "linux":
        return
    for cmd in (["zenity", "--error", "--no-markup", "--title=" + edition.NAME, "--width=420", "--text=" + text],
                ["kdialog", "--title", edition.NAME, "--error", text],
                ["notify-send", "--app-name=" + edition.NAME, edition.NAME, text]):
        if shutil.which(cmd[0]) and subprocess.run(cmd, stdout=subprocess.DEVNULL,
                                                   stderr=subprocess.DEVNULL).returncode in (0, 1):
            return


def flow(widths: list, limit: float, gap: float) -> list:
    """Puts things of these widths on lines of at most `limit`: a list of lists of indexes. The
    window of aiseed office does not break a `Row` into lines (`wrap`), so the app does it."""
    lines: list = []
    used = 0.0
    for i, w in enumerate(widths):
        if lines and used + gap + w <= limit:
            lines[-1].append(i)
            used += gap + w
        else:
            lines.append([i])
            used = w
    return lines


def button_width(label: str) -> float:
    """About how wide a button is: 14 for a full-width letter, 9 for the others, and its sides."""
    return 48 + sum(14 if unicodedata.east_asian_width(c) in "WFA" else 9 for c in label)


def text_width(text: str, size: float) -> float:
    """About how wide a line of text is: a full-width letter is as wide as the size."""
    return sum(size if unicodedata.east_asian_width(c) in "WFA" else size * 0.62 for c in text)


def short_label(text: str, most: int = 12) -> str:
    return text if len(text) <= most else text[:most - 1] + "…"


# ---------------------------------------------------------------- the Flet program

cv = None   # flet.canvas, imported by `run_app`
ft = None   # the flet module, imported by `run_app`

# The colours of the default colour scheme of the management screens of WordPress
# (wp-admin/css/admin-menu.css, list-tables.css, common.css)
MENU_BG, MENU_INK, SUB_BG, SUB_INK, MENU_NOW = "#1d2327", "#f0f0f1", "#2c3338", "#c3c4c7", "#2271b1"
PAGE_BG, PAGE_INK, LINE, STRIPE, LINK, TRASH_INK, QUIET = \
    "#f0f0f1", "#1d2327", "#c3c4c7", "#f6f7f7", "#2271b1", "#b32d2e", "#646970"
MENU_WIDTH, MENU_FOLDED = 160, 36
DASH_WIDE = 620         # from this width the dashboard and the menus have two columns
INQ_WIDE = 700          # from this width the messages show where they came from, and the date
THEME_WIDTH = 290       # a card of a theme; its picture is 4:3, as `screenshot.png` of WordPress
ADD_WIDTH = 270         # メニュー項目を追加
PANEL_WIDTH = 280       # the settings beside the document, as in the block editor of WordPress


class SiteApp(formapp.FormScreens, pluginapp.PluginScreens, memberapp.MemberScreens, chatapp.ChatScreens,
              simpleapp.SimpleScreens, shopapp.ShopScreens, blockapp.BlockScreens, updateapp.UpdateScreens):
    """The screens. One page; the body is replaced when the screen changes."""

    def __init__(self, page, folder: str | None):
        self.page = page
        self.folder = os.path.abspath(os.path.expanduser(folder)) if folder else None
        self.server = ""
        self.key = None             # the result of setup_key
        self.accepted = False       # the new host key was accepted
        self.check = None
        self.steps_done: dict = {}
        self.msgs = {}
        self.articles: list = []
        self.paths: list = []              # all pages of the site, and its other languages (`load_list`)
        self.languages: dict = {}
        self.screen = ""                   # the screen of the menu that is open
        self.folded = False                # the menu shows its icons only
        self.menu_width = 0                # how much of the window the menu takes now
        self.pages = False                 # the list shows the fixed pages, not the posts
        self.limited = False               # the writer may change only their own drafts (寄稿者)
        self.fixed: set = set()            # the rows of the list that this writer may not change
        self.reset_filter()
        self.current: str | None = None    # the article in the editor (path under the folder)
        self.article = None                # the same as an `Article`: what is written in the file
        self.panel_open = None             # the panel of the editor: None until the button is used
        self.doc = None
        self.holder = None
        self.fields: dict = {}
        self.dirty = False
        self.pending = None                # what to do after the name or a conflict
        self.conflicts: list = []
        self.preview_out = None
        self.sample_out = None             # the sample site of the preview of a theme
        self.menu_dirty = False            # メニュー has changes that are not in サイト.toml
        self.menu_warned = False
        self.init_forms()
        self.init_plugins()
        self.init_members()
        self.init_chat()
        self.init_simple()
        self.init_shop()
        self.picker = None                 # the file dialog (a FilePicker service)
        self.sides: list = []
        self.queue = ""                    # the file of received comments
        # the choice of the first setup: "personal" | "team"
        self.mode = "personal" if edition.store() else ""
        self.personal_values: dict = {}    # what was typed in the setup of a personal site
        self.cloudflare_msg = ("", None)
        self.cloudflare_ok = False

    # -- the frame ----------------------------------------------------------

    async def start(self):
        p = self.page
        p.title = t("title")
        # The colours of the screens are those of a light screen. In the dark mode of the system the
        # texts without a colour of their own would be light on light
        p.theme_mode = ft.ThemeMode.LIGHT
        p.padding = 0
        p.spacing = 0
        self.status = ft.Text("", size=13, visible=False)
        self.error = ft.Text("", size=13, color=ft.Colors.RED_700, selectable=True, visible=False)
        self.body = ft.Column(expand=True, spacing=8, scroll=ft.ScrollMode.AUTO)
        self.nav = ft.Column(spacing=6)
        self.flows: dict = {}              # the columns of `fill_lines`
        p.on_resize = self.on_resize
        self.head = ft.Text(t("title"), size=20, weight=ft.FontWeight.W_600, color=PAGE_INK)
        self.head_buttons = ft.Row([], spacing=6)
        self.title_row = ft.Row([self.head, self.head_buttons], spacing=12)
        self.links = ft.Row([], spacing=16, visible=False)     # the screens of the section, when the menu is folded
        self.bar = ft.Container(height=34, bgcolor=MENU_BG, padding=ft.Padding(left=10, right=10, top=4, bottom=0),
                                visible=False)
        self.menu = ft.Container(width=MENU_WIDTH, bgcolor=MENU_BG, visible=False)
        main = ft.Container(expand=True, padding=12, bgcolor=PAGE_BG, content=ft.Column(
            [self.title_row, self.links, self.nav, self.status, self.error, self.body],
            spacing=6, expand=True))
        p.add(ft.Column([self.bar, ft.Row([self.menu, main], spacing=0, expand=True,
                                          vertical_alignment=ft.CrossAxisAlignment.STRETCH)],
                        spacing=0, expand=True))
        if self.folder and is_site(self.folder):
            await self.go_dashboard()       # as after the login of WordPress
        else:
            if self.folder and os.path.isdir(self.folder) and os.listdir(self.folder):
                self.error.value = t("not_a_site")
            self.show_setup()

    def btn(self, label, on_click, icon=None, **kw):
        return ft.Button(content=label, icon=icon, on_click=on_click, **kw)

    def set_body(self, *controls):
        # the space: the label on the frame of a field would be cut at the edge
        self.body.controls = [ft.Container(height=1)] + list(controls)
        self.page.update()

    @staticmethod
    def later(fn, *args):
        """A click handler that runs the coroutine function `fn` with `args`."""
        async def handler(_e=None):
            await fn(*args)
        return handler

    def fill_lines(self, column, controls: list, widths: list, gap: float):
        """Puts the controls into rows of `column` that fit the window, and again when the size of
        the window changes."""
        lines = flow(widths, self.room(), gap)
        column.controls = [ft.Row([controls[i] for i in line], spacing=gap) for line in lines]
        self.flows[id(column)] = (column, controls, widths, gap, lines)

    async def on_resize(self, _e=None):
        changed = False
        for column, controls, widths, gap, lines in list(self.flows.values()):
            if flow(widths, self.room(), gap) != lines:
                self.fill_lines(column, controls, widths, gap)
                changed = True
        if self.screen == "dashboard" and self.dash_wide != (self.room() >= DASH_WIDE):
            self.fill_dashboard()
            changed = True
        if self.screen == "menus" and self.menu_wide != (self.room() >= DASH_WIDE):
            self.fill_menus()
            changed = True
        if self.screen == "inquiries" and self.inq_table and self.inq_wide != (self.room() >= INQ_WIDE):
            self.fill_inquiries()
            changed = True
        if self.screen == "members" and self.mem_table and self.mem_wide != (self.room() >= INQ_WIDE):
            self.fill_members()
            changed = True
        if self.screen == "orders" and self.or_table and self.or_wide != (self.room() >= INQ_WIDE):
            self.fill_orders()
            changed = True
        if self.screen in ("posts", "pages") and list_columns(self.room() - 18, self.pages) != self.columns:
            self.fill_list()
            changed = True
        if changed:
            self.page.update()

    def room(self) -> float:
        """The width of the part beside the menu."""
        return (self.page.width or 800) - self.menu_width - 24

    # -- the menu at the left and the bar at the top, as in WordPress ---------

    def open_screen(self, screen: str, title: str, buttons: list | None = None, nav: list | None = None):
        """Starts a screen: its title, the buttons beside the title and the row under it. `screen`
        is a screen of the menu; "" is one without the menu (the editor, the first setup)."""
        self.screen = screen
        self.limited = bool(self.folder and is_site(self.folder) and ops.only_drafts(self.folder))
        self.title_row.visible = True
        self.head.value = title
        self.head_buttons.controls = [self.small_button(label, fn) for label, fn in buttons or []]
        self.fill_menu()
        self.fill_links()
        self.refresh_who()
        self.set_nav(nav or [])
        self.body.scroll = ft.ScrollMode.AUTO

    def small_button(self, label, on_click):
        """The button beside the title of a screen (`page-title-action`)."""
        return ft.Container(padding=ft.Padding(left=8, right=8, top=4, bottom=4), border_radius=3, bgcolor=STRIPE,
                            border=ft.Border.all(1, LINK), on_click=on_click,
                            content=ft.Text(label, size=13, color=LINK))

    def blue_button(self, label, on_click):
        return ft.Container(on_click=on_click, bgcolor=MENU_NOW, border_radius=3,
                            content=ft.Text(label, size=13, color="#ffffff"),
                            padding=ft.Padding(left=10, right=10, top=3, bottom=3))

    def link(self, label, on_click, color=LINK, size=13, bold=False):
        return ft.Container(on_click=on_click, content=ft.Text(
            label, size=size, color=color, weight=ft.FontWeight.W_600 if bold else None))

    def go(self, screen: str):
        fn = {"dashboard": self.go_dashboard, "updates": self.go_updates, "posts": self.go_posts, "new_post": self.show_new, "categories": self.go_categories,
              "tags": self.go_tags, "library": self.go_images, "pages": self.go_pages,
              "new_page": self.show_new_page, "comments": self.go_comments,
              "forms": self.go_forms, "new_form": self.go_new_form, "inquiries": self.go_inquiries,
              "themes": self.go_themes, "menus": self.go_menus, "plugins": self.go_plugins, "profile": self.go_profile, "members": self.go_members,
              "products": self.go_products, "new_product": self.show_new_product, "orders": self.go_orders,
              "history": self.go_history, "setup": self.go_setup}[screen]

        async def handler(_e=None):
            if self.stay_for_menu() or self.stay_for_form() or self.stay_for_plugin():
                return
            if self.limited and screen not in LIMITED_SCREENS:
                self.say("", t("limited_screen"))
                return
            self.form, self.form_dirty, self.form_delete = None, False, ""
            self.leave_plugin()
            self.selling = False            # the screens of the products say so themselves
            self.say("")
            await fn()
        return handler

    def fill_menu(self):
        shown = bool(self.screen and self.folder and is_site(self.folder))
        self.menu.visible = self.bar.visible = shown
        self.menu_width = 0
        if not shown:
            return
        self.menu_width = self.menu.width = MENU_FOLDED if self.folded else MENU_WIDTH
        here = menu_section(self.screen)
        rows = []
        for section, icon, subs in menu_for(self.limited, shopapp.shop.is_on(self.folder)):
            now = section == here
            ink = "#ffffff" if now else MENU_INK
            line = [ft.Icon(getattr(ft.Icons, icon), size=18, color=ink)]
            if not self.folded:
                line.append(ft.Text(t("m_" + section), size=14, color=ink))
            rows.append(ft.Container(height=34, bgcolor=MENU_NOW if now else MENU_BG, on_click=self.go(subs[0][0]),
                                     padding=ft.Padding(left=9, right=4, top=7, bottom=0),
                                     content=ft.Row(line, spacing=8)))
            if now and not self.folded and len(subs) > 1:
                rows.append(ft.Container(bgcolor=SUB_BG, width=MENU_WIDTH, padding=ft.Padding(left=0, right=0, top=5, bottom=5),
                                         content=ft.Column([self.sub_item(k, t(label)) for k, label in subs],
                                                           spacing=0)))
        fold = [ft.Icon(ft.Icons.ARROW_CIRCLE_RIGHT if self.folded else ft.Icons.ARROW_CIRCLE_LEFT,
                        size=18, color=SUB_INK)]
        if not self.folded:
            fold.append(ft.Text(t("m_collapse"), size=13, color=SUB_INK))
        rows.append(ft.Container(height=34, on_click=self.do_fold, content=ft.Row(fold, spacing=8),
                                 padding=ft.Padding(left=9, right=4, top=7, bottom=0)))
        self.menu.content = ft.Column(rows, spacing=0, scroll=ft.ScrollMode.AUTO)

    def sub_item(self, screen: str, label: str):
        now = screen == self.screen
        return ft.Container(height=28, padding=ft.Padding(left=12, right=4, top=4, bottom=0), on_click=self.go(screen),
                            content=ft.Text(label, size=13, color="#ffffff" if now else SUB_INK,
                                            weight=ft.FontWeight.W_600 if now else None))

    async def do_fold(self, _e=None):
        """メニューを閉じる: the icons only. The screens of the open section are then links above
        the content, since there is no menu that opens over the page."""
        self.folded = not self.folded
        self.fill_menu()
        self.fill_links()
        await self.on_resize()
        self.page.update()

    def fill_links(self):
        subs = next((subs for sec, _i, subs in menu_for(self.limited, True) if sec == menu_section(self.screen)), [])
        self.links.visible = self.folded and self.menu.visible and len(subs) > 1
        self.links.controls = [self.link(t(label), self.go(k), PAGE_INK if k == self.screen else LINK,
                                         bold=k == self.screen) for k, label in subs]

    def set_nav(self, items: list):
        self.flows.clear()      # the screen changes: the fields of the old one are gone
        self.fill_lines(self.nav, [self.btn(label, fn) for label, fn in items],
                        [button_width(label) for label, _fn in items], 6)

    def words(self, key: str) -> str:
        """The text `key`, or its form for a site without a server."""
        if key + "_personal" in T and self.folder and is_personal_site(self.folder):
            return t(key + "_personal")
        return t(key)

    def say(self, text: str = "", error: str = ""):
        self.status.value = text
        self.error.value = error
        self.status.visible = bool(text)
        self.error.visible = bool(error)
        self.page.update()

    def refresh_who(self):
        """The bar at the top: the site, the buttons for the whole site and who is writing."""
        if not self.bar.visible:
            return
        name = title = ""
        try:
            name = ops.writer(self.folder)["name"]
            title = _site.load_settings(self.folder).title
        except SiteError:
            pass

        button = self.blue_button
        self.bar.height, self.bar.bgcolor, self.bar.border = 34, MENU_BG, None
        self.bar.padding = ft.Padding(left=10, right=10, top=4, bottom=0)
        self.bar.content = ft.Row([
            ft.Icon(ft.Icons.HOME, size=18, color=SUB_INK),
            ft.Container(expand=True, content=ft.Text(title or os.path.basename(self.folder), size=13, color=MENU_INK,
                                                      no_wrap=True)),
            button(t("save_draft"), self.do_save),
            *([] if self.limited else [button(t("publish"), self.do_publish_site)]),
            ft.Text(t("hello", name=name) if name else t("no_writer"), size=13, color=MENU_INK),
            self.link(t("help"), self.do_open_manual, MENU_INK)], spacing=10)

    async def work(self, progress: str, fn, *args, **kw):
        """Runs `fn` off the screen's thread with a progress line. Returns (ok, value); an error
        of the operation is shown in plain words."""
        self.say(progress)
        try:
            value = await asyncio.to_thread(fn, *args, **kw)
        except SiteError as e:
            self.say("", t("e_prefix") + ja(e))
            return False, None
        except (OSError, ValueError) as e:
            self.say("", t("e_prefix") + ja(e))
            return False, None
        self.say("")
        return True, value

    def field(self, label, value="", **kw):
        return ft.TextField(label=label, value=value, dense=True, **kw)

    # -- first setup -------------------------------------------------------------

    def show_setup(self, _e=None):
        """The first setup: the choice of how the site is kept, then the steps of that choice. A
        folder that is a site already has made the choice."""
        if self.folder and is_site(self.folder):
            self.mode = "personal" if is_personal_site(self.folder) else "team"
        if self.mode == "personal":
            self.show_setup_personal()
        elif self.mode == "team":
            self.show_setup_team()
        else:
            self.show_mode()

    def setup_nav(self):
        ready = self.folder and is_site(self.folder)
        self.open_screen("setup", t("setup_title"), nav=None if ready or edition.store() else [(t("mode_again"), self.go_mode)])

    async def go_mode(self, _e=None):
        self.mode = ""
        self.say("")
        self.show_mode()

    def show_mode(self):
        self.open_screen("", t("setup_title"))

        def card(mode):
            async def choose(_e=None):
                self.mode = mode
                self.say("")
                self.show_setup()
            return ft.Card(width=min(760, self.room() - 8), content=ft.Container(padding=14, content=ft.Column([
                ft.Text(t("mode_" + mode), size=16, weight=ft.FontWeight.W_600),
                ft.Text(t(f"mode_{mode}_help"), size=13),
                ft.Row([self.btn(t("mode_" + mode), choose)])], spacing=8)))
        self.set_body(ft.Text(t("mode_help")), card("personal"), card("team"),
                      ft.Row([self.btn(t("open_manual"), self.do_open_manual)]))

    # -- the setup of a site of one person ------------------------------------

    def show_setup_personal(self):
        self.setup_nav()
        self.head.value = t("setup_title")
        self.refresh_who()
        made = bool(self.folder and is_personal_site(self.folder))
        v = self.personal_values
        if made:
            s = _site.load_settings(self.folder)
            v = {"title": s.title, "name": ops.writer(self.folder)["name"], "project": s.cloudflare_project,
                 "folder": self.folder}
        f = self.fields = {
            "title": self.field(t("f_site_title"), v.get("title", ""), width=520, disabled=made),
            "name": self.field(t("f_writer"), v.get("name", ""), width=320, disabled=made),
            "project": self.field(t("f_project"), v.get("project", ""), width=520, disabled=made),
            "folder": self.field(t("f_site_folder"), v.get("folder") or default_folder(), width=520, disabled=made),
            "account": self.field(t("f_account"), v.get("account", ""), width=520),
            "token": self.field(t("f_token"), "", password=True, width=520),
        }

        def card(title, done, controls):
            return ft.Card(width=min(760, self.room() - 8), content=ft.Container(padding=10, content=ft.Column([ft.Row([
                ft.Text(f"[{t('ok_mark') if done else t('todo_mark')}]", size=13, weight=ft.FontWeight.W_600,
                        color=ft.Colors.GREEN_800 if done else ft.Colors.GREY_600),
                ft.Text(title, weight=ft.FontWeight.W_600)])] + controls, spacing=6)))

        kept = not edition.store() and ops._cloudflare_present()
        step1 = [ft.Text(t("p1_help"), size=12), f["title"], f["name"], f["project"], f["folder"]]
        if not made:
            step1.append(ft.Row([self.btn(t("p1_btn"), self.do_personal_site)]))
        step2 = [ft.Text(t("p2_help"), size=12)]
        if kept:
            step2.append(ft.Text(t("p2_kept"), size=12))
        if edition.store():
            f["address"] = self.field(t("f_address"), s.url if made else "", width=520, disabled=not made)
            step2 += [f["address"], ft.Row([self.btn(t("address_btn"), self.do_address)])] if made else []
        else:
            step2 += [f["account"], f["token"],
                      ft.Row([self.btn(t("p2_btn"), self.do_cloudflare), self.btn(t("p2_open"), self.do_open_cloudflare)]),
                      ft.Text(self.cloudflare_msg[0], size=13, selectable=True, color=self.cloudflare_msg[1])]
        done2 = bool(made and ops._read_state(self.folder)) if edition.store() else self.cloudflare_ok
        cards = [ft.Text(t("p_intro")), card(t("p1"), made, step1), card(t("p2"), done2, step2)]
        if made:
            cards.append(ft.Row([self.btn(t("go_list"), self.go_list)]))
        self.set_body(*cards)

    def keep_personal(self):
        """Keeps what was typed (not the token) when the screen is drawn again."""
        self.personal_values = {k: (self.fields[k].value or "").strip()
                                for k in ("title", "name", "project", "folder", "account")}
        return self.personal_values

    async def do_personal_site(self, _e=None):
        v = self.keep_personal()
        if not (v["title"] and v["name"] and v["project"]):
            self.say("", t("p_need"))
            return
        if not ops._PROJECT.match(v["project"]):
            self.say("", t("p_bad_project"))
            return
        folder = os.path.abspath(os.path.expanduser(v["folder"] or default_folder()))
        if os.path.exists(folder) and not is_personal_site(folder) and (not os.path.isdir(folder) or os.listdir(folder)):
            self.say("", t("p_not_empty"))
            return
        ok, r = await self.work(t("p_making"), ops.setup_personal, folder, v["title"], v["name"], v["project"])
        if not ok:
            return
        self.folder = r["folder"]
        remember_folder(self.folder)
        self.show_setup()
        self.say(t("p_made") if r["status"] == "created" else t("p_exists"))

    async def do_cloudflare(self, _e=None):
        token = (self.fields["token"].value or "").strip()
        v = self.keep_personal()
        if not (self.folder and is_personal_site(self.folder)):
            self.say("", t("p_first"))
            return
        if v["account"] or token or not ops._cloudflare_present():
            if not re.match(r"^[0-9a-fA-F]{32}$", v["account"]):
                self.say("", t("p_bad_account"))
                return
            if not re.match(r"^[\x21-\x7e]{20,}$", token):
                self.say("", t("p_bad_token"))
                return
            ok, _p = await self.work(t("p_asking"), ops.save_cloudflare, v["account"], token)
            if not ok:
                return
        project = _site.load_settings(self.folder).cloudflare_project.strip()
        ok, c = await self.work(t("p_asking"), ops.check_cloudflare, project)
        if not ok:
            return
        self.cloudflare_ok = c["ok"]
        self.cloudflare_msg = (explain_cloudflare(c), ft.Colors.GREEN_800 if c["ok"] else ft.Colors.RED_700)
        self.show_setup()

    async def do_address(self, _e=None):
        ok, address = await self.work(t("p_making"), ops.set_address, self.folder, self.fields["address"].value)
        if ok:
            self.show_setup()
            self.say(t("address_ok", address=address))

    async def do_open_manual(self, _e=None):
        webbrowser.open(MANUAL_URL)

    async def do_open_cloudflare(self, _e=None):
        webbrowser.open("https://dash.cloudflare.com/")

    # -- the setup of a team's site -------------------------------------------

    def show_setup_team(self):
        self.setup_nav()
        self.head.value = t("setup_title")
        self.refresh_who()
        f = self.fields = {}
        f["server"] = self.field(t("s_server"), self.server, width=520)
        f["folder"] = self.field(t("s_folder"), self.folder_text or self.folder or default_folder(), width=520)
        f["pass"] = self.field(t("s_passphrase"), "", password=True, can_reveal_password=True, width=520)
        self.setup_msg = {i: ft.Text(self.msgs.get(i, ("", None))[0], size=13, selectable=True,
                                     color=self.msgs.get(i, ("", None))[1]) for i in range(1, 7)}
        self.marks = {}
        k = self.key
        cards = [ft.Text(t("setup_intro")), f["server"], f["folder"], f["pass"]]

        def mark(n):
            m = self.marks[n] = ft.Text("", size=13, weight=ft.FontWeight.W_600)
            self.set_mark(n)
            return m

        def card(n, title, body_controls):
            return ft.Card(width=min(760, self.room() - 8), content=ft.Container(padding=10, content=ft.Column(
                [ft.Row([mark(n), ft.Text(title, weight=ft.FontWeight.W_600)])] + body_controls, spacing=6)))

        cards.append(card(1, t("s1"), [ft.Text(t("s1_help"), size=12),
                                       ft.Row([self.btn(t("s1_btn"), self.do_key)]), self.setup_msg[1]]))
        pub_box = ft.TextField(value=k["public_key"] if k else "", read_only=True, multiline=True,
                               min_lines=2, max_lines=3, dense=True, width=min(700, self.room() - 40),
                               visible=bool(k))
        self.pub_box = pub_box
        self.steps_box = ft.TextField(value=self.instructions or "", read_only=True, multiline=True,
                                      min_lines=6, max_lines=14, dense=True, width=min(700, self.room() - 40), text_size=12,
                                      visible=bool(self.instructions))
        cards.append(card(2, t("s2"), [
            ft.Text(t("s2_help"), size=12), pub_box, self.steps_box,
            ft.Row([self.btn(t("s2_copy_key"), self.do_copy_key), self.btn(t("s2_copy_steps"), self.do_copy_steps)]),
            self.setup_msg[2]]))
        self.accept_btn = self.btn(t("s3_accept"), self.do_accept,
                                   visible=bool(self.check and self.check.get("kind") == "host_key"))
        self.finger = ft.Text("", size=12, selectable=True)
        cards.append(card(3, t("s3"), [ft.Row([self.btn(t("s3_btn"), self.do_check), self.accept_btn]),
                                       self.setup_msg[3], self.finger]))
        cards.append(card(4, t("s4"), [ft.Text(t("s4_help"), size=12), ft.Row([self.btn(t("s4_btn"), self.do_server)]), self.setup_msg[4]]))
        cards.append(card(5, t("s5"), [ft.Row([self.btn(t("s5_btn"), self.do_clone)]), self.setup_msg[5]]))
        self.name_field = self.field(t("name_label"), "", width=320)
        cards.append(card(6, t("s6"), [ft.Text(t("name_help"), size=12), self.name_field,
                                       ft.Row([self.btn(t("s6_btn"), self.do_setup_name)]), self.setup_msg[6]]))
        if all(self.steps_done.get(n) for n in (5, 6)):
            cards.append(ft.Row([ft.Text(t("s_done"), weight=ft.FontWeight.W_600),
                                 self.btn(t("go_list"), self.go_list)]))
        self.set_body(*cards)

    instructions = ""
    folder_text = ""
    msgs: dict = {}

    def set_mark(self, n: int):
        done = bool(self.steps_done.get(n))
        m = self.marks[n]
        m.value = t("ok_mark") if done else t("todo_mark")
        m.color = ft.Colors.GREEN_700 if done else ft.Colors.GREY_600

    def step_msg(self, n: int, text: str, color=None, done: bool | None = None):
        """Shows the result of a step under its button, keeps it when the screen is built
        again, and sets the mark."""
        self.msgs[n] = (text, color)
        self.setup_msg[n].value, self.setup_msg[n].color = text, color
        if done is not None:
            self.steps_done[n] = done
        self.set_mark(n)
        self.page.update()

    def keep_fields(self):
        """Keeps what was typed, because the screen is built again after each step."""
        f = self.fields
        if "server" in f:
            self.server = f["server"].value.strip()
            self.folder_text = f["folder"].value.strip()

    def _server(self):
        self.keep_fields()
        v = self.server
        if not v:
            self.say("", t("need_server"))
            return None
        return v

    async def do_key(self, _e=None):
        self.keep_fields()
        passphrase = self.fields["pass"].value
        ok, k = await self.work(t("p_key"), ops.setup_key, None, passphrase or None)
        self.fields["pass"].value = ""      # the passphrase is not kept
        if not ok:
            return
        self.key = k
        self.instructions = ops.admin_instructions(k["public_key"], self.server or None)
        self.msgs[1] = ((t("key_made") if k["created"] else t("key_found")) + "  " + k["fingerprint"], None)
        self.steps_done[1] = True
        self.show_setup()

    async def do_copy_key(self, _e=None):
        if not self.key:
            return
        self.step_msg(2, t("copied") if copy_text(self.key["public_key"]) else t("copy_failed"))

    async def do_copy_steps(self, _e=None):
        if not self.key:
            return
        self.step_msg(2, t("copied") if copy_text(self.instructions) else t("copy_failed"))

    async def do_check(self, _e=None, accept=False):
        server = self._server()
        if not server:
            return
        ok, c = await self.work(t("p_check"), ops.setup_check, server, accept)
        if not ok:
            return
        self.check = c
        self.step_msg(3, explain_check(c), ft.Colors.GREEN_700 if c["ok"] else ft.Colors.RED_700, bool(c["ok"]))
        self.accept_btn.visible = c["kind"] == "host_key"
        self.finger.value = ""
        if c["kind"] == "host_key":
            fp = await asyncio.to_thread(ops.host_fingerprint, server)
            self.finger.value = f"{t('fingerprint')}: {fp}" if fp else ""
        if c["ok"] and accept:
            self.accepted = True
        self.page.update()

    async def do_accept(self, _e=None):
        await self.do_check(accept=True)

    async def do_server(self, _e=None):
        server = self._server()
        if not server:
            return
        ok, r = await self.work(t("p_server"), ops.setup_server, server, None, "main", self.accepted)
        if not ok:
            return
        self.step_msg(4, t("server_ok") if "created" in (r["bare"], r["work"]) else t("server_exists"),
                      None, True)

    async def do_clone(self, _e=None):
        server = self._server()
        folder = self.folder_text
        if not server:
            return
        if not folder:
            self.say("", t("need_folder"))
            return
        ok, r = await self.work(t("p_clone"), ops.setup_clone, server, folder, None)
        if not ok:
            return
        self.folder = r["folder"]
        self.step_msg(5, (t("clone_ok") if r["status"] == "created" else t("clone_exists")) + "  " + r["folder"],
                      None, True)
        me = (self.check or {}).get("writer") or {}
        if me.get("name"):
            # the server's list says who this key is: the records must carry that name and e-mail
            await asyncio.to_thread(ops.set_writer, self.folder, me["name"], me.get("email"), me.get("role"))
        self.refresh_who()
        try:
            if ops.writer(self.folder)["name"]:
                self.step_msg(6, "", None, True)
        except SiteError:
            pass
        self.show_setup()

    async def do_setup_name(self, _e=None):
        if not self.folder or not is_site_clone(self.folder):
            self.say("", t("not_a_site"))
            return
        name = self.name_field.value.strip()
        if not name:
            self.say("", t("err_name"))
            return
        ok, _w = await self.work(t("p_load"), ops.set_writer, self.folder, name)
        if ok:
            self.steps_done[6] = True
            self.refresh_who()
            self.show_setup()

    # -- the list -----------------------------------------------------------

    # -- the dashboard ----------------------------------------------------------

    async def go_dashboard(self, _e=None):
        remember_folder(self.folder)
        self.current = None
        self.fields = {}
        self.open_screen("dashboard", t("m_dashboard"))
        self.quick_title = self.field(t("col_title"), expand=True)     # in a row it takes the whole width
        self.quick_text = self.field(t("f_content"), hint_text=t("quick_hint"), multiline=True, min_lines=3, max_lines=8,
                                     expand=True)
        await self.load_dashboard()

    async def load_dashboard(self):
        def load():
            items = shopapp.ours(self.folder, ops.list_articles(self.folder))      # a product is no fixed page
            found = [(a, c) for a in items for c in comments.read_comments(self.folder, a.path)]
            now = _site.site_now(_site.load_settings(self.folder))
            return dashboard(items, found, ops.writer(self.folder)["name"]), now, ops.scheduled_due(self.folder)
        ok, r = await self.work(t("p_load"), load)
        self.dash, self.dash_now, due = r if ok else (Dashboard(), _dt.datetime.now(), False)
        if due:
            self.say(t("due"))
        self.fill_dashboard()
        self.page.update()

    def fill_dashboard(self):
        """概要 and アクティビティ, and クイックドラフト beside them (under them in a narrow window)."""
        d = self.dash
        self.dash_wide = self.room() >= DASH_WIDE

        def box(title, controls):
            return ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, LINE), border_radius=8, content=ft.Column([
                ft.Container(padding=ft.Padding(left=14, right=14, top=10, bottom=10), content=ft.Text(
                    title, size=14, weight=ft.FontWeight.W_600, color=PAGE_INK)),
                ft.Divider(height=1, color=LINE),
                ft.Container(padding=14, content=ft.Column(controls, spacing=8))], spacing=0))

        def count(icon, key, n, fn):
            return ft.Row([ft.Icon(getattr(ft.Icons, icon), size=18, color=QUIET), self.link(t(key, n=n), fn)], spacing=6)

        def head(key):
            return ft.Text(t(key), size=13, weight=ft.FontWeight.W_600, color=PAGE_INK)

        def line(left, title, fn):
            return ft.Row([ft.Container(width=120, content=ft.Text(left, size=13, color=QUIET)),
                           ft.Container(expand=True, content=self.link(title, fn))], spacing=8)

        def posts(items):
            return [line(day_text(a.date, self.dash_now), a.title, self.later(self.open_article, a.path)) for a in items]

        glance = [count("PUSH_PIN", "n_posts", d.posts, self.later(self.show_status, False, "publish")),
                  count("DESCRIPTION", "n_pages", d.pages, self.later(self.show_status, True, "publish"))]
        if d.comments:
            glance.append(count("MODE_COMMENT", "n_comments", d.comments, self.go("comments")))
        act = []
        for key, items in (("soon", d.soon), ("recent", d.recent)):
            if items:
                act += [head(key), *posts(items)]
        if d.comments_new:
            act.append(head("recent_comments"))
            for a, c in d.comments_new:
                text = " ".join(c["content"].split())
                act += [self.link(t("comment_on", name=c["name"], title=a.title), self.later(self.open_article, a.path)),
                        ft.Text(text[:80] + ("…" if len(text) > 80 else ""), size=13, color=PAGE_INK)]
        if not act:
            act = [ft.Text(t("no_activity"), size=13, color=QUIET)]
        drafts = [head("my_drafts")]
        if d.drafts:
            drafts += posts(d.drafts)
            if d.more_drafts:
                drafts.append(self.link(t("all_drafts"), self.later(self.show_status, False, "draft")))
        else:
            drafts.append(ft.Text(t("no_drafts"), size=13, color=QUIET))
        quick = [ft.Row([self.quick_title]), ft.Row([self.quick_text]), ft.Row([self.blue_button(t("save_quick"), self.do_quick_draft)]),
                 ft.Divider(height=1, color=LINE), *drafts]
        left = [box(t("glance"), glance), box(t("activity"), act)]
        right = [box(t("quick_draft"), quick)]
        self.body.controls = [ft.Row([ft.Column(left, spacing=12, expand=True), ft.Column(right, spacing=12, expand=True)],
                                     spacing=12, vertical_alignment=ft.CrossAxisAlignment.START)] \
            if self.dash_wide else left + right

    async def show_status(self, pages: bool, status: str):
        """The list with the pages of one status, from a number of the dashboard."""
        self.pages = pages
        self.reset_filter()
        self.view = status
        self.show_list()

    async def do_quick_draft(self, _e=None):
        title = (self.quick_title.value or "").strip()
        self.quick_title.error = None if title else t("err_title")
        self.page.update()
        if not title:
            return
        ok, _path = await self.work(t("p_create"), ops.new_article, self.folder, title, None, None, True, None,
                                    self.quick_text.value or "")
        if not ok:
            return
        self.quick_title.value = self.quick_text.value = ""
        await self.load_dashboard()
        self.say(t("quick_ok"))

    async def go_list(self, _e=None):
        self.show_list()

    async def go_posts(self, _e=None):
        """The menu opens the whole list, without the filters of the last time (as WordPress)."""
        self.pages = False
        self.reset_filter()
        self.show_list()

    async def go_pages(self, _e=None):
        self.pages = True
        self.reset_filter()
        self.show_list()

    def reset_filter(self):
        self.view = "all"                  # one of `list_views`
        self.month = self.category = self.query = ""
        self.page_no = 1
        self.order = ("title", False) if self.pages else ("date", True)     # the column, descending
        self.checked: set = set()
        self.quick = None                  # the row whose quick edit is open (a path)
        self.columns: list = []

    def show_list(self, _e=None):
        remember_folder(self.folder)
        if self.selling:
            self.show_products()
            return
        self.open_screen("pages" if self.pages else "posts", t("m_pages" if self.pages else "m_posts"),
                         [(t("m_add_post"), self.show_new)] if not self.pages else
                         [] if ops.only_drafts(self.folder) else [(t("m_add_page"), self.show_new_page)])
        self.current = None
        self.fields = {}
        self.body.scroll = None
        self.say(t("due") if ops.scheduled_due(self.folder) else "")
        self.load_list()
        self.fill_list()
        self.page.update()

    def load_list(self):
        try:
            found = shopapp.ours(self.folder, ops.list_articles(self.folder))
            self.articles = [a for a in found if (a.kind == "page") == self.pages]
            self.paths, self.languages = [a.path for a in found], _site.load_settings(self.folder).languages
            # the trash is one folder: a page is an entry without a date
            self.trashed = [i for i in content.trash_list(self.folder) if (not i["date"]) == self.pages]
            self.fixed = ops.fixed_pages(self.folder, self.articles + [
                ops._read_info(self.folder, i["path"]) for i in self.trashed]) if self.limited else set()
        except SiteError as e:
            self.articles, self.trashed = [], []
            self.say("", t("e_prefix") + ja(e))
        if self.view != "all" and self.view not in dict(list_views(self.articles, len(self.trashed))):
            self.view = "all"               # the last one of a view is gone

    def fill_list(self):
        """The list screen of WordPress: the views and the search, the bulk action, the filters and
        the pages, then the table."""
        room = self.room()
        trash = self.view == "trash"
        found = [] if trash else sort_articles(filter_articles(
            self.articles, self.category or None, query=self.query, month=self.month,
            status="" if self.view == "all" else self.view), *self.order)
        if trash:
            q = self.query.strip().lower()
            found = [i for i in self.trashed if q in i["title"].lower()]
        rows, self.page_no, pages = list_page(found, self.page_no)
        shown = {i["path"] if trash else i.path for i in rows} - self.fixed
        self.checked &= shown

        views = []
        for key, n in list_views(self.articles, len(self.trashed)):
            now = key == self.view
            views.append(self.link(f"{t('v_' + key)} ({n})", self.later(self.do_view, key),
                                   PAGE_INK if now else LINK, bold=now))
        self.search = ft.TextField(value=self.query, hint_text=t("f_search"), dense=True, width=170, height=36, text_size=13,
                                   on_submit=self.do_search)
        find = t("search_pages" if self.pages else "search_posts")
        top = ft.Column(spacing=6)
        parts = [(ft.Row(views, spacing=12, tight=True), sum(12 + button_width(t("v_" + k) + " (00)") - 48
                                                             for k, _n in list_views(self.articles, len(self.trashed)))),
                 (self.search, 170), (self.btn(find, self.do_search), button_width(find))]
        self.flows.clear()
        self.fill_lines(top, [c for c, _w in parts], [w for _c, w in parts], 8)

        self.bulk = ft.Dropdown(width=150, height=40, text_size=13, dense=True, value="", on_select=lambda e: None, options=[
            ft.DropdownOption(key="", text=t("bulk")),
            ft.DropdownOption(key="restore", text=t("bulk_restore")) if trash
            else ft.DropdownOption(key="trash", text=t("bulk_trash"))])
        tools = [(self.bulk, 150), (self.btn(t("apply"), self.do_bulk), button_width(t("apply")))]
        self.month_dd = self.cat_dd = None
        if trash and not self.limited:
            tools.append((self.btn(t("empty_trash"), self.ask_empty), button_width(t("empty_trash"))))
        elif not trash and not self.pages:
            months = list_months(self.articles)
            self.month_dd = ft.Dropdown(width=150, height=40, text_size=13, dense=True, value=self.month, on_select=lambda e: None, options=[
                ft.DropdownOption(key="", text=t("all_dates"))] + [
                ft.DropdownOption(key=m, text=t("month", y=m[:4], m=int(m[5:]))) for m in months])
            self.cat_dd = ft.Dropdown(width=190, height=40, text_size=13, dense=True, value=self.category, on_select=lambda e: None, options=[
                ft.DropdownOption(key="", text=t("all_cats"))] + [
                ft.DropdownOption(key=c, text=c) for c in all_categories(self.articles)])
            tools += [(self.month_dd, 150), (self.cat_dd, 190),
                      (self.btn(t("filter"), self.do_filter), button_width(t("filter")))]
        count = [ft.Text(t("n_items", n=len(found)), size=13, color=QUIET)]
        if pages > 1:
            count += [self.link("‹", self.later(self.do_page, self.page_no - 1), size=18),
                      ft.Text(t("page_of", i=self.page_no, n=pages), size=13),
                      self.link("›", self.later(self.do_page, self.page_no + 1), size=18)]
        tools.append((ft.Row(count, spacing=10, tight=True), 90 + (110 if pages > 1 else 0)))
        bar = ft.Column(spacing=6)
        self.fill_lines(bar, [c for c, _w in tools], [w for _c, w in tools], 8)

        self.columns = list_columns(room - 18, self.pages)
        table = [self.trash_row(i, n) for n, i in enumerate(rows)] if trash else \
            [self.post_row(a, n) for n, a in enumerate(rows)]
        if not table:
            table = [ft.Container(padding=12, content=ft.Text(
                t("trash_empty_list") if trash else t("no_pages" if self.pages else "no_posts"), size=13))]
        note = [ft.Text(t("trash_help"), size=12, color=QUIET)] if trash else []
        self.body.controls = [top, bar, *note, ft.Container(
            expand=True, bgcolor="#ffffff", border=ft.Border.all(1, LINE), content=ft.Column([
                self.head_row(shown, trash), ft.ListView(controls=table, expand=True, spacing=0)],
                spacing=0, expand=True))]

    def cells(self, first, title, rest: list, **kw):
        """One line of the table: the check box, the title (takes the rest) and the other cells."""
        line = [ft.Container(width=32, content=first), ft.Container(expand=True, content=title)]
        line += [ft.Container(width=w, content=c) for w, c in rest]
        return ft.Container(padding=ft.Padding(left=4, right=4, top=6, bottom=6), content=ft.Row(
            line, spacing=8, vertical_alignment=ft.CrossAxisAlignment.START), **kw)

    def head_row(self, shown: set, trash: bool):
        def head(key):
            label = t("col_" + key)
            if trash or key not in ("title", "date"):
                return ft.Text(label, size=14, color=PAGE_INK)
            mark = ("  ▼" if self.order[1] else "  ▲") if self.order[0] == key else ""
            return self.link(label + mark, self.later(self.do_sort, key), size=14)

        async def check_all(e):
            self.checked = set(shown) if e.control.value else set()
            self.fill_list()
            self.page.update()
        box = ft.Checkbox(value=bool(shown) and self.checked == shown, on_change=check_all)
        rest = [(200, head("original")), (140, head("date"))] if trash else \
            [(_COLUMNS[c], head(c)) for c in self.columns]
        return self.cells(box, head("title"), rest, border=ft.Border(bottom=ft.BorderSide(1, LINE)))

    def row_box(self, path: str):
        if path in self.fixed:
            return ft.Container()

        def changed(e):
            (self.checked.add if e.control.value else self.checked.discard)(path)
        return ft.Checkbox(value=path in self.checked, on_change=changed)

    def row_with_actions(self, title, actions: list, box, rest: list, n: int):
        """A row whose actions show while the pointer is on it. Each language of the site adds one:
        then they go to a second line when the column of the title is too narrow for them."""
        room = self.room() - 18 - 40 - sum(w + 8 for w, _c in rest)
        lines = []
        for part in flow([text_width(label, 13) for label, _fn, _color in actions], room, 17) if self.languages else [range(len(actions))]:
            links = []
            for label, fn, color in (actions[i] for i in part):
                if links:
                    links.append(ft.Text("|", size=13, color=LINE))
                links.append(self.link(label, fn, color))
            lines.append(ft.Row(links, spacing=5))
        line = ft.Container(opacity=0, content=ft.Column(lines, spacing=0))

        def hover(e):
            line.opacity = 1 if e.data in (True, "true") else 0
            line.update()
        return self.cells(box, ft.Column([title, line], spacing=2), rest, on_hover=hover,
                          bgcolor=STRIPE if n % 2 == 0 else "#ffffff")

    def post_row(self, a, n: int):
        if a.path == self.quick:
            return self.quick_row(a)
        marks = state_marks(a)
        title = self.link(a.title + (f" — {marks}" if marks else ""), self.later(self.open_article, a.path),
                          size=14, bold=True)

        def text(value, **kw):
            return ft.Text(value or t("none"), size=13, color=PAGE_INK, **kw)
        cell = {"author": lambda: text(a.author),
                "categories": lambda: text("、".join(a.categories)), "tags": lambda: text("、".join(a.tags)),
                "comments": lambda: text(str(len(comments.read_comments(self.folder, a.path)) or "")),
                "date": lambda: text(f"{t('v_' + post_status(a))}\n{date_text(a.date)}" if a.date
                                     else t("v_" + post_status(a)))}
        change = [] if a.path in self.fixed else [
            (t("edit"), self.later(self.open_article, a.path), LINK),
            (t("quick_edit"), self.later(self.do_quick, a.path), LINK),
            (t("duplicate"), self.later(self.do_duplicate, a.path), LINK),
            *[(t("open_translation" if there else "translate", language=language_name(code)),
               self.later(self.open_article, there) if there else self.later(self.do_translate, a.path, code), LINK)
              for code, there in (content.translations(self.folder, a.path, self.paths) if self.languages else {}).items()],
            (t("row_trash"), self.later(self.do_trash, a.path), TRASH_INK)]
        return self.row_with_actions(title, change + [
            (t("row_preview"), self.later(self.show_preview, a.path, False), LINK)],
            self.row_box(a.path), [(_COLUMNS[c], cell[c]()) for c in self.columns], n)

    def trash_row(self, i: dict, n: int):
        return self.row_with_actions(ft.Text(i["title"], size=14, weight=ft.FontWeight.W_600), [] if i["path"] in self.fixed else [
            (t("restore"), self.later(self.do_restore, i["path"]), LINK)], self.row_box(i["path"]),
            [(200, ft.Text(i["original"], size=13)), (140, ft.Text(i["date"] or t("none"), size=13))], n)

    # -- quick edit

    async def do_quick(self, path: str):
        if not path.lower().endswith(".md"):
            self.say("", t("quick_md_only"))
            return
        self.say("")
        self.quick = path
        self.fill_list()
        self.page.update()

    def quick_row(self, a):
        """クイック編集: the fields of the front matter in the place of the row."""
        w = min(300, (self.room() - 60) / 2)
        f = self.quick_fields = {
            "title": self.field(t("f_title"), a.title, width=2 * w + 10),
            "categories": self.field(t("f_categories"), ", ".join(a.categories), width=w),
            "tags": self.field(t("f_tags"), ", ".join(a.tags), width=w),
            "date": self.field(t("f_date"), date_input(a.date), width=w),
            "status": ft.Dropdown(label=t("f_status"), width=w, dense=True, value="draft" if a.draft else "publish",
                                  on_select=lambda e: None, options=[] if self.limited else [
                                      ft.DropdownOption(key="publish", text=t("v_publish"))])}
        f["status"].options.append(ft.DropdownOption(key="draft", text=t("v_draft")))
        lines = [["title"], ["status"]] if self.pages else [["title"], ["categories", "tags"], ["date", "status"]]
        return ft.Container(padding=12, bgcolor="#ffffff", border=ft.Border(
            bottom=ft.BorderSide(1, LINE), top=ft.BorderSide(1, LINE)), content=ft.Column([
                ft.Text(t("quick_edit"), size=13, weight=ft.FontWeight.W_600), *[ft.Row([f[n] for n in line], spacing=10) for line in lines],
                ft.Row([self.btn(t("update"), self.later(self.do_quick_save, a)),
                        self.btn(t("cancel"), self.do_quick_cancel)])], spacing=10))

    async def do_quick_cancel(self, _e=None):
        self.quick = None
        self.fill_list()
        self.page.update()

    async def do_quick_save(self, a):
        f = self.quick_fields
        meta = quick_changes(a, f["title"].value, f["categories"].value, f["tags"].value, f["date"].value,
                             f["status"].value, self.pages)
        if meta.errors:
            for k in ("title", "date"):
                f[k].error = meta.errors.get(k)
            self.say("", " ".join(meta.errors.values()))
            return
        if meta.values:
            ok, _a = await self.work(t("p_load"), ops.set_article_meta, self.folder, a.path, **meta.values)
            if not ok:
                return
        self.quick = None
        self.show_list()
        if meta.values:
            self.say(t("updated"))

    # -- what the bar above the table does

    async def refill(self):
        self.quick = None
        self.checked = set()
        self.fill_list()
        self.page.update()

    async def do_view(self, key: str):
        self.view, self.page_no = key, 1
        self.say("")
        await self.refill()

    async def do_search(self, _e=None):
        self.query, self.page_no = (self.search.value or "").strip(), 1
        await self.refill()

    async def do_filter(self, _e=None):
        self.month, self.category, self.page_no = self.month_dd.value or "", self.cat_dd.value or "", 1
        await self.refill()

    async def do_page(self, n: int):
        self.page_no = n
        await self.refill()

    async def do_sort(self, key: str):
        # the first click: the titles from the first, the dates from the newest
        self.order = (key, not self.order[1]) if self.order[0] == key else (key, key == "date")
        await self.refill()

    async def do_bulk(self, _e=None):
        action = self.bulk.value or ""
        paths = sorted(self.checked)
        if not action or not paths:
            self.say("", t("select_rows" if action else "select_action"))
            return
        await self.do_bulk_on(action, paths)

    async def do_bulk_on(self, action: str, paths: list):
        if not await self.ensure_name(lambda: self.do_bulk_on(action, paths)):
            return
        fn = content.trash if action == "trash" else content.restore
        done = 0
        for path in paths:
            ok, _r = await self.work(t("p_trash" if action == "trash" else "p_restore"), fn, self.folder, path)
            if not ok:
                break
            done += 1
        failed = self.error.value if done < len(paths) else ""
        self.show_list()
        self.say(t("trashed_n" if action == "trash" else "restored_n", n=done) if done else "", failed)

    async def go_setup(self, _e=None):
        self.show_setup()

    # -- comments -------------------------------------------------------------

    async def go_comments(self, _e=None):
        await self.show_comments()

    async def show_comments(self):
        self.open_screen("comments", t("m_comments"))
        self.say("")
        self.queue_field = self.field(t("queue"), self.queue, width=520)
        line = ft.Column(spacing=8)
        self.fill_lines(line, [self.queue_field, self.btn(t("queue_open"), self.do_open_queue)],
                        [520, button_width(t("queue_open"))], 10)
        items = [ft.Text(t("comments_help"), size=12, color=ft.Colors.GREY_700), line]
        if self.queue:
            ok, found = await self.work(t("p_load"), comments.review_comments, self.folder, self.queue)
            if ok:
                items += [self.comment_card(i) for i in found] or [ft.Text(t("no_comments"))]
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*items)

    def comment_card(self, i: dict):
        buttons = [self.btn(t(label), self.later(self.do_moderate, str(i["id"]), state))
                   for label, state in (("approve", "approved"), ("unapprove", "pending"), ("spam", "spam"),
                                        ("comment_trash", "trash"))
                   if not (i["decided"] and i["state"] == state)]
        return ft.Container(padding=8, border=ft.Border.all(1, ft.Colors.GREY_400), content=ft.Column([
            ft.Text(f"{i.get('name', '')}  {i.get('date', '')}  {i.get('article', '')}", size=12,
                    weight=ft.FontWeight.W_600),
            ft.Text(str(i.get("content", "")), selectable=True),
            ft.Text(comment_state(i), size=12, color=ft.Colors.ORANGE_800),
            ft.Row(buttons)], spacing=4))

    async def do_open_queue(self, _e=None):
        self.queue = (self.queue_field.value or "").strip()
        await self.show_comments()

    async def do_moderate(self, comment_id: str, state: str):
        if not await self.ensure_name(lambda: self.do_moderate(comment_id, state)):
            return
        ok, _r = await self.work(t("p_moderate"), comments.moderate_comment, self.folder, self.queue,
                                 comment_id, state)
        if ok:
            await self.show_comments()

    # -- categories and tags --------------------------------------------------

    async def go_categories(self, _e=None):
        self.show_terms("category")

    async def go_tags(self, _e=None):
        self.show_terms("tag")

    def show_terms(self, kind: str):
        key = "categories" if kind == "category" else "tags"
        self.open_screen(key, t("m_" + key))
        self.say("")
        try:
            terms = content.list_terms(self.folder)
        except SiteError as e:
            self.say("", t("e_prefix") + ja(e))
            return
        rows = []
        for i in terms[key]:
            box = self.field(t("f_new_name"), "", width=200)
            rows.append(ft.Row([ft.Text(t("term_row", name=i["name"], n=i["count"]), width=220),
                                box, self.btn(t("rename"), self.later(self.do_rename_term, kind, i["name"], box))]))
        if not rows:
            rows = [ft.Text(t("no_terms"))]
        self.set_body(ft.Text(t("terms_help"), size=12, color=ft.Colors.GREY_700), *rows)

    async def do_rename_term(self, kind, old, box):
        new = (box.value or "").strip()
        if not new or not await self.ensure_name(lambda: self.do_rename_term(kind, old, box)):
            return
        ok, r = await self.work(t("p_rename"), content.rename_term, self.folder, kind, old, new)
        if not ok:
            return
        self.show_terms(kind)
        self.say(t("renamed_ok", n=len(r["files"])))

    # -- 外観: the themes -------------------------------------------------------

    async def go_themes(self, _e=None):
        ok, found = await self.work(t("p_load"), design.site_designs, self.folder)
        if not ok:
            return
        self.clear_preview()
        self.open_screen("themes", t("m_themes"))
        cards = ft.Column(spacing=16)
        self.set_body(ft.Text(t("themes_help"), size=12, color=QUIET), cards)
        self.fill_lines(cards, [self.theme_card(d) for d in found], [THEME_WIDTH] * len(found), 16)
        self.page.update()

    def theme_card(self, d):
        """The picture, the name and the buttons; the theme in use has a dark line, as in WordPress."""
        w, h = THEME_WIDTH - 2, (THEME_WIDTH - 2) * 3 // 4
        picture = None
        if d.screenshot:
            try:
                with open(d.screenshot, "rb") as fh:
                    picture = fh.read()
            except OSError:
                pass
        if picture:
            top = cv.Canvas(width=w, height=h, shapes=[cv.Image(src=picture, x=0, y=0, width=w, height=h)])
        else:
            top = ft.Container(width=w, height=h, bgcolor=STRIPE, padding=ft.Padding(left=0, right=0, top=h / 2 - 12, bottom=0),
                               content=ft.Row([ft.Text(t("no_shot"), size=13, color=QUIET)],
                                              alignment=ft.MainAxisAlignment.CENTER))
        name = t("active_theme", name=d.title) if d.active else d.title
        line = ft.Container(width=w, bgcolor=MENU_BG if d.active else "#ffffff", padding=ft.Padding(left=12, right=12, top=9, bottom=9),
                            content=ft.Text(name, size=14, weight=ft.FontWeight.W_600, color="#ffffff" if d.active else PAGE_INK))
        buttons = [] if d.active else [self.blue_button(t("activate"), self.later(self.do_activate, d.id))]
        if d.id or not d.active:
            buttons.append(self.small_button(t("live_preview"), self.later(self.show_theme, d.id)))
        about = [ft.Text(d.summary, size=12, color=QUIET)] if d.summary else []
        return ft.Container(width=THEME_WIDTH, bgcolor="#ffffff", border=ft.Border.all(1, LINE), content=ft.Column([
            top, ft.Divider(height=1, color=LINE), line,
            ft.Container(width=w, padding=12, content=ft.Column([*about, ft.Row(buttons, spacing=8)], spacing=10))], spacing=0))

    async def do_activate(self, id: str):
        ok, r = await self.work(t("p_theme"), design.switch_design, self.folder, id)
        if not ok:
            return
        await self.go_themes()
        self.say(t("theme_ok") + (t("theme_kept", path=r["kept"]) if r["kept"] else ""))

    async def show_theme(self, id: str):
        """ライブプレビュー: the site and the sample with a theme, before it is in use. A theme made
        for the site is checked too: this is where its designer looks."""
        def build():
            d = next(d for d in design.site_designs(self.folder) if d.id == id)
            pages = ops.preview(self.folder, design=id)
            try:
                return d, pages, design.preview_design(self.folder, design=id), \
                    design.check_design(self.folder, id) if d.own else None
            except BaseException:
                shutil.rmtree(pages["out"], ignore_errors=True)
                raise
        self.clear_preview()
        ok, r = await self.work(t("p_preview"), build)
        if not ok:
            return
        d, pages, sample, report = r
        self.preview_out, self.sample_out = pages["out"], sample.out
        self.open_screen("", t("theme_preview", name=d.title), nav=[(t("back"), self.go_themes)])
        row = [self.btn(t("open_site"), lambda e: self.open_browser(pages["page"]))] if pages["page"] else []
        row.append(self.btn(t("open_sample"), lambda e: self.open_browser(sample.top)))
        if not d.active:
            row.append(self.btn(t("activate"), self.later(self.do_activate, d.id)))
        buttons = ft.Column(spacing=6)
        items = [ft.Text(t("theme_preview_now" if d.active else "theme_preview_help")), buttons,
                 ft.Text(t("sample_help"), size=12, color=QUIET)]
        if report:
            faults = theme_faults(report)
            items.append(ft.Text(t("theme_faults", n=len(faults)) if faults else t("theme_good"),
                                 color=ft.Colors.ORANGE_800 if faults else ft.Colors.GREEN_800))
            items += [ft.Text(f"{what}: {where}", size=12, selectable=True) for what, where in faults[:50]]
        self.set_body(*items)
        self.fill_lines(buttons, row, [button_width(b.content) for b in row], 6)
        self.page.update()

    # -- 外観: the menus ---------------------------------------------------------

    async def go_menus(self, _e=None):
        await self.show_menu(menus.FIRST)

    async def show_menu(self, which: int):
        def load():
            place = True
            if which == menus.SECOND:
                d = next(d for d in design.site_designs(self.folder) if d.active)
                place = not d.folder or design.has_mark(d.folder, "メニュー2")
            return menus.read_menu(self.folder, which), menus.menu_choices(self.folder), place
        ok, r = await self.work(t("p_load"), load)
        if not ok:
            return
        found, self.menu_choices, self.menu_place = r
        self.menu_which, self.menu_items, self.menu_auto = which, found["items"], found["default"]
        self.menu_open = None              # the item whose fields are open
        self.menu_picks: set = set()       # the links of the boxes that are checked
        self.menu_dirty = self.menu_warned = False
        self.menu_url = self.field(t("f_url"), expand=True)
        self.menu_text = self.field(t("f_link_text"), expand=True)
        self.open_screen("menus", t("m_menus"))
        self.fill_menus()
        self.page.update()

    def fill_menus(self):
        """メニュー項目を追加, and メニュー構造 beside it (under it in a narrow window)."""
        self.menu_wide = self.room() >= DASH_WIDE

        def box(title, controls, **kw):
            return ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, LINE), content=ft.Column([
                ft.Container(padding=ft.Padding(left=12, right=12, top=8, bottom=8), content=ft.Text(
                    title, size=14, weight=ft.FontWeight.W_600, color=PAGE_INK)),
                ft.Divider(height=1, color=LINE),
                ft.Container(padding=12, content=ft.Column(controls, spacing=8))], spacing=0), **kw)

        def picks(title, choices):
            boxes = [ft.Checkbox(label=x["label"], value=x["link"] in self.menu_picks, data=x["link"],
                                 on_change=self.on_menu_pick) for x in choices]
            return box(title, [*boxes, ft.Row([self.small_button(t("add_to_menu"), self.later(self.do_menu_add, choices))])])

        def which(n, key):
            return self.link(t(key), self.later(self.do_which_menu, n), PAGE_INK if n == self.menu_which else LINK,
                             bold=n == self.menu_which)
        c = self.menu_choices
        left = [ft.Text(t("menu_add"), size=15, weight=ft.FontWeight.W_600), picks(t("panel_page"), c["pages"])]
        if c["categories"]:
            left.append(picks(t("menu_cats"), c["categories"]))
        left.append(box(t("menu_custom"), [ft.Row([self.menu_url]), ft.Row([self.menu_text]),
                                           ft.Row([self.small_button(t("add_to_menu"), self.do_menu_custom)])]))
        rows = [self.menu_item_box(i) for i in range(len(self.menu_items))] \
            or [ft.Text(t("menu_empty"), size=13, color=QUIET)]
        buttons = [self.blue_button(t("save_menu"), self.do_menu_save)]
        if not self.menu_auto:
            buttons.append(self.link(t("delete_menu"), self.do_menu_delete, TRASH_INK))
        right = [ft.Text(t("menu_structure"), size=15, weight=ft.FontWeight.W_600),
                 *([ft.Text(t("menu_auto"), size=12, color=QUIET)] if self.menu_auto and self.menu_which == menus.FIRST else []),
                 *([] if self.menu_place else [ft.Text(t("menu_no_place"), size=12, color=ft.Colors.ORANGE_800)]),
                 *rows, ft.Row(buttons, spacing=14)]
        top = ft.Row([ft.Text(t("which_menu"), size=13), which(menus.FIRST, "menu_1"), which(menus.SECOND, "menu_2")], spacing=12)
        parts = [ft.Row([ft.Column(left, spacing=10, width=ADD_WIDTH), ft.Column(right, spacing=10, expand=True)], spacing=24,
                        vertical_alignment=ft.CrossAxisAlignment.START)] if self.menu_wide else right + left
        self.body.controls = [ft.Container(height=1), top, *parts]

    def menu_item_box(self, i: int):
        items, x = self.menu_items, self.menu_items[i]
        name = x["label"] or x["link"]

        def do(label, fn, color=LINK):
            return self.link(label, fn, color, size=12)

        def change(new, at):
            return self.later(self.do_menu_change, new, at)
        acts = [do(t("close") if self.menu_open == i else t("edit"), self.later(self.do_menu_open, i))]
        for down, key in ((False, "up_one"), (True, "down_one")):
            new = menus.move_item(items, i, down)
            if menus.can_move(items, i, down):
                acts.append(do(t(key), change(new, next(k for k, y in enumerate(new) if y is x))))
        up = menus.parent_of(items, i)
        if up is not None and self.menu_which == menus.FIRST:
            parent = short_label(items[up]["label"])
            acts.append(do(t("out_from", name=parent), change(menus.lift_item(items, i), None)) if x["sub"]
                        else do(t("under", name=parent), change(menus.nest_item(items, i), None)))
        acts.append(do(t("remove"), change(menus.remove_item(items, i), None), TRASH_INK))
        lines = [ft.Row([ft.Container(expand=True, content=ft.Text(name, size=14, weight=ft.FontWeight.W_600, color=PAGE_INK)),
                         ft.Text(t("sub_item") if x["sub"] else menu_kind(x["link"]), size=12, color=QUIET)])]
        if x.get("missing"):
            lines.append(ft.Text(t("menu_missing"), size=12, color=ft.Colors.ORANGE_800))
        if self.menu_open == i:
            lines += [ft.Container(height=2), ft.Row([self.field(t("f_nav_label"), x["label"], expand=True, on_change=self.menu_typed(x, "label"))]),
                      ft.Row([self.field(t("f_url"), x["link"], expand=True, on_change=self.menu_typed(x, "link"))])]
        width = self.room() - (ADD_WIDTH + 24 if self.menu_wide else 0) - (30 if x["sub"] else 0) - 30
        for line in flow([text_width(a.content.value, 12) for a in acts], width, 12):
            lines.append(ft.Row([acts[k] for k in line], spacing=12))
        return ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, LINE), padding=ft.Padding(left=12, right=12, top=8, bottom=8),
                            margin=ft.Margin(left=30 if x["sub"] else 0, right=0, top=0, bottom=0),
                            content=ft.Column(lines, spacing=6))

    def menu_typed(self, x: dict, key: str):
        async def handler(e):
            x[key] = e.control.value or ""
            x["missing"] = False           # known again when the menu is saved
            self.menu_dirty, self.menu_warned = True, False
        return handler

    async def on_menu_pick(self, e):
        (self.menu_picks.add if e.control.value else self.menu_picks.discard)(e.control.data)

    async def refill_menus(self):
        self.say("")
        self.fill_menus()
        self.page.update()

    async def do_menu_change(self, items: list, at):
        """A new list. `at`: where the moved item is now, to keep its fields open."""
        kept = self.menu_items[self.menu_open] if self.menu_open is not None and at is not None else None
        self.menu_items = items
        self.menu_open = next((k for k, y in enumerate(items) if y is kept), None)
        self.menu_dirty, self.menu_warned = True, False
        await self.refill_menus()

    async def do_menu_open(self, i: int):
        self.menu_open = None if self.menu_open == i else i
        await self.refill_menus()

    async def do_menu_add(self, choices: list):
        new = [dict(x, sub=False) for x in choices if x["link"] in self.menu_picks]
        if not new:
            self.say("", t("select_items"))
            return
        self.menu_picks -= {x["link"] for x in new}
        await self.do_menu_change(self.menu_items + new, None)

    async def do_menu_custom(self, _e=None):
        link, label = (self.menu_url.value or "").strip(), (self.menu_text.value or "").strip()
        if not link or not label:
            self.say("", t("err_custom"))
            return
        self.menu_url.value = self.menu_text.value = ""
        await self.do_menu_change(self.menu_items + [{"label": label, "link": link, "sub": False}], None)

    async def do_which_menu(self, n: int):
        if n != self.menu_which and not self.stay_for_menu():
            await self.show_menu(n)

    def stay_for_menu(self) -> bool:
        """True the first time the writer leaves メニュー with changes that are not saved."""
        if self.screen != "menus" or not self.menu_dirty or self.menu_warned:
            return False
        self.menu_warned = True
        self.say("", t("menu_unsaved"))
        return True

    async def write_menu(self) -> bool:
        error = menu_error(self.menu_items)
        if error:
            self.say("", error)
            return False
        ok, _r = await self.work(t("p_menu"), menus.write_menu, self.folder, self.menu_items, self.menu_which)
        if ok:
            self.menu_dirty = False
        return ok

    async def keep_menu(self) -> bool:
        """Before the whole site is saved or published: the changes of メニュー go along."""
        return self.screen != "menus" or not self.menu_dirty or await self.write_menu()

    async def do_menu_save(self, _e=None):
        if await self.write_menu():
            await self.show_menu(self.menu_which)
            self.say(t("menu_saved"))

    async def do_menu_delete(self, _e=None):
        which = self.menu_which
        ok, _r = await self.work(t("p_menu"), menus.delete_menu, self.folder, which)
        if ok:
            await self.show_menu(which)
            self.say(t("menu_deleted" if which == menus.FIRST else "menu_deleted_2"))

    # -- the trash ------------------------------------------------------------

    async def do_trash_current(self, _e=None):
        if self.current and await self.write_article():
            await self.do_trash(self.current)

    async def do_trash(self, path: str):
        if not await self.ensure_name(lambda: self.do_trash(path)):
            return
        ok, r = await self.work(t("p_trash"), content.trash, self.folder, path)
        if not ok:
            return
        self.doc = None
        self.show_list()
        self.say(self.words("trashed_ok"))

    async def do_duplicate(self, path: str):
        ok, a = await self.work(t("p_duplicate"), content.duplicate_page, self.folder, path)
        if not ok:
            return
        self.show_list()
        self.say(t("duplicated", title=a.title))

    async def do_translate(self, path: str, language: str):
        """The page in another language: a draft that begins with the text of this one, open to write."""
        ok, a = await self.work(t("p_translate"), content.add_translation, self.folder, path, language)
        if ok:
            await self.open_article(a.path)

    async def go_trash(self, _e=None):
        self.view = "trash"
        self.show_list()

    async def do_restore(self, path: str):
        if not await self.ensure_name(lambda: self.do_restore(path)):
            return
        ok, r = await self.work(t("p_restore"), content.restore, self.folder, path)
        if not ok:
            return
        self.show_list()
        self.say(t("restored_ok", path=r["path"]))

    async def ask_empty(self, _e=None):
        """Emptying removes for good: say how many articles, and wait for the second button."""
        ok, r = await self.work(t("p_load"), content.empty_trash, self.folder)
        if not ok:
            return
        if r["status"] == "nothing":
            self.say(t("trash_empty_list"))
            return
        self.open_screen(self.screen, t("empty_title"))
        self.set_body(ft.Text(t("empty_ask", n=r["articles"])),
                      ft.Row([self.btn(t("empty_do"), self.do_empty), self.btn(t("cancel"), self.go_trash)]))

    async def do_empty(self, _e=None):
        if not await self.ensure_name(self.do_empty):
            return
        ok, r = await self.work(t("p_empty"), content.empty_trash, self.folder, True)
        if not ok:
            return
        self.show_list()
        self.say(t("emptied_ok", n=r["articles"]))

    # -- a new article --------------------------------------------------------

    async def show_new(self, _e=None):
        self.pages = False
        self.open_screen("new_post", t("new_title"))
        self.say("")
        cats = all_categories(ops.list_articles(self.folder, include_pages=False))
        f = self.fields = {}
        f["title"] = self.field(t("f_title"), "", width=520, autofocus=True)
        f["date"] = self.field(t("f_date"), date_text(_dt.date.today()), width=260)
        f["typed"] = self.field(t("f_categories"), "", width=520)
        self.picked: list = []
        self.picked_row = ft.Row(spacing=4)
        pick = ft.Dropdown(label=t("f_pick"), width=300, dense=True,
                           options=[ft.DropdownOption(key=c, text=c) for c in cats], on_select=self.on_pick)
        self.pick_dd = pick
        self.set_body(f["title"], f["date"], pick if cats else ft.Container(), self.picked_row, f["typed"],
                      ft.Row([self.btn(t("create"), self.do_create), self.btn(t("cancel"), self.go_list)]))

    async def show_new_page(self, _e=None):
        self.pages = True
        self.open_screen("new_page", t("new_page"))
        self.say("")
        f = self.fields = {}
        f["title"] = self.field(t("f_title"), "", width=520, autofocus=True)
        f["parent"] = self.field(t("f_parent"), "", width=520)
        self.set_body(f["title"], f["parent"],
                      ft.Row([self.btn(t("create"), self.do_create_page), self.btn(t("cancel"), self.go_list)]))

    async def do_create_page(self, _e=None):
        f = self.fields
        title = " ".join((f["title"].value or "").split())
        f["title"].error = None if title else t("err_title")
        self.page.update()
        if not title:
            return
        ok, path = await self.work(t("p_create"), ops.new_page, self.folder, title, (f["parent"].value or "").strip(), None, True)
        if ok:
            await self.open_article(os.path.relpath(path, self.folder).replace(os.sep, "/"))

    def on_pick(self, e):
        c = e.control.value
        if c and c not in self.picked:
            self.picked.append(c)
        self.picked_row.controls = [ft.Text(", ".join(self.picked))]
        self.page.update()

    async def do_create(self, _e=None):
        f = self.fields
        r = validate_new_article(f["title"].value, f["typed"].value, self.picked, f["date"].value)
        f["title"].error = r.errors.get("title")
        f["date"].error = r.errors.get("date")
        self.page.update()
        if not r.ok:
            return
        # a draft, as in WordPress: what is only half written must not go out with the next publishing
        ok, path = await self.work(t("p_create"), ops.new_article, self.folder, r.title, r.categories, r.date, True)
        if not ok:
            return
        rel = os.path.relpath(path, self.folder).replace(os.sep, "/")
        await self.open_article(rel)

    # -- the editor -----------------------------------------------------------

    async def open_article(self, rel: str):
        art = next((a for a in ops.list_articles(self.folder, include_pages=True) if a.path == rel), None)
        if art is None:
            self.say("", t("e_prefix") + rel)
            return
        if ops.only_drafts(self.folder) and ops.fixed_pages(self.folder, [art]):
            self.current = None
            await self.show_preview(rel, publish_after=False)
            if self.preview_out:
                self.head.value = t("preview")
                self.say(t("limited_open_page" if art.kind == "page" else "limited_open"))
            return
        self.current = rel
        self.selling = shopapp.shop.is_on(self.folder) and shopapp.shop.is_product(rel)
        self.pages = art.kind == "page" or self.selling     # a product has the fields of a page, and its own
        self.article = art
        self.dirty = False
        self.open_screen("", art.title)
        self.title_row.visible = False       # the title is a field here
        self.say("")
        self.hint = ft.Text("", size=12, color=QUIET, no_wrap=True)
        self.editor_bar()
        self.fields = {"title": ft.TextField(value=art.title, hint_text=t("f_title"), text_size=22, expand=True,
                                             border=ft.InputBorder.NONE, on_change=self.on_field, read_only=not self.can_set())}
        self.holder = ft.Container(expand=True, border=ft.Border.all(1, LINE))
        self.strip = ft.Column(spacing=8, visible=False)
        self.make_doc()
        self.panel = ft.Container(width=PANEL_WIDTH, bgcolor="#ffffff", border=ft.Border.all(1, LINE), padding=12,
                                  visible=self.panel_open if self.panel_open is not None else (self.page.width or 800) >= 1000,
                                  content=ft.Column(self.panel_controls(art), spacing=10, scroll=ft.ScrollMode.AUTO))
        self.body.scroll = None
        self.body.controls = [ft.Row([ft.Column([ft.Row([self.fields["title"]]), self.strip, self.holder], spacing=6, expand=True), self.panel],
                                     spacing=10, expand=True, vertical_alignment=ft.CrossAxisAlignment.STRETCH)]
        self.page.update()

    def can_set(self) -> bool:
        """The fields of the panel are lines of the front matter, which Markdown files have."""
        return bool(self.current) and self.current.lower().endswith(".md")

    def editor_bar(self):
        """The bar over the editor: back to the list at the left, saving and publishing at the right."""
        self.bar.visible = True
        self.bar.height, self.bar.bgcolor, self.bar.border = 40, "#ffffff", ft.Border(bottom=ft.BorderSide(1, LINE))
        self.bar.padding = ft.Padding(left=12, right=12, top=7, bottom=0)
        self.bar.content = ft.Row([
            self.link(t("to_products" if self.selling else "to_pages" if self.pages else "to_posts"), self.back_to_list),
            *([] if self.limited else [self.small_button(t("add_image"), self.do_add_image)]),
            *([self.small_button(t("add_block"), self.do_blocks)] if self.takes_blocks() else []),
            ft.Container(expand=True, content=self.hint),
            self.small_button(t("save_draft"), self.do_save_article),
            self.small_button(t("preview"), self.do_preview_article),
            *([] if self.limited else [self.blue_button(t("publish"), self.do_publish_article)]),
            self.small_button(t("panel"), self.do_panel)], spacing=6)

    async def do_panel(self, _e=None):
        self.panel_open = self.panel.visible = not self.panel.visible
        self.page.update()

    def panel_controls(self, art) -> list:
        """The panel at the right: the status, the date, the categories and the tags, in the order
        of WordPress."""
        w = PANEL_WIDTH - 26

        def head(key):
            return ft.Text(t(key), size=13, weight=ft.FontWeight.W_600, color=PAGE_INK)
        line = ft.Container(height=1, bgcolor=LINE, width=w)
        end = [line, self.link(t("history"), self.go_history_article),
               self.link(t("to_trash"), self.do_trash_current, TRASH_INK)]
        top = [head("panel_product" if self.selling else "panel_page" if self.pages else "panel_post")]
        if not self.can_set():
            return top + [ft.Text(t("meta_md_only"), size=12, color=QUIET)] + end
        f = self.fields
        f["status"] = ft.Dropdown(label=t("f_status"), width=w, dense=True, value="draft" if art.draft else "publish",
                                  on_select=self.on_field)
        self.note = ft.Text("", size=12, color=QUIET)
        out = top + [f["status"]]
        if not self.pages:
            f["date"] = self.field(t("f_date"), date_input(art.date), width=w, on_change=self.on_field)
            out.append(f["date"])
        out.append(self.note)
        if self.selling:
            out += [line, *self.product_fields(art, w)]
        works = memberapp.is_on(self.folder) and not self.selling
        if art.members or works:
            f["members"] = ft.Checkbox(label=t("f_members"), value=art.members, on_change=self.on_field)
            out.append(f["members"])
            if not works:
                out.append(ft.Text(t("members_off"), size=12, color=ft.Colors.ORANGE_800))
        if not self.pages:
            if art.author:
                out.append(ft.Text(f"{t('col_author')}: {art.author}", size=13))
            self.chosen = list(art.categories)
            # as in WordPress: the ones of this post first, and a new one at the top
            self.cat_names = self.chosen + [c for c in all_categories(ops.list_articles(self.folder, include_pages=False))
                                            if c not in self.chosen]
            self.cat_box = ft.Container(width=w)
            f["new_category"] = self.field(t("f_new_category"), "", width=w - 60, on_submit=self.do_add_category)
            f["tags"] = self.field(t("f_tags"), ", ".join(art.tags), width=w, on_change=self.on_field)
            self.fill_categories()
            out += [line, head("m_categories"), self.cat_box,
                    ft.Row([f["new_category"], self.small_button(t("add"), self.do_add_category)], spacing=6),
                    line, head("m_tags"), f["tags"]]
        f["summary"] = self.field(t("f_summary"), art.summary, width=w, multiline=True, min_lines=2, max_lines=5, on_change=self.on_field)
        self.image_link = art.image
        self.image_box = ft.Column([], spacing=6, width=w)
        self.fill_image()
        out += [line, f["summary"], line, head("f_image"), self.image_box, ft.Text(t("pd_image_help" if self.selling else "image_help"), size=12, color=QUIET)]
        self.fill_note()
        return out + [ft.Text(t("panel_help"), size=12, color=QUIET)] + end

    def fill_categories(self):
        def box(name):
            async def changed(e):
                if e.control.value and name not in self.chosen:
                    self.chosen.append(name)
                elif not e.control.value and name in self.chosen:
                    self.chosen.remove(name)
                await self.on_field()
            return ft.Checkbox(label=name, value=name in self.chosen, on_change=changed)
        names = self.cat_names
        self.cat_box.height = (40 * len(names) if len(names) <= 4 else 180) if names else 24     # 4 and a half: there is more
        self.cat_box.content = ft.Column([box(c) for c in names], spacing=0, scroll=ft.ScrollMode.AUTO) if names \
            else ft.Text(t("no_cats"), size=12, color=QUIET)

    def fill_image(self):
        """The featured picture in the panel, and what can be done with it."""
        links, shown = [self.small_button(t("pick_image"), self.do_pick_featured)], []
        if self.image_link:
            path = content.image_file(self.folder, self.current, self.image_link)
            links.append(self.link(t("drop_image"), self.do_drop_featured, TRASH_INK))
            data, name = b"", ft.Text(os.path.basename(path) or self.image_link, size=12, color=QUIET)
            if path:
                with open(path, "rb") as fh:
                    data = fh.read()
            w, h = content.picture_size(data)
            if w and h:         # as large as the panel, and not higher than 150
                scale = min((PANEL_WIDTH - 26) / w, 150 / h)
                w, h = round(w * scale), round(h * scale)
                shown = [cv.Canvas(width=w, height=h, shapes=[cv.Image(src=data, x=0, y=0, width=w, height=h)])]
            shown.append(name)
        self.image_box.controls = [*shown, ft.Row(links, spacing=12)]

    async def do_pick_featured(self, _e=None):
        r = await self.pick_image()
        if r:
            self.image_link = r["link"]
            self.fill_image()
            await self.on_field()

    async def do_drop_featured(self, _e=None):
        self.image_link = ""
        self.fill_image()
        await self.on_field()

    async def do_add_category(self, _e=None):
        field = self.fields["new_category"]
        for c in split_categories(field.value):
            if c not in self.cat_names:
                self.cat_names.insert(0, c)
            if c not in self.chosen:
                self.chosen.append(c)
        field.value = ""
        self.fill_categories()
        await self.on_field()

    def fill_note(self):
        """What the status and the date mean now, and the name of the status: 予約済み for a date to come."""
        f = self.fields
        state = panel_state(f["status"].value, "" if self.pages else f["date"].value,
                            _site.site_now(_site.load_settings(self.folder)), self.pages)
        f["status"].options = [] if self.limited else [
            ft.DropdownOption(key="publish", text=t("v_future" if state == "future" else "v_publish"))]
        f["status"].options.append(ft.DropdownOption(key="draft", text=t("v_draft")))
        self.note.value = t("limited_note") if self.limited else t("note_" + state) if state else ""
        if not self.pages:
            f["date"].error = None if state or f["status"].value == "draft" else t("err_date")

    async def on_field(self, _e=None):
        if "status" in self.fields:
            self.fill_note()
        self.dirty = True
        self.hint.value = t("unsaved")
        self.page.update()

    def make_doc(self):
        from officework.flet import Doc
        self.doc = Doc(src=os.path.join(self.folder, *self.current.split("/")), ribbon=True, expand=True,
                       history=False, on_change=self.on_doc_change)
        self.holder.content = self.doc

    async def on_doc_change(self, _e=None):
        if not self.dirty:
            self.dirty = True
            self.hint.value = t("unsaved")
            self.page.update()

    async def pick_image(self):
        """Asks for a picture and copies it into the site. Returns what `add_image` says, or None."""
        if self.doc is None or not self.current:
            return None
        if self.picker is None:
            self.picker = ft.FilePicker()       # a service is made inside the page's task
        files = await self.picker.pick_files(
            dialog_title=t("image_pick_title"), file_type=ft.FilePickerFileType.CUSTOM,
            allowed_extensions=sorted(ops.IMAGE_TYPES))
        if not files or not files[0].path:
            self.say(t("image_cancel"))
            return None
        ok, r = await self.work(t("p_image"), ops.add_image, self.folder, self.current, files[0].path,
                                None, ops.IMAGE_MAX_SIDE, False)
        return r if ok else None

    async def do_add_image(self, _e=None):
        """Asks for a picture, copies it into the site (`add_image`) and puts it into the
        document, after the block the cursor is in."""
        r = await self.pick_image()
        if not r:
            return
        try:
            await self.doc.insert_at_cursor(image_adoc(r))
        except Exception as e:  # the window reports its own failures
            self.say("", t("e_prefix") + ja(e))
            return
        # The document does not draw a picture put in this way until it reads the file again,
        # so the article is written (the same write as a save, nothing is sent) and opened again.
        if not await self.write_article():
            return
        self.make_doc()
        self.page.update()
        note = t("image_resized", n=ops.IMAGE_MAX_SIDE) if r["resized"] else ""
        self.say(" ".join(x for x in (t("image_done", name=os.path.basename(r["path"])), note) if x))

    async def back_to_list(self, _e=None):
        # what was typed is written into the file (not sent to the server) before the editor goes
        if self.doc is not None and not await self.write_article():
            return
        self.body.scroll = ft.ScrollMode.AUTO
        self.current = None
        self.doc = None
        self.show_list()

    def panel_changes(self) -> QuickChanges:
        """The fields of the editor that differ from what is in the file."""
        f = self.fields
        if not self.can_set():
            return QuickChanges()
        only = f["members"].value if "members" in f else None
        if self.pages:
            out = quick_changes(self.article, f["title"].value, [], [], "", f["status"].value, True, only,
                                f["summary"].value, self.image_link)
            if self.selling:
                data, wrong = self.product_changes()
                if wrong:
                    out.errors["product"] = "。".join(wrong)
                elif data:
                    out.values["product"] = data
            return out
        return quick_changes(self.article, f["title"].value, self.chosen, f["tags"].value, f["date"].value,
                             f["status"].value, members=only, summary=f["summary"].value, image=self.image_link)

    async def write_article(self) -> bool:
        """Writes the body (the document) and then the fields of the form into the file."""
        if self.doc is not None and self.current:
            try:
                await self.doc.save()
            except Exception as e:  # the window reports its own failures
                self.say("", t("e_prefix") + ja(e))
                return False
        if self.current:
            meta = self.panel_changes()
            for k in ("title", "date"):
                if k in self.fields:
                    self.fields[k].error = meta.errors.get(k)
            if meta.errors:
                if "date" in meta.errors or "product" in meta.errors:
                    self.panel.visible = True
                self.say("", " ".join(meta.errors.values()))
                return False
            if meta.values:
                ok, art = await self.work(self.words("p_save"), ops.set_article_meta, self.folder, self.current, **meta.values)
                if not ok:
                    return False
                self.article = art
                self.fields["title"].value = art.title
                self.make_doc()          # the document held the old front matter: read the file again
        self.dirty = False
        self.hint.value = ""
        self.page.update()
        return True

    async def ensure_name(self, then) -> bool:
        """The save needs the writer's name. Ask for it once, then do `then`."""
        try:
            if ops.writer(self.folder)["name"]:
                return True
        except SiteError:
            pass
        # the question takes the place of the editor: keep what was typed
        if self.current and self.doc is not None and not await self.write_article():
            return False
        self.pending = then
        self.show_name()
        return False

    def show_name(self):
        self.open_screen("", t("name_title"), nav=[(t("cancel"), self.after_cancel)])
        self.name_field = self.field(t("name_label"), "", width=320, autofocus=True)
        self.set_body(ft.Text(self.words("name_help")), self.name_field,
                      ft.Row([self.btn(t("name_ok"), self.do_name)]))

    async def go_profile(self, _e=None):
        """ユーザー > プロフィール: the name in the history, for this site on this PC."""
        self.open_screen("profile", t("m_profile"))
        try:
            name = ops.writer(self.folder)["name"]
        except SiteError:
            name = ""
        self.name_field = self.field(t("name_label"), name, width=320)
        self.set_body(ft.Text(self.words("name_help"), size=13), self.name_field,
                      ft.Row([self.btn(t("name_ok"), self.do_profile)]))

    async def do_profile(self, _e=None):
        name = (self.name_field.value or "").strip()
        if not name:
            self.say("", t("err_name"))
            return
        ok, _w = await self.work(t("p_load"), ops.set_writer, self.folder, name)
        if ok:
            self.refresh_who()
            self.say(t("profile_ok"))

    async def after_cancel(self, _e=None):
        self.pending = None
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()

    async def do_name(self, _e=None):
        name = self.name_field.value.strip()
        if not name:
            self.say("", t("err_name"))
            return
        ok, _w = await self.work(t("p_load"), ops.set_writer, self.folder, name)
        if not ok:
            return
        then, self.pending = self.pending, None
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()
        if then:
            await then()

    async def do_save_article(self, _e=None):
        if not await self.ensure_name(self.do_save_article):
            return
        if not await self.write_article():
            return
        await self.save_and_report(self.current)

    async def do_save(self, _e=None):
        """The save button of the bar at the top."""
        if not await self.keep_menu() or not await self.keep_form() or not await self.keep_plugin():
            return
        if not await self.ensure_name(self.do_save):
            return
        await self.save_and_report(None)

    async def save_and_report(self, stay):
        ok, r = await self.work(self.words("p_save"), ops.save_draft, self.folder)
        if not ok:
            return
        if r.status == "conflict":
            self.pending = ("save", stay)
            self.show_conflicts(r.conflicts)
            return
        if r.refused:
            self.show_refused(r.refused)
            return
        self.say(explain_save(r), "" if r.status in ("saved", "nothing") else explain_save(r))
        if not stay:
            self.show_list()
            self.say(explain_save(r), "" if r.status in ("saved", "nothing") else explain_save(r))

    # -- preview and publish --------------------------------------------------

    async def do_preview_article(self, _e=None):
        if not await self.write_article():
            return
        await self.show_preview(self.current, publish_after=False)

    async def do_publish_article(self, _e=None):
        if not await self.ensure_name(self.do_publish_article):
            return
        if not await self.write_article():
            return
        await self.show_preview(self.current, publish_after=True)

    async def do_publish_site(self, _e=None):
        if not await self.keep_menu() or not await self.keep_form() or not await self.keep_plugin():
            return
        if not await self.ensure_name(self.do_publish_site):
            return
        await self.show_preview(None, publish_after=True)

    async def show_preview(self, rel: str | None, publish_after: bool):
        self.clear_preview()
        ok, r = await self.work(t("p_preview"), ops.preview, self.folder, rel)
        if not ok:
            return
        self.preview_out = r["out"]
        back = self.open_article_cb(rel) if rel and self.current else self.go_list
        self.open_screen("", t("preview_title"), nav=[(t("back"), back)])
        text = ""
        if r["page"] and os.path.isfile(r["page"]):
            with open(r["page"], encoding="utf-8", errors="replace") as fh:
                text = page_text(fh.read())
        items = [ft.Text(t("preview_pages", n=len(r["built"])))]
        if r["draft"]:
            items.append(ft.Text(t("publish_draft" if publish_after and rel and rel.lower().endswith(".md") else "preview_draft"),
                                 color=ft.Colors.ORANGE_800))
        if r["members"]:
            items.append(ft.Text(t("preview_members"), size=12, color=QUIET))
        if r.get("scheduled"):
            items.append(ft.Text(t("preview_scheduled"), color=ft.Colors.ORANGE_800))
        if r["broken_links"]:
            items.append(ft.Text(t("preview_broken", n=len(r["broken_links"])), color=ft.Colors.ORANGE_800))
        for w in r["warnings"][:5]:
            items.append(ft.Text(ja(w), size=12, color=ft.Colors.ORANGE_800))
        row = []
        if r["page"]:
            row.append(self.btn(t("open_browser"), lambda e, p=r["page"]: self.open_browser(p)))
        if publish_after:
            row.append(self.btn(t("do_publish"), self.later(self.do_publish_now, rel)))
        items.append(ft.Row(row))
        items.append(ft.Text(t("preview_text"), size=12, color=ft.Colors.GREY_700))
        items.append(ft.Container(padding=10, width=min(760, self.room()), border=ft.Border.all(1, ft.Colors.GREY_400),
                                  content=ft.Text(text, selectable=True)))
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*items)

    def open_article_cb(self, rel):
        async def go(_e=None):
            self.body.scroll = ft.ScrollMode.AUTO
            await self.open_article(rel)
        return go

    def open_browser(self, path: str):
        webbrowser.open(pathlib.Path(path).absolute().as_uri())

    def clear_preview(self):
        if self.preview_out:
            shutil.rmtree(self.preview_out, ignore_errors=True)
        if self.sample_out:
            shutil.rmtree(self.sample_out, ignore_errors=True)
        self.preview_out = self.sample_out = None

    async def do_publish_now(self, rel):
        # asked first: the draft mark below must stay when the server is going to refuse
        ok, why = await self.work(t("p_publish"), ops.publish_refusal, self.folder)
        if not ok:
            return
        if why:
            self.say("", t("no_publish", why=why))
            return
        # publishing a draft makes it a published post, as the button of WordPress does
        if rel and rel == self.current and self.article.draft and self.can_set():
            ok, art = await self.work(t("p_publish"), ops.set_article_meta, self.folder, rel, draft=False)
            if not ok:
                return
            self.article = art
        ok, r = await self.work(t("p_publish"), ops.publish, self.folder)
        if not ok:
            return
        if r.status == "conflict" and r.save:
            self.pending = ("publish", rel)
            self.show_conflicts(r.save.conflicts)
            return
        self.clear_preview()
        if r.status == "needs_name":
            self.pending = lambda: self.do_publish_now(rel)
            self.show_name()
            return
        if r.save and r.save.refused:
            self.show_refused(r.save.refused)
            return
        good = r.status == "published"
        if good and r.target == "export":
            self.show_exported(r)
            return
        self.show_list()
        self.say(explain_publish(r) if good else "", "" if good else explain_publish(r))

    def show_exported(self, r):
        """The edition of the Store: the site is in a folder, and the writer publishes it on the page of Cloudflare."""
        self.current = self.doc = None
        self.open_screen("", t("x_title"), nav=[(t("to_posts"), self.go("posts"))])
        self.say(t("x_done", articles=r.articles, pages=r.pages))
        steps = [t("x_1"), t("x_2", project=_site.load_settings(self.folder).cloudflare_project.strip()), t("x_3"), t("x_4")]
        self.set_body(
            *[ft.Text(ja(w), size=13, color=ft.Colors.ORANGE_800) for w in r.warnings[:5]],
            self.white_box([
                ft.Text(t("x_folder"), size=13, weight=ft.FontWeight.W_600),
                ft.Text(r.folder, size=13, selectable=True),
                ft.Row([self.blue_button(t("x_open"), self.later(self.do_open_folder, r.folder)),
                        self.small_button(t("p2_open"), self.do_open_cloudflare)], spacing=10)]),
            self.white_box([ft.Text(t("x_steps"), size=13, weight=ft.FontWeight.W_600)]
                           + [ft.Text(f"{i}. {x}", size=13) for i, x in enumerate(steps, 1)]))

    async def do_open_folder(self, folder: str):
        try:
            open_folder(folder)
        except OSError:
            self.say("", t("x_open_failed"))
            self.page.update()

    # -- changes that the server refuses from a contributor ----------------------

    def show_refused(self, refused: list):
        """What could not be sent, and one button that takes it back: without it every later save
        would be refused too."""
        self.current = self.doc = None
        self.open_screen("", t("refused_title"), nav=[(t("back"), self.go_list)])
        self.say("")
        there = {p for p in (x.path for x in refused) if ops.on_server(self.folder, p)}
        items = [ft.Text(t("refused_help"))]
        for x in refused:
            what = "undo_draft" if x.kind == "draft" else "undo_server" if x.path in there else "undo_remove"
            items.append(ft.Column([ft.Text(ja(x.reason), size=13, weight=ft.FontWeight.W_600),
                                    ft.Text(t(what), size=13, color=QUIET)], spacing=2))
        self.set_body(*items, ft.Row([self.btn(t("undo_do"), self.later(self.do_undo, [x.path for x in refused]))]))

    async def do_undo(self, paths: list):
        ok, _r = await self.work(t("p_undo"), ops.undo_refused, self.folder, paths)
        if not ok:
            return
        self.show_list()
        self.say(t("undo_ok"))

    # -- a conflict ------------------------------------------------------------

    def show_conflicts(self, conflicts: list):
        self.conflicts = conflicts
        self.picks = {c.path: [None] * pick_slots(c) for c in conflicts}
        self.open_screen("", t("conflict_title"), nav=[(t("cancel"), self.after_conflict_cancel)])
        self.say("")
        items = [ft.Text(t("conflict_help"))]
        for c in conflicts:
            items.append(ft.Text(c.path, weight=ft.FontWeight.W_600))
            fmt = source_format(c.path) if not c.binary else ""
            self.sides: list = []              # (rendered, raw) controls of this file
            if fmt:
                items.append(ft.Checkbox(label=t("raw_" + fmt), value=False,
                                         on_change=self.on_raw(self.sides)))
            if c.hunks:
                for i, h in enumerate(c.hunks):
                    shown = fmt and not (fmt == "md" and hunk_in_front_matter(c.merged, i))
                    items.append(self.hunk_card(c, i, h["ours"], h["theirs"], t("place", i=i + 1),
                                                fmt if shown else ""))
            else:
                note = t("kind_binary") if c.binary else t("kind_" + c.kind) if ("kind_" + c.kind) in T else ""
                items.append(self.hunk_card(c, 0, c.ours or "", c.theirs or "", note, fmt))
        items.append(ft.Row([self.btn(t("continue"), self.do_resolve)]))
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*items)

    def on_raw(self, sides: list):
        """The check box that shows the pieces of a file as they are written (or rendered)."""
        def changed(e):
            raw = bool(e.control.value)
            for rendered, plain in sides:
                rendered.visible, plain.visible = not raw, raw
            self.page.update()
        return changed

    def hunk_card(self, c, index, ours: str, theirs: str, caption: str, fmt: str = ""):
        """One disputed place: both sides side by side, the radio buttons under them. With `fmt`
        ("md" or "adoc") each side is shown as it will look on the page (the written form is one
        check box away); without it the text is shown as it is."""
        def box(label, text):
            plain = ft.Text(text if text else t("empty_side"), selectable=True, visible=not (fmt and text))
            body = [ft.Text(label, size=12, weight=ft.FontWeight.W_600), plain]
            if fmt and text:
                md = ft.Markdown(rendered_markdown(text, fmt), selectable=True,
                                 extension_set=ft.MarkdownExtensionSet.GITHUB_WEB)
                body.insert(1, md)
                self.sides.append((md, plain))
            return ft.Container(expand=True, padding=8, border=ft.Border.all(1, ft.Colors.GREY_400),
                                content=ft.Column(body, spacing=2))

        def chosen(e, path=c.path, i=index):
            self.picks[path][i] = e.control.value

        radios = [ft.Radio(value=o, label=t(o)) for o in pick_options(c)]
        return ft.Column([ft.Text(caption, size=12) if caption else ft.Container(),
                          ft.Row([box(t("ours"), ours), box(t("theirs"), theirs)], spacing=8),
                          ft.RadioGroup(content=ft.Row(radios), on_change=chosen)], spacing=4)

    async def do_resolve(self, _e=None):
        try:
            choices = conflict_choices(self.conflicts, self.picks)
        except ValueError as e:
            self.say("", ja(e))
            return
        ok, r = await self.work(t("p_resolve"), ops.resolve_conflicts, self.folder, choices)
        if not ok:
            return
        if r.status == "conflict":
            self.show_conflicts(r.conflicts)
            return
        then, self.pending = self.pending, None
        if r.refused:
            self.show_refused(r.refused)
            return
        if r.status not in ("saved", "nothing"):
            self.show_list()
            self.say("", explain_save(r))
            return
        if then and then[0] == "publish":
            await self.do_publish_now(then[1])
            return
        stay = then[1] if then else None
        if stay:
            await self.open_article(stay)
        else:
            self.show_list()
        self.say(explain_save(r))

    async def after_conflict_cancel(self, _e=None):
        self.pending = None
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()

    # -- history ----------------------------------------------------------------

    async def go_history(self, _e=None):
        await self.show_history(None, whole=True)

    async def go_history_article(self, _e=None):
        if self.doc is not None and not await self.write_article():
            return
        await self.show_history(self.current, whole=False)

    async def show_history(self, path: str | None, whole: bool):
        ok, entries = await self.work(t("p_history"), ops.history, self.folder, None if whole else path)
        if not ok:
            return
        nav = [(t("history_site"), self.later(self.show_history, path, True)),
               (t("history_article"), self.later(self.show_history, path, False)),
               (t("back"), self.back_from_history)] if path else []
        self.open_screen("" if path else "history", t("history_title"), nav=nav)
        rows = history_rows(entries)
        tiles = [ft.ListTile(title=ft.Text(m or "(説明なし)"), subtitle=ft.Text(f"{d}  {who}"),
                             trailing=ft.Container(width=260, content=ft.Text(
                                 files, size=11, color=ft.Colors.GREY_700)), dense=True)
                 for d, who, m, files in rows]
        if path and not whole:          # one article: each version can be compared and taken back
            tiles = [ft.Column([tile, ft.Row([
                self.btn(t("compare"), self.later(self.show_diff, path, e["commit"])),
                self.btn(t("go_back"), self.later(self.do_revert, path, e["commit"]))])], spacing=0)
                for tile, e in zip(tiles, entries)]
        if not tiles:
            tiles = [ft.Container(padding=16, content=ft.Text(t("no_history")))]
        self.body.scroll = None
        self.body.controls = [ft.Container(expand=True, border=ft.Border.all(1, ft.Colors.GREY_400),
                                           content=ft.ListView(controls=tiles, expand=True, spacing=0))]
        self.page.update()

    async def show_diff(self, path: str, commit: str):
        ok, r = await self.work(t("p_diff"), content.diff, self.folder, path, commit)
        if not ok:
            return
        self.open_screen("", t("diff_title"), nav=[(t("back"), self.later(self.show_history, path, False))])

        def box(label, text):
            return ft.Container(expand=True, padding=8, border=ft.Border.all(1, ft.Colors.GREY_400),
                                content=ft.Column([ft.Text(label, size=12, weight=ft.FontWeight.W_600),
                                                   ft.Text(text or t("empty_side"), selectable=True)], spacing=2))

        items = [ft.Row([box(t("diff_old"), p["old"]), box(t("diff_new"), p["new"])], spacing=8)
                 for p in r["parts"] if p["kind"] != "same"]
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*(items or [ft.Text(t("diff_none"))]))

    async def do_revert(self, path: str, commit: str):
        if not await self.ensure_name(lambda: self.do_revert(path, commit)):
            return
        ok, r = await self.work(t("p_revert"), content.restore_version, self.folder, path, commit)
        if not ok:
            return
        self.body.scroll = ft.ScrollMode.AUTO
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()
        self.say(t("reverted_ok"))

    # -- pictures ---------------------------------------------------------------

    async def go_images(self, _e=None):
        ok, items = await self.work(t("p_load"), content.list_images, self.folder)
        if not ok:
            return
        self.open_screen("library", t("m_library"))
        tiles = []
        for i in items:
            use = t("used_by", names=", ".join(i["used_by"])) if i["used_by"] else \
                t("used_design") if i["in_design"] else t("not_used")
            tiles.append(ft.ListTile(title=ft.Text(i["path"]), subtitle=ft.Text(use), dense=True))
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*(tiles or [ft.Text(t("no_images"))]))

    async def back_from_history(self, _e=None):
        self.body.scroll = ft.ScrollMode.AUTO
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()


def windows_language() -> str:
    """The display language of Windows, in the form of LANG ("ja_JP"); "" when it is not known."""
    import ctypes
    import locale
    return locale.windows_locale.get(ctypes.windll.kernel32.GetUserDefaultUILanguage(), "")


@contextlib.contextmanager
def window_for_windows():
    """Two things that aiseed office does not do by itself on Windows (0.1.0-alpha.24). Its
    program is a console program, so that a black window opens beside its own; and its language is
    the one of LANG, which Windows does not have, so that the editor is in English on every PC."""
    if os.name != "nt":
        yield
        return
    start = asyncio.create_subprocess_exec

    async def create(*args, env=None, **kw):
        env = dict(os.environ if env is None else env)
        if not any(env.get(k) for k in ("LC_ALL", "LC_MESSAGES", "LANG")):
            language = windows_language()
            if language:
                env["LANG"] = language
        return await start(*args, env=env, **{**_site.NO_CONSOLE, **kw})

    asyncio.create_subprocess_exec = create     # `officework.flet.run` starts the window with it
    try:
        yield
    finally:
        asyncio.create_subprocess_exec = start


def run_app(folder: str | None = None):
    """Starts the app in the aiseed office window."""
    global cv, ft
    import flet as _ft
    import flet.canvas as _cv
    ft, cv = _ft, _cv
    from officework import flet as ow

    async def main(page):
        await SiteApp(page, folder).start()

    with window_for_windows():
        ow.run(main)


def main(argv: list | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    if argv and argv[0] in ("-h", "--help"):
        print("usage: officepress app [folder]\n\n"
              "The site app, in the aiseed office window. Without a folder, the app opens the current\n"
              "folder, the site used last or ~/サイト, whichever is a site, and starts at the\n"
              "first setup if none is.")
        return 0
    from officework import app as window
    edition.use_own_office()
    if not window._exe():
        show_problem(no_window())
        return 1
    folder = argv[0] if argv else start_folder()
    try:
        run_app(folder)
    except SystemExit as e:     # `officework.flet.run`: aiseed office or a library is missing
        if not isinstance(e.code, str):
            raise
        show_problem(e.code)
        return 1
    except Exception as e:
        if sys.stderr is not None:      # a terminal or the log of the desktop gets the traceback
            raise
        show_problem(f"{edition.NAME} を続けられませんでした。\n\n{type(e).__name__}: {e}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
