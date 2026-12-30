# Homebrew の tap

Mac では、aiseed office と aiseed press を Homebrew で入れます。

```bash
brew install --cask aiseed-dev/tap/aiseed-office aiseed-dev/tap/aiseed-press
```

Homebrew 6 は、名前を書いた cask だけを信用します。aiseed press は aiseed office を必要とするので、2 つとも書きます。

## 初めに 1 回だけすること

1. GitHub に、公開のリポジトリー `aiseed-dev/homebrew-tap` を作ります。README を付けて作ります(空のままでは、最初の書き込みができません)。
2. 書き込み用の鍵を作ります。パスフレーズは付けません。

   ```bash
   ssh-keygen -t ecdsa -b 384 -N "" -C homebrew-tap -f ~/homebrew-tap-key
   ```

3. `homebrew-tap` の Settings > Deploy keys に、`~/homebrew-tap-key.pub` の中身を入れます。「Allow write access」にチェックを付けます。
4. `office` の Settings > Secrets and variables > Actions に、`HOMEBREW_TAP_KEY` の名前で `~/homebrew-tap-key` の中身を入れます。入れた後、手元の 2 つのファイルは消します。
5. `office` の Actions > homebrew-tap > Run workflow を押します。いま Releases にある `.dmg` で、cask ができます。

この後は、リリースのたびに `homebrew-tap.yml` が版とハッシュを書き換えます。`HOMEBREW_TAP_KEY` が無いときは、警告を出して何もしません。

## ファイル

- `make_casks.py`: cask を書きます。版は `.dmg` の名前から、ハッシュは中身から取ります。署名していない `.dmg` は断ります。aiseed press の cask は、0.1.0a3 まで `officepress` という名前でした。`cask_renames.json` が新しい名前につなぎます。
- `../make-officepress-macos.sh`: `aiseed press.app` と `.dmg` を作ります。Mac で動かします。

aiseed press の `.dmg` を公開の前に試すときは、Actions > publish-officepress > Run workflow を押します。Mac で `.dmg` を作り、brew で両方を入れ、aiseed press に入っている Python でテストを動かします。画面の画像 `officepress-macos-screen` もできます。リリースはしません。
