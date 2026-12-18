# 包み方と、試し方

## Mac で入れる(.dmg)

1. `.dmg` をダブルクリックして開きます。
2. 開いた窓の `aiseed office.app` を、同じ窓にある「Applications」へドラッグします。
3. アプリケーションフォルダの aiseed office を開きます。署名と公証が付いているので、そのまま開けます。

Finder で見つからないときは、Spotlight(⌘ + スペース)で「aiseed office」と打ってください。

終了は ⌘Q か、メニューバーの「aiseed office」→「終了」です。窓を閉じても終わります。

Python のマクロの見本は、この `.dmg` の `macro-binder` フォルダにあります。aiseed office でそのフォルダを開いて、信用します(下の「Python のマクロを試す」)。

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
| tar.gz | 47MB | aiseed office・見本のマクロのフォルダー・手引き4冊 |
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

**apt(Debian・Ubuntu。入れる・更新する)**

最初に1回、GitHub Releases の `.deb` を入れます。

```
sudo apt install ./aiseed-office_<版>_amd64.deb
aiseed-office
```

`.deb` が、apt のリポジトリの設定(`/etc/apt/sources.list.d/aiseed-office.sources`)と
署名の公開鍵(`/usr/share/keyrings/aiseed-office.asc`)を入れます。
その後の更新は、ふつうの apt です。

```
sudo apt update && sudo apt upgrade
```

`.deb` を使わずに設定するときは、鍵を取って設定ファイルを置きます。

```
sudo curl -fsSL https://aiseed-dev.github.io/office/apt/aiseed-office.asc -o /usr/share/keyrings/aiseed-office.asc
sudo tee /etc/apt/sources.list.d/aiseed-office.sources <<'EOF'
Types: deb
URIs: https://aiseed-dev.github.io/office/apt
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/aiseed-office.asc
EOF
sudo apt update
sudo apt install aiseed-office
```

アプリの一覧にも出ます(Office の下)。消すときは `sudo apt remove aiseed-office`。

alpha.14 以前を手で入れてある機械では、1回だけ次のように入れます。
古い版の文字列(`0.1.0-alpha.14`)のほうが、新しい版(`0.1.0~alpha.15`)より大きく並ぶためです。

```
sudo apt install --allow-downgrades aiseed-office
```

**リポジトリを作る人へ。** 署名の鍵は ed25519 の署名用で、公開鍵を
`packaging/apt/aiseed-office.asc` に置きます(`make-linux.sh` が .deb に入れます)。
秘密鍵はリポジトリの Secret `APT_GPG_PRIVATE_KEY` に入れます(パスフレーズなし)。
リポジトリは Releases の `.deb` から `.github/workflows/apt-repo.yml` が作り、
GitHub Pages(`/apt/`)に置きます。新しい版の `~` 入りの .deb を最大3つ載せます。
手で作り直すときは、Actions の apt-repo を実行します。

**読みの辞書(ふりがな)** は、別のパッケージ `aiseed-office-yomi`(全アーキテクチャー共通)です。
`.github/workflows/yomi.yml` が、`packaging/yomi/mozc.env` に書いた Mozc のコミットの
`src/data/dictionary_oss` だけを取り、`packaging/make-yomi.sh` で次の3つを作ります。

- `aiseed-office-yomi_<版>_all.deb`:`/usr/share/officework/yomi/` に入ります。`app-v*` のタグで Releases に置かれ、
  apt-repo が最新の1つを apt のリポジトリに載せます(`~` の無い版も、このパッケージだけは通します)。
  本体の `.deb` は Recommends にします。
- `officework-yomi-<版>.zip`:Mac と Windows 用です。Releases に置き、アプリの
  ファイル > 詳細設定 > 読みの辞書(ふりがな)で選んで入れます。
- `officework_yomi-<版>-py3-none-any.whl`:PyPI の `officework-yomi` です。`v*` のタグで publish-pypi.yml が出します。
  最初の1回だけ、PyPI で `officework-yomi` に Trusted Publisher(workflow は publish-pypi.yml、environment は pypi)を登録します。

版は Mozc のコミットの日付(`2026.12.15`)です。Mozc のコミットは同じで作り方だけ変えたときは、`2026.12.15.1` のように数を足します。
手元で確かめるときは、作ってある `officework-yomi.bin` のフォルダーを `YOMI_BUILT` に渡して `packaging/make-yomi.sh <出力先>` を実行します。

## Python のマクロを試す

見本は、`macro-binder` という名前のフォルダーです。中に `macros/` と `pyproject.toml` があります。
場所は、tar.gz では `share/aiseed-office/macro-binder`、.deb では `/opt/aiseed-office/share/aiseed-office/macro-binder` です。

1. このフォルダーを、自分の作業場所へコピーします。
2. aiseed office の「フォルダーを開く」で、コピーしたフォルダーを開きます。
3. 右下の案内の「このフォルダーを信用する」を押します。信用するまで、マクロは使われません。
4. 新しいブックのセルに打ってみてください。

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
関数は、フォルダーの `macros/` に .py を置き、`pyproject.toml` に書きます。
`def` の名前をセルの関数にできます(日本語の名前も使えます)。
詳しくは、`macro-binder/README.md` と手引き(`macro-manual`)を見てください。

## 動かないとき

- **窓が開かない** — 依存が足りない可能性があります。`.deb` なら
  `sudo apt-get -f install` で入ります。tar.gz なら
  `libxkbcommon0 libxkbcommon-x11-0 libxcb1 libxcb-xkb1 libfontconfig1` を
  入れてください
- **字が豆腐(□)になる** — 日本語のフォントが要ります:
  `sudo apt install fonts-noto-cjk`
- **セルの関数が `#PY?` のまま** — そのフォルダーを「フォルダーを開く」で開いて、
  「このフォルダーを信用する」を押したか確かめてください。
  `pyproject.toml` に関数が書いてあるかも見てください
- **画面が小さすぎる** — 設定 → ディスプレイ → 拡大/縮小(200% など)。
  字だけ大きくする設定(GNOME の文字倍率・Tweaks のフォント)は使わないで
  ください — 箱が置いていかれて崩れます

## まだ無い形

- **Microsoft ストア** — 落ち着いたら出します。それまで Windows の
  `setup.exe` は署名が無いので「WindowsによってPCが保護されました」が
  出ます(**詳細情報 → 実行**で入ります)
- **Flatpak** — 下ごしらえは `packaging/flatpak/` にありますが、
  Flathub の AI の方針で当面出せません(理由はそこの README に)
