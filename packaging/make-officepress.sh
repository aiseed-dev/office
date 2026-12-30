#!/usr/bin/env bash
# Builds the .deb of aiseed press (the app that makes and manages websites).
#
#   packaging/make-officepress.sh <officepress wheel> [<folder of wheels>]
#
# The wheel is the one of officepress/ (`pipx run build officepress`). The parts it needs
# (officework, flet, cf-publish) come from PyPI, or, when a folder of wheels is given, only from
# that folder. The result is packaging/out/aiseed-press_<version>_amd64.deb.
# The app had the name OfficePress up to 0.1.0a3. The command and /opt/officepress keep that name,
# because the settings of the servers have them.
#
# The package carries a Python of its own in /opt/officepress/python (decided on 2026-12-26):
# aiseed press is a finished program and its users add nothing to that Python. aiseed office
# carries none, because its users choose the Python of their macros (packaging/make-linux.sh).
set -euo pipefail
cd "$(dirname "$0")/.."

WHEEL="${1:?usage: make-officepress.sh <officepress wheel> [<folder of wheels>]}"
WHEELS="${2:-}"
[ -f "$WHEEL" ] || { echo "error: $WHEEL is not there" >&2; exit 1; }

PY_VER="3.14.6"
PY_TAG="20260610"
PY_SHA="0881fbde2c78605720fb2e240d1a6df38652a896e40a5fce2e10908dbee5f5b7"
PY_TGZ="packaging/cache/cpython-${PY_VER}-linux.tar.gz"

VER=$(sed -n 's/^version = "\(.*\)"$/\1/p' officepress/pyproject.toml)
# 0.1.0a1 -> 0.1.0~a1, so that a pre-release sorts below the release
DEBVER=$(printf '%s' "$VER" | sed -E 's/(a|b|rc)([0-9]+)$/~\1\2/')
OUT="packaging/out"
DEB="$OUT/deb-officepress"
APP="$DEB/opt/officepress"
PY="$APP/python"

echo "== aiseed press ${VER}"
case "$(basename "$WHEEL")" in
  "officepress-${VER}-"*) ;;
  *) echo "error: $WHEEL is not version $VER (officepress/pyproject.toml)" >&2; exit 1;;
esac

# ---- 1. Python ---------------------------------------------------------------
if [ ! -f "$PY_TGZ" ]; then
  echo "-- download CPython ${PY_VER} (the first time only)"
  mkdir -p "$(dirname "$PY_TGZ")"
  curl -fsSL -o "$PY_TGZ.part" \
    "https://github.com/astral-sh/python-build-standalone/releases/download/${PY_TAG}/cpython-${PY_VER}%2B${PY_TAG}-x86_64-unknown-linux-gnu-install_only_stripped.tar.gz"
  mv "$PY_TGZ.part" "$PY_TGZ"
fi
echo "${PY_SHA}  ${PY_TGZ}" | sha256sum -c --quiet
rm -rf "$DEB"
mkdir -p "$APP" "$DEB/DEBIAN" "$DEB/usr/bin" "$DEB/usr/share/applications" "$DEB/usr/share/doc/aiseed-press"
tar xzf "$PY_TGZ" -C "$APP"

# ---- 2. aiseed press and what it needs ------------------------------------------
echo "-- install the wheels"
FROM=()
[ -z "$WHEELS" ] || FROM=(--no-index --find-links "$WHEELS")
"$PY/bin/python3" -I -m pip install --quiet --disable-pip-version-check --no-compile --no-warn-script-location \
  --only-binary :all: ${FROM[@]+"${FROM[@]}"} "officepress[app,cloudflare] @ file://$(realpath "$WHEEL")"
# `_siteserver.packaged()` looks for this file
touch "$PY/officepress-app"

# What a finished program does not use. The commands of the wheels in bin/ are removed too: their
# first line has the path of this build.
LIB="$PY/lib/python3.14"
find "$PY/bin" -mindepth 1 ! -name 'python*' -delete
rm -rf "$PY"/bin/python*-config "$PY/include" "$PY/share" "$PY"/lib/libpython3* "$PY"/lib/pkgconfig \
  "$PY"/lib/tcl* "$PY"/lib/tk* "$PY"/lib/libtcl* "$PY"/lib/libtk* "$PY"/lib/itcl* "$PY"/lib/thread* \
  "$LIB"/{test,idlelib,tkinter,turtledemo,ensurepip,pydoc_data} "$LIB"/turtle.py "$LIB"/config-3.14-* \
  "$LIB"/lib-dynload/_tkinter* "$LIB"/site-packages/pip "$LIB"/site-packages/pip-*
# /opt is not writable for the users, so Python cannot keep the compiled files itself. "unchecked":
# the files do not change after the build, so their times need not be looked at.
find "$PY" -name __pycache__ -type d -prune -exec rm -rf {} +
"$PY/bin/python3" -I -m compileall -q -j 0 --invalidation-mode unchecked-hash -s "$DEB" "$LIB" > /dev/null

