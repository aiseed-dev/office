# OfficePress

A website with writers. OfficePress builds a site from a folder of Markdown, AsciiDoc and HTML pages (the common header and menu, the front page, one page per category, the archive and an RSS feed), and it has an app to manage the site: new articles, drafts, conflicts, pictures, history, sharing over ssh and git, and publishing to a folder of a server or to Cloudflare Pages.

The pages are written in aiseed office or in any editor. The engine that turns them into HTML is [officework](https://github.com/aiseed-dev/office).

日本語: Markdown、AsciiDoc、HTML のページを入れたフォルダーからサイトを作り、書く人のための管理アプリ(記事、下書き、衝突、画像、履歴、ssh と git での共有、公開)を持ちます。

## Install

    pip install officepress
    pip install "officepress[app]"          # the site app (Flet)
    pip install "officepress[cloudflare]"   # publishing to Cloudflare Pages (on the server)

## Use

    python -m officepress build ~/site      # writes ~/site/公開/
    python -m officepress app ~/site        # the site app
    python -m officepress --help            # every command (they all have --json)

or `officepress ...`. The app runs in the aiseed office window.

## Manuals

[English](https://github.com/aiseed-dev/office/blob/main/officepress/docs/en/site-manual.adoc) / [日本語](https://github.com/aiseed-dev/office/blob/main/officepress/docs/ja/site-manual.adoc)

Licence: AGPL-3.0-or-later.
