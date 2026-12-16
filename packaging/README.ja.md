# 包み方と、試し方

## Mac で入れる(.dmg)

1. `.dmg` をダブルクリックして開きます。
2. 開いた窓の `aiseed office.app` を、同じ窓にある「Applications」へドラッグします。
3. アプリケーションフォルダの aiseed office を開きます。署名と公証が付いているので、そのまま開けます。

Finder で見つからないときは、Spotlight(⌘ + スペース)で「aiseed office」と打ってください。

終了は ⌘Q か、メニューバーの「aiseed office」→「終了」です。窓を閉じても終わります。

Python のマクロは、この `.dmg` の `plugins` フォルダの見本を `~/.config/aiseed-office/plugins/` にコピーして、aiseed office を開き直します(下の「Python のマクロを試す」)。

## Windows で入れる(setup.exe)

`setup.exe` を実行します。管理者権限は要りません。署名がまだ無いので「Windows によって PC が保護されました」が出ます。**詳細情報 → 実行** で進めます。

## Linux で入れる

### 作る

```
packaging/make-linux.sh            # tar.gz と .deb
```

出来上がりは `packaging/out/` に置かれます(git には入れません)。

大きさの目安(0.1.0-alpha.1):

| 形 | 大きさ | 中身 |
|---|---|---|
| tar.gz | 47MB | aiseed office・見本の .py・手引き4冊 |
| .deb | 34MB | 同じ物を /opt/aiseed-office へ。`aiseed-office` で起動 |

### 試す

**tar.gz(入れずに試す)**

```
tar xzf aiseed-office-0.1.0-alpha.1-linux-x86_64.tar.gz
cd aiseed-office-0.1.0-alpha.1-linux-x86_64
./aiseed-office              # 空の画面で始める
./aiseed-office 台帳.xlsx    # ファイルを開く
```

表と文書は同じウィンドウのタブで開きます。ファイルを続けて渡しても、
ウィンドウは増えずにタブが増えます。

**.deb(入れて試す)**

```
sudo dpkg -i aiseed-office_0.1.0-alpha.1_amd64.deb
sudo apt-get -f install     # 足りない物があれば
aiseed-office
```

アプリの一覧にも出ます(Office の下)。消すときは `sudo apt remove aiseed-office`。

## Python のマクロを試す

見本を置き場にコピーして、aiseed office を開き直します。

```
mkdir -p ~/.config/aiseed-office/plugins
cp share/aiseed-office/plugins/*.py ~/.config/aiseed-office/plugins/     # tar.gz の場合
cp /opt/aiseed-office/share/aiseed-office/plugins/*.py ~/.config/aiseed-office/plugins/   # .deb の場合
```

セルに打ってみてください:

```
=税込(1000)          → 1100
=合計(A1:A10)        → 範囲をまとめて
```

**Python は同梱していません。** 使う物は選べます。

既定は**開いているフォルダの `.venv`** です(エディタと同じ作法)。
別の物にしたいときは、ファイル > 詳細設定 の「Python の場所」を押して
ください。この機械で見つかった物(`.venv` / uv / conda / pyenv / 機械の
`python3`)が並ぶので、選ぶだけです。

matplotlib や polars を使う仕事は、選んだ環境にそれらが入っている必要が
あります(`pip install polars matplotlib`)。

## マクロが「サンドボックスが止められています」と言うとき

**Ubuntu 24.04 以降で、`.deb` を使わずに置いた場合**に出ます。

マクロは bubblewrap のサンドボックスの中で走ります。Ubuntu 24.04 から
`kernel.apparmor_restrict_unprivileged_userns` が既定で 1 になり、
**AppArmor のプロファイルを持たないプロセス**が作る利用者名前空間は
権限を落とされます。端末やランチャーから起こしたアプリがこれに当たり、
サンドボックスが組めません。

`.deb` で入れた場合は、入れる回にプロファイルを置くので何もしなくて
構いません。tar.gz や自分で組んだ物は、次の1枚を置いてください
(`/opt/aiseed-office/bin/aiseed-office` の所は、実行ファイルの実際の道に
直します)。

```
sudo tee /etc/apparmor.d/aiseed-office > /dev/null <<'EOF'
abi <abi/4.0>,
include <tunables/global>

profile aiseed-office /opt/aiseed-office/bin/aiseed-office flags=(unconfined) {
  userns,

  include if exists <local/aiseed-office>
}
EOF
sudo apparmor_parser -r -T -W /etc/apparmor.d/aiseed-office
```

**中身は何も制限しません。** 名前空間を作れるようにするだけで、
守るのはサンドボックスの側です(Chrome や Electron のアプリも同じ形の
プロファイルを置いています)。
`~/.config/aiseed-office/plugins/` に `.py` を置くだけで、`def` の名前がそのまま
セルの関数になります(日本語の名前も使えます)。

天気予報(`@天気`)と家計簿(`@家計簿`)の見本もありますが、こちらは
手続きなので aiseed office の中から呼びます。家計簿は AI が要ります(詳しくは
`share/aiseed-office/plugins/README.ja.adoc`)。

## 動かないとき

- **窓が開かない** — 依存が足りない可能性があります。`.deb` なら
  `sudo apt-get -f install` で入ります。tar.gz なら
  `libxkbcommon0 libxkbcommon-x11-0 libxcb1 libxcb-xkb1 libfontconfig1` を
  入れてください
- **字が豆腐(□)になる** — 日本語のフォントが要ります:
  `sudo apt install fonts-noto-cjk`
- **セルの関数が `#PY?` のまま** — 置き場を確かめてください
  (`~/.config/aiseed-office/plugins/*.py`)。置いた後は aiseed office を開き直します
- **画面が小さすぎる** — 設定 → ディスプレイ → 拡大/縮小(200% など)。
  字だけ大きくする設定(GNOME の文字倍率・Tweaks のフォント)は使わないで
  ください — 箱が置いていかれて崩れます

## まだ無い形

- **Microsoft ストア** — 落ち着いたら出します。それまで Windows の
  `setup.exe` は署名が無いので「WindowsによってPCが保護されました」が
  出ます(**詳細情報 → 実行**で入ります)
- **Flatpak** — 下ごしらえは `packaging/flatpak/` にありますが、
  Flathub の AI の方針で当面出せません(理由はそこの README に)