# ---- 3. the command and the menu ------------------------------------------------
# -I: the settings and the packages of the user's own Python are not used
cat > "$DEB/usr/bin/officepress" <<'SH'
#!/bin/sh
exec /opt/officepress/python/bin/python3 -I -m officepress "$@"
SH
chmod 755 "$DEB/usr/bin/officepress"

cat > "$DEB/usr/share/applications/dev.aiseed.officepress.desktop" <<'DESK'
[Desktop Entry]
Type=Application
Name=aiseed press
Comment=Write and publish a website
Comment[ja]=Web サイトを書いて公開する
Exec=/usr/bin/officepress app
Icon=dev.aiseed.officepress
Terminal=false
Categories=Office;Publishing;
Keywords=website;blog;homepage;
Keywords[ja]=ホームページ;ブログ;サイト;
DESK
for s in 16 22 24 32 48 64 128 256 512; do
  install -D -m 644 "packaging/icons/hicolor/${s}x${s}/dev.aiseed.officepress.png" \
    "$DEB/usr/share/icons/hicolor/${s}x${s}/apps/dev.aiseed.officepress.png"
done
install -D -m 644 packaging/icons/dev.aiseed.officepress.svg \
  "$DEB/usr/share/icons/hicolor/scalable/apps/dev.aiseed.officepress.svg"
cp officepress/LICENSE "$DEB/usr/share/doc/aiseed-press/copyright"
cp officepress/CHANGELOG.md officepress/CHANGELOG.ja.md officepress/docs/en/site-manual.adoc "$DEB/usr/share/doc/aiseed-press/"
cp officepress/docs/ja/site-manual.adoc "$DEB/usr/share/doc/aiseed-press/site-manual.ja.adoc"

# ---- 4. the apt repository --------------------------------------------------------
# The same repository as aiseed office. Its .deb owns the two files; on a machine without aiseed
# office (a server) the script below puts them there, with the same bytes, and takes them away again.
install -D -m 644 packaging/apt/aiseed-office.asc "$APP/apt/aiseed-office.asc"
install -D -m 644 packaging/apt/aiseed-office.sources "$APP/apt/aiseed-office.sources"

cat > "$DEB/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if [ "$1" = configure ] && [ ! -e /etc/apt/sources.list.d/aiseed-office.sources ]; then
  # not again on an upgrade: whoever deleted the file does not want it
  if [ -z "$2" ]; then
    mkdir -p /usr/share/keyrings
    [ -e /usr/share/keyrings/aiseed-office.asc ] || cp /opt/officepress/apt/aiseed-office.asc /usr/share/keyrings/
    cp /opt/officepress/apt/aiseed-office.sources /etc/apt/sources.list.d/
  fi
fi
update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
POST
cat > "$DEB/DEBIAN/postrm" <<'POST'
#!/bin/sh
set -e
if [ "$1" = purge ] && ! dpkg-query -W -f '${db:Status-Status}\n' aiseed-office 2>/dev/null | grep -qx 'installed\|config-files'; then
  rm -f /etc/apt/sources.list.d/aiseed-office.sources /usr/share/keyrings/aiseed-office.asc
fi
update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
POST
chmod 755 "$DEB/DEBIAN/postinst" "$DEB/DEBIAN/postrm"

# ---- 5. the .deb --------------------------------------------------------------------
# aiseed-office is a Recommends: the app runs in its window, but a server needs only the commands
# (apt install --no-install-recommends). alpha.19 has what the editor of the app uses.
SIZE=$(du -sk --exclude=DEBIAN "$DEB" | cut -f1)
cat > "$DEB/DEBIAN/control" <<CTRL
Package: aiseed-press
Version: ${DEBVER}
Section: web
Priority: optional
Architecture: amd64
Installed-Size: ${SIZE}
Depends: libc6 (>= 2.35), git, openssh-client, ca-certificates, openssl
Recommends: aiseed-office (>= 0.1.0~alpha.19)
Suggests: openssh-server
Conflicts: officepress
Replaces: officepress
Maintainer: aiseed-dev <https://github.com/aiseed-dev/office>
Homepage: https://github.com/aiseed-dev/office/tree/main/officepress
Description: aiseed press - write, manage and publish a website
 Makes a website from a folder of Markdown, AsciiDoc and HTML pages. One person can
 publish from the PC to Cloudflare Pages, and a team can share the site on its own
 web server. The app runs in the window of aiseed office.
CTRL
# the folders of the package are readable by everybody, whatever the umask of the build is
chmod -R u+rwX,go+rX,go-w "$DEB"
dpkg-deb --build --root-owner-group "$DEB" "$OUT/aiseed-press_${VER}_amd64.deb" > /dev/null
echo "== $OUT/aiseed-press_${VER}_amd64.deb"
