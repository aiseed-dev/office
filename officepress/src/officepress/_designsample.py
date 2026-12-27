"""The sample site that the design preview and the design check build.

The articles are written for looking at a design: a list, a table, a quote, code, a
picture, a long title, and articles in a few categories over two years. The site folder
of the user is never read for them and never written."""
import os

SETTINGS = (
    'タイトル = "サンプルサイト"\n'
    '説明 = "これは見た目を確かめるための、サンプルのサイトです。"\n'
    'URL = "https://example.com/"\n'
    'ヘッダー = "サンプルの見出しの文です。"\n'
    'フッター = "© サンプルサイト"\n'
    "トップの記事数 = 5\n\n"
    '[メニュー]\n"ホーム" = "index.html"\n"記事一覧" = "archive.html"\n"会社概要" = "会社概要.md"\n'
    '"お問い合わせ" = "お問い合わせ.md"\n\n'
    '[メニュー.会社概要]\n"基本の情報" = "会社概要.md#基本の情報"\n"事業の内容" = "会社概要.md#事業の内容"\n\n'
    '[メニュー2]\n"会社概要" = "会社概要.md"\n"お問い合わせ" = "お問い合わせ.md"\n'
)

# every mark of a design has something to show
PLUGINS = {"プラグイン/目次.toml": "使う = true\n", "プラグイン/関連記事.toml": "使う = true\n"}

PICTURE = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="640" height="300" viewBox="0 0 640 300">'
    '<rect width="640" height="300" fill="#dbe7ef"/><circle cx="500" cy="90" r="50" fill="#f2b84b"/>'
    '<path d="M0 300 L170 120 L290 240 L400 150 L640 300 Z" fill="#5f8aa3"/></svg>\n'
)

PAGES = {
    "会社概要.md": "---\ntitle: 会社概要\n---\n"
                  "サンプル商事株式会社は、書類の仕事を楽にする道具を作っています。\n\n"
                  "## 基本の情報\n\n| 項目 | 内容 |\n|---|---|\n| 名前 | サンプル商事株式会社 |\n"
                  "| 設立 | 2001年4月 |\n| 所在地 | 東京都千代田区 |\n\n"
                  "## 事業の内容\n\n- 文書の道具の開発\n- 導入の相談\n- 使い方の講習\n",
    "お問い合わせ.md": "---\ntitle: お問い合わせ\n---\n"
                    "ご相談は、メールでお送りください。\n\n"
                    "> 返事は、2 営業日以内にお送りします。\n",
    "記事/2026/2026-12-18-年末年始の営業日について.md":
        "---\ntitle: 年末年始の営業日について\ndate: 2026-12-18\ncategory: [お知らせ]\n---\n"
        "年末年始の営業日をお知らせします。\n\n"
        "| 日 | 営業 |\n|---|---|\n| 12月28日 | 営業 |\n| 12月29日から1月3日 | 休み |\n| 1月4日 | 営業 |\n\n"
        "休み中のお問い合わせは、1月4日以降にお返事します。\n",
    "記事/2026/2026-12-10-新しい書き方の紹介.md":
        "---\ntitle: 新しい書き方の紹介\ndate: 2026-12-10\ncategory: [技術, お知らせ]\ntags: [書き方, 入門]\n---\n"
        "文書を、普通の文章で書く方法を紹介します。\n\n"
        "## 見出しと箇条書き\n\n- 見出しは行の頭に # を付けます\n- 箇条書きは行の頭に - を付けます\n\n"
        "## 例\n\n```\n# 見出し\n本文です。\n```\n\n"
        "> 書くときは、見た目を考えません。\n\n### 次の手順\n\nまず試してみてください。\n",
    "記事/2026/2026-11-25-冬の使い方のご案内.md":
        "---\ntitle: 冬の使い方のご案内\ndate: 2026-11-25\ncategory: [暮らし]\n---\n"
        "寒い季節に、部屋を暖かく保つ工夫を集めました。\n\n"
        "1. 窓に断熱のシートを貼ります。\n2. 床に敷物を敷きます。\n3. 空気を回します。\n",
    "記事/2026/2026-10-03-秋の写真.md":
        "---\ntitle: 秋の写真\ndate: 2026-10-03\ncategory: [暮らし]\ntags: [写真]\nimage: ../../画像/sample.svg\n---\n"
        "散歩の途中で撮った写真です。\n\n![秋の山](../../画像/sample.svg)\n\n"
        "写真は、幅が狭い画面でも、はみ出さずに小さくなります。\n",
    "記事/2026/2026-02-14-題名がとても長い記事の見え方を確かめるための、長い題名の例.md":
        "---\ntitle: 題名がとても長い記事の見え方を確かめるための、長い題名の例\ndate: 2026-02-14\n"
        "category: [技術]\n---\n"
        ""
        "長い題名が、2 行以上になったときの見え方を確かめます。\n\n"
        "本文も長くして、行の折り返しと行間を確かめます。日本語の文章は、句読点の位置で折り返されます。"
        "読みやすい行の長さは、1 行に 30 字から 40 字ほどと言われています。\n",
    "記事/2025/2025-09-01-去年のお知らせ.md":
        "---\ntitle: 去年のお知らせ\ndate: 2025-09-01\ncategory: [お知らせ]\n---\n"
        "前の年の記事です。記事一覧では、年ごとに分かれます。\n",
}


def write_sample(dest: str) -> None:
    """Writes the sample site into the folder `dest` (made if it is not there)."""
    os.makedirs(dest, exist_ok=True)
    with open(os.path.join(dest, "サイト.toml"), "w", encoding="utf-8", newline="\n") as f:
        f.write(SETTINGS)
    for rel, text in {**PAGES, **PLUGINS}.items():
        path = os.path.join(dest, *rel.split("/"))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
    os.makedirs(os.path.join(dest, "画像"), exist_ok=True)
    with open(os.path.join(dest, "画像", "sample.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(PICTURE)
