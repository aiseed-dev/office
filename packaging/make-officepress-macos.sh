#!/usr/bin/env bash
# Builds aiseed press.app and its .dmg for macOS (Apple silicon). Run it on a Mac.
#
#   packaging/make-officepress-macos.sh <officepress wheel>              signed and notarized
#   packaging/make-officepress-macos.sh --no-sign <officepress wheel>    to try it
#
# The signing is the one of aiseed office (packaging/macos/sign.sh, docs/mac-signing.ja.adoc).
# The result is packaging/out/aiseed-press-<version>-macos-arm64.dmg, which the cask of Homebrew
# installs (packaging/homebrew/make_casks.py). As in the .deb, the app has a Python of its own.
set -euo pipefail
cd "$(dirname "$0")/.."

SIGN=1
if [ "${1:-}" = "--no-sign" ]; then SIGN=0; shift; fi
WHEEL="${1:?usage: make-officepress-macos.sh [--no-sign] <officepress wheel>}"
[ -f "$WHEEL" ] || { echo "error: $WHEEL is not there" >&2; exit 1; }
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "error: this runs on a Mac with Apple silicon" >&2; exit 1; }

PY_VER="3.14.6"
PY_TAG="20260610"
PY_SHA="875516e13be36296f8f7dd0972b22ba3bed069ed08d27d5f0069caf227522921"
PY_TGZ="packaging/cache/cpython-${PY_VER}-macos-arm64.tar.gz"

VER=$(sed -n 's/^version = "\(.*\)"$/\1/p' officepress/pyproject.toml)
case "$(basename "$WHEEL")" in
  "officepress-${VER}-"*) ;;
  *) echo "error: $WHEEL is not version $VER (officepress/pyproject.toml)" >&2; exit 1;;
esac
OUT="packaging/out"
DIST="$OUT/macos-officepress"
APP="$DIST/aiseed press.app"
RES="$APP/Contents/Resources"
PY="$RES/python"
# the name says when it is not signed, so that nobody gives it out by mistake
SUFFIX=""; [ $SIGN = 1 ] || SUFFIX="-unsigned"
DMG="$OUT/aiseed-press-${VER}-macos-arm64${SUFFIX}.dmg"

echo "== aiseed press ${VER}"
# before the build, so that a missing certificate is found at once
[ $SIGN = 0 ] || packaging/macos/sign.sh keychain

# ---- 1. Python ---------------------------------------------------------------
if [ ! -f "$PY_TGZ" ]; then
  echo "-- download CPython ${PY_VER} (the first time only)"
  mkdir -p "$(dirname "$PY_TGZ")"
  curl -fsSL -o "$PY_TGZ.part" \
    "https://github.com/astral-sh/python-build-standalone/releases/download/${PY_TAG}/cpython-${PY_VER}%2B${PY_TAG}-aarch64-apple-darwin-install_only_stripped.tar.gz"
  mv "$PY_TGZ.part" "$PY_TGZ"
fi
echo "${PY_SHA}  ${PY_TGZ}" | shasum -a 256 -c - > /dev/null
rm -rf "packaging/out/macos-officepress"
mkdir -p "$APP/Contents/MacOS" "$RES/bin"
tar xzf "$PY_TGZ" -C "$RES"

# ---- 2. aiseed press and what it needs ------------------------------------------
echo "-- install the wheels"
FULL="$(cd "$(dirname "$WHEEL")" && pwd)/$(basename "$WHEEL")"
"$PY/bin/python3" -I -m pip install --quiet --disable-pip-version-check --no-compile --no-warn-script-location \
  --only-binary :all: "officepress[app,cloudflare] @ file://$FULL"
# `_siteserver.packaged()` looks for this file
touch "$PY/officepress-app"

