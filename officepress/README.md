# aiseed press

An app to write, manage and publish a website. One person can publish from the PC to Cloudflare Pages without a server, and a team can share the site on its own web server. aiseed press builds a site from a folder of Markdown, AsciiDoc and HTML pages (the common header and menu, the front page, one page per category, the archive and an RSS feed), and it has an app to manage the site: new articles, drafts, conflicts, pictures, history, sharing over ssh and git, and publishing to a folder of a server or to Cloudflare Pages.

The pages are written in aiseed office or in any editor. The engine that turns them into HTML is [officework](https://github.com/aiseed-dev/office).

日本語: Web サイトを書いて、管理して、公開するアプリです。1 人なら、サーバーなしで PC から Cloudflare Pages に公開できます。チームなら、自分たちの Web サーバーで共有できます。Markdown、AsciiDoc、HTML のページを入れたフォルダーからサイトを作り、書く人のための管理アプリ(記事、下書き、衝突、画像、履歴、ssh と git での共有、公開)を持ちます。

## Install

Debian and Ubuntu (amd64), on a PC where aiseed office is installed from its `.deb`:

    sudo apt update
    sudo apt install aiseed-press

Then start aiseed press from the menu of the desktop. On a server, the `.deb` of the [Releases page](https://github.com/aiseed-dev/office/releases) is enough: `sudo apt install --no-install-recommends ./aiseed-press_<version>_amd64.deb`.

macOS (Apple silicon), with [Homebrew](https://brew.sh):

    brew install --cask aiseed-dev/tap/aiseed-office aiseed-dev/tap/aiseed-press

Windows (64-bit): open `aiseed-press-<version>-windows-x86_64-setup.exe` of the [Releases page](https://github.com/aiseed-dev/office/releases). It brings Python, `git` and aiseed office, and needs no administrator rights. It is not signed, so Windows asks first: *More info*, then *Run anyway*.

aiseed press is not on PyPI. For the other systems the wheel is on the Releases page (Python 3.10 or later, `git`, `ssh` and aiseed office are needed too):

    pip install "officepress[app,cloudflare] @ file:///<path of the wheel>"

## Use

    officepress app                # the app (the site used last)
    officepress build ~/site       # writes ~/site/公開/
    officepress --help             # every command (they all have --json)

The app runs in the aiseed office window.

## Manuals

[English](https://github.com/aiseed-dev/office/blob/main/officepress/docs/en/site-manual.adoc) / [日本語](https://github.com/aiseed-dev/office/blob/main/officepress/docs/ja/site-manual.adoc)

Licence: AGPL-3.0-or-later.
