#!/usr/bin/env bash
# Make the packages of the reading dictionary (furigana) from the Mozc dictionary.
#
#   packaging/make-yomi.sh <out-dir>
#
# Environment (one of the two):
#   MOZC_DICT_DIR  a google/mozc `src/data/dictionary_oss` folder at the commit of
#                  packaging/yomi/mozc.env. The file is made with office-yomi-gen.
#   YOMI_BUILT     a folder that already holds officework-yomi.bin and
#                  LICENSE-mozc-dictionary.txt (a local check; no generator run).
#
# Makes, in <out-dir>:
#   officework-yomi-<ver>.zip               for Mac and Windows (Releases); the app installs it
#   aiseed-office-yomi_<ver>_all.deb        apt: /usr/share/officework/yomi/
#   officework_yomi-<ver>-py3-none-any.whl  PyPI officework-yomi
set -euo pipefail
cd "$(dirname "$0")/.."

OUT="${1:?usage: make-yomi.sh <out-dir>}"
# shellcheck source=packaging/yomi/mozc.env
. packaging/yomi/mozc.env
VER="$YOMI_VERSION"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# ---- 1. the data file --------------------------------------------------------
if [ -n "${YOMI_BUILT:-}" ]; then
  cp "$YOMI_BUILT/officework-yomi.bin" "$YOMI_BUILT/LICENSE-mozc-dictionary.txt" "$WORK/"
else
  : "${MOZC_DICT_DIR:?set MOZC_DICT_DIR (the dictionary_oss folder) or YOMI_BUILT}"
  echo "-- office-yomi-gen (Mozc $MOZC_COMMIT)"
  cargo run -q --release -p lang --bin office-yomi-gen -- "$MOZC_DICT_DIR" "$WORK" "$MOZC_COMMIT"
fi
BIN="$WORK/officework-yomi.bin"
LIC="$WORK/LICENSE-mozc-dictionary.txt"
[ -s "$BIN" ] && [ -s "$LIC" ] || { echo "error: the data file or the licence is missing" >&2; exit 1; }
[ "$(head -c 8 "$BIN")" = "OWYOMI01" ] || { echo "error: $BIN does not start with OWYOMI01" >&2; exit 1; }

# ---- 2. zip for Mac and Windows ----------------------------------------------
echo "-- zip"
cat > "$WORK/README.txt" <<README
Reading dictionary for aiseed office (furigana), version $VER.
Made from the Mozc open source dictionary, commit $MOZC_COMMIT ($MOZC_DATE).

Install: open aiseed office, File > Advanced settings > Reading dictionary
(furigana), press the button and choose this zip file. Nothing else is needed.
The app does not download it by itself.

aiseed office のふりがなに使う、読みの辞書です(版 $VER)。
Mozc のオープンソースの辞書(コミット $MOZC_COMMIT、$MOZC_DATE)から作りました。

入れ方: aiseed office を開き、ファイル > 詳細設定 の「読みの辞書(ふりがな)」の
ボタンを押して、この zip を選びます。ほかの操作は要りません。
アプリは、自分でダウンロードしません。

The licence texts are in LICENSE-mozc-dictionary.txt. 使用許諾は LICENSE-mozc-dictionary.txt にあります。
README
python3 - "$WORK" "$OUT/officework-yomi-$VER.zip" <<'PY'
import sys, zipfile
work, out = sys.argv[1:]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for n in ("officework-yomi.bin", "LICENSE-mozc-dictionary.txt", "README.txt"):
        z.write(f"{work}/{n}", n)
PY

# ---- 3. .deb (arch all) ------------------------------------------------------
echo "-- .deb"
D="$WORK/deb"
mkdir -p "$D/DEBIAN" "$D/usr/share/officework/yomi" "$D/usr/share/doc/aiseed-office-yomi"
install -m 644 "$BIN" "$D/usr/share/officework/yomi/officework-yomi.bin"
{
  cat <<COPYRIGHT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Mozc open source dictionary
Source: https://github.com/google/mozc/tree/$MOZC_COMMIT/src/data/dictionary_oss

Files: usr/share/officework/yomi/officework-yomi.bin
Copyright: 2010-2018 Google Inc.; 2000-2003 Nara Institute of Science and Technology; others, see below
License: BSD-3-Clause and IPAdic and Okinawa-Dictionary
 The file is made from the Mozc open source dictionary by aiseed office
 (office-yomi-gen). The licence texts follow, as they are in the Mozc source.

COPYRIGHT
  # Continuation lines of a Debian copyright file start with a space; an empty line is " ."
  sed -e 's/^$/ ./' -e 's/^/ /' "$LIC"
} > "$D/usr/share/doc/aiseed-office-yomi/copyright"
chmod 644 "$D/usr/share/doc/aiseed-office-yomi/copyright"
find "$D" -type d -exec chmod 755 {} +
SIZE_KB=$(du -sk "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<CTRL
Package: aiseed-office-yomi
Version: $VER
Section: text
Priority: optional
Architecture: all
Installed-Size: $SIZE_KB
Maintainer: aiseed-dev <https://github.com/aiseed-dev/office>
Homepage: https://github.com/aiseed-dev/office
Description: Reading dictionary (furigana) for aiseed office
 The reading dictionary that aiseed office uses to add furigana to Japanese
 text. It is made from the Mozc open source dictionary. Without it the
 furigana buttons use only the readings that were typed.
CTRL
dpkg-deb --root-owner-group -Zxz --build "$D" "$OUT/aiseed-office-yomi_${VER}_all.deb" > /dev/null

# ---- 4. PyPI wheel -----------------------------------------------------------
echo "-- wheel"
python3 packaging/make-yomi-wheel.py "$BIN" "$LIC" "$VER" "$OUT" > /dev/null

ls -l "$OUT"/officework-yomi-"$VER".zip "$OUT"/aiseed-office-yomi_"$VER"_all.deb "$OUT"/officework_yomi-"$VER"-py3-none-any.whl