# What a finished program does not use (the same as in make-officepress.sh)
LIB="$PY/lib/python3.14"
find "${PY:?}/bin" -mindepth 1 ! -name 'python*' -delete
rm -rf "${PY:?}"/bin/python*-config "${PY:?}/include" "${PY:?}/share" "${PY:?}/lib/pkgconfig"
rm -rf "${PY:?}"/lib/tcl* "${PY:?}"/lib/tk* "${PY:?}"/lib/libtcl* "${PY:?}"/lib/libtk* \
  "${PY:?}"/lib/itcl* "${PY:?}"/lib/thread*
rm -rf "${LIB:?}"/{test,idlelib,tkinter,turtledemo,ensurepip,pydoc_data} "${LIB:?}/turtle.py" \
  "${LIB:?}"/config-3.14-* "${LIB:?}"/lib-dynload/_tkinter* \
  "${LIB:?}/site-packages/pip" "${LIB:?}"/site-packages/pip-*
otool -L "$PY/bin/python3" | grep -q libpython || rm -f "${PY:?}"/lib/libpython3*
# the wheel of officework has the code for Intel too
find "$LIB/site-packages" -type f \( -name '*.so' -o -name '*.dylib' \) | while IFS= read -r f; do
  case "$(lipo -archs "$f")" in
    *" "*) lipo "$f" -thin arm64 -output "$f.thin"; mv "$f.thin" "$f";;
  esac
done
# "unchecked": the files do not change after the build. Python must not write them into the app
"$PY/bin/python3" -I -B -m compileall -q -f -j 0 --invalidation-mode unchecked-hash -s "$DIST" "$LIB" > /dev/null

# ---- 3. the app -------------------------------------------------------------------
export MACOSX_DEPLOYMENT_TARGET=11.0
clang -arch arm64 -O2 -Wall -Werror -DAPP -o "$APP/Contents/MacOS/aiseed press" packaging/macos/officepress-launcher.c
clang -arch arm64 -O2 -Wall -Werror -o "$RES/bin/officepress" packaging/macos/officepress-launcher.c
cp packaging/icons/dev.aiseed.officepress.icns "$RES/"
cp officepress/LICENSE "$RES/LICENSE"
# LSUIElement: the window belongs to aiseed office, which has its own icon in the Dock.
# CFBundleShortVersionString takes numbers only, so the whole version is in CFBundleGetInfoString.
NUM=$(printf '%s' "$VER" | sed -E 's/(a|b|rc)[0-9]+$//')
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>aiseed press</string>
  <key>CFBundleDisplayName</key><string>aiseed press</string>
  <key>CFBundleExecutable</key><string>aiseed press</string>
  <key>CFBundleIdentifier</key><string>dev.aiseed.officepress</string>
  <key>CFBundleShortVersionString</key><string>$NUM</string>
  <key>CFBundleVersion</key><string>$NUM</string>
  <key>CFBundleGetInfoString</key><string>aiseed press $VER</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleIconFile</key><string>dev.aiseed.officepress.icns</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" > /dev/null
"$RES/bin/officepress" --help > /dev/null

# ---- 4. sign and notarize -----------------------------------------------------------
if [ $SIGN = 1 ]; then
  packaging/macos/sign.sh app "$APP"
  # the .app gets its ticket too, so that it opens without the network
  ditto -c -k --keepParent --sequesterRsrc "$APP" "$OUT/officepress-app.zip"
  packaging/macos/sign.sh notarize "$OUT/officepress-app.zip"
  xcrun stapler staple "$APP"
  rm -f "packaging/out/officepress-app.zip"
fi

# ---- 5. the .dmg ----------------------------------------------------------------------
ln -sfn /Applications "$DIST/Applications"
hdiutil create -volname "aiseed press $VER" -srcfolder "$DIST" -ov -format UDZO "$DMG"
if [ $SIGN = 1 ]; then
  packaging/macos/sign.sh dmg "$DMG"
  packaging/macos/sign.sh notarize "$DMG"
  packaging/macos/sign.sh verify "$DMG"
fi
echo "== $DMG"
