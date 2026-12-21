# Changes in OfficePress

日本語: [CHANGELOG.ja.md](https://github.com/aiseed-dev/office/blob/main/officepress/CHANGELOG.ja.md)

## 0.1.0a1 (not released yet)

The first version. The website features of officework (`officework.site`, which was never released) moved here and became a separate product: aiseed office edits Markdown, HTML and AsciiDoc, and OfficePress builds, manages and publishes the site. It needs officework 0.18 or later.

* OfficePress builds a website from a folder of Markdown, AsciiDoc and HTML pages: the common header and menu, the front page, one page per category, the archive and an RSS feed. The output is the same bytes every time, so it can be uploaded with SFTP and compared.
* OfficePress reads the page design from a folder デザイン/: HTML templates with marks such as {本文}, {メニュー} and {記事.題名} (a part around a group mark repeats per article), plus CSS and pictures that are copied to the output. A mark the build does not know is left as written and listed in the report.
* The operations of the site app in Python and on the command line: new article (file name and front matter by a fixed rule), list, save a draft (merge with the server's changes, conflicts returned with both texts, then resolved), publish through the server over ssh (a folder of the server, or Cloudflare Pages with the optional `officepress[cloudflare]`), history, and first setup (key, server repository, clone). Every command has `--json`.
* The site app (`python -m officepress app`). It is a Flet program in the aiseed office window with a first-setup guide, an article list, a new-article form, an editor with fields for the title, date, categories and draft, a check before publishing, a screen to choose between two edits of the same lines, and the history. The new operations `set_article_meta`, `preview` and `host_fingerprint` (commands `meta` and `preview`) are in Python and on the command line too. A key passphrase is passed to ssh-keygen through ssh's askpass and a pipe, never as an argument. A save no longer records editor lock files and `.jo-history`. New manual: the site manual.
* The screen for two edits of the same lines shows both sides as they look on the page (bold, links, lists and headings, in Markdown and AsciiDoc). A check box shows the text as written.
* The editor of the site app has 画像を入れる (insert a picture), also as `site.add_image` in Python and the command `python -m officepress image`. The picture is copied to `画像/<year>/<article file name>-<n>.<type>` and linked from the article. When Pillow is installed, a picture longer than 1600 pixels is made smaller to 1600 pixels on its long side.
