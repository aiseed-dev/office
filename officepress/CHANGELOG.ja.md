# OfficePress の変更点

元は英語版([CHANGELOG.md](https://github.com/aiseed-dev/office/blob/main/officepress/CHANGELOG.md))です。こちらは日本語訳です。

## 0.1.0a1(まだ出していません)

最初の版です。officework のサイトの機能(`officework.site`。一度も出していません)を、別のアプリとしてここに移しました。aiseed office は Markdown、HTML、AsciiDoc の編集を受け持ち、OfficePress はサイトを作り、管理し、公開します。officework 0.18 以上が要ります。

* OfficePress は、Markdown、AsciiDoc、HTML のページを入れたフォルダーから、共通のヘッダーとメニュー、トップページ、カテゴリーごとのページ、記事の一覧、RSS を作ります。作るたびに同じ内容になるので、SFTP で上げて比べられます。
* OfficePress が、フォルダー デザイン/ からページの見た目を読むようにしました。{本文}、{メニュー}、{記事.題名} のような印を書いた HTML の元を使います(群の印を囲む部分が、記事の数だけ繰り返されます)。CSS と画像は出力に写します。知らない印は、書いたまま残して報告に出します。
* サイトを管理するアプリの操作を、Python とコマンドで使えるようにしました。新しい記事(ファイル名と front matter は決まりどおり)、一覧、下書きで保存(サーバーの変更を取り込みます。衝突したときは両方の文を返し、選んだ後に続けます)、サーバーへの公開(ssh を使います。公開先はサーバーのフォルダーか、追加の部品 `officepress[cloudflare]` を入れた Cloudflare Pages です)、履歴、最初の準備(鍵、サーバーのリポジトリー、写し)です。どのコマンドにも `--json` があります。
* サイトを管理するアプリを追加しました(`python -m officepress app`)。aiseed office のウィンドウで動く Flet のプログラムです。最初の準備の案内、記事の一覧、新しい記事、題名・日付・カテゴリー・下書きの欄を持つ編集画面、公開の前の確認、同じ所を直したときの選択、履歴があります。新しい操作 `set_article_meta`、`preview`、`host_fingerprint`(コマンドは `meta` と `preview`)は、Python とコマンドからも使えます。鍵のパスフレーズは引数にせず、ssh の askpass とパイプで ssh-keygen に渡します。保存のとき、編集中のロックのファイルと `.jo-history` は記録しなくなりました。新しい手引きとして、サイトの手引きを足しました。
* 同じ所が直されたときの画面で、左右の文を、ページに出る見た目で表示します。太字、リンク、リスト、見出しが見えます。Markdown でも AsciiDoc でも同じです。チェックを入れると、書いたままの記号で見られます。
* サイトのアプリの編集画面に「画像を入れる」を追加しました。Python の `site.add_image` と、コマンド `python -m officepress image` でも使えます。画像は `画像/<年>/<記事のファイル名>-<番号>.<種類>` に写し、記事からリンクします。Pillow があるときは、長い辺が 1600 ピクセルより大きい画像を、1600 ピクセルに小さくします。
* 書く人の鍵に、`authorized_keys` で決まったコマンドを付けました(`restrict,command="python3 -m officepress shell <ID> --repo <リポジトリー>"`)。`officepress shell` は、サイトのリポジトリーの `git-receive-pack` と `git-upload-pack`、アプリの少数の操作(`officepress-check`、`officepress-whoami`、`officepress-setup-server`、`officepress-publish`)だけを動かし、ほかは断ります。サーバーは、どの鍵で送られたかが分かります。新しい操作 `add_writer` とコマンド `add-writer`(`--json`、`--record`、`--append-to` があります)は、その行と、書く人の一覧(bare のリポジトリーの隣の `<リポジトリー>.書く人.toml`。名前、メール、役割、鍵の指紋)を作ります。`setup-server` が `pre-receive` のフックを入れ、作った人か記録した人が鍵の書く人と違う送り方を断ります。強制の送りとブランチの削除も断ります。断られた保存の状態は、新しい `refused` です。最初の準備は、サーバーの一覧の名前とメールアドレスを書く人に設定します。
* 予約公開を追加しました。`site.build(folder, out=None, now=None)` と `site.scan` が、作る時刻(`now`。既定は今の時刻で、時差の無い時刻は `時差` のサイトの地方時として扱います)を受け取ります。下書きでなく、日付が `now` より 60 秒以上先の記事は、サイトから外し、`Report.scheduled` に載せます。`Report.next_scheduled` は、その中でいちばん近い日付です(WordPress の決まりと同じで、59 秒先は公開、1000 万秒先は予約です)。同じフォルダーと同じ `now` からは、同じバイトができます。記事の一覧に「予約」の印が出ます(`Article.scheduled`)。「ページを見る」は、予約の記事を日付になったときの見た目で出します。`serve_publish` と、コマンドの `build`、`serve-publish` に `--now` があります。`serve-publish --if-due` はタイマー用で、予約の日付が来たときだけ、作業コピーをそのまま公開します。サイトの手引きに、systemd のタイマーの例があります。
