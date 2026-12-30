#!/usr/bin/env bash
# Builds the setup.exe of aiseed press for Windows (x86_64). Run it on Windows, in Git Bash, with
# Inno Setup 6 or later installed (publish-officepress.yml does).
#
#   packaging/make-officepress-windows.sh <officepress wheel> <setup.exe of aiseed office>
#
# The result is packaging/out/aiseed-press-<version>-windows-x86_64-setup.exe. As in the .deb and
# the .dmg, the app has a Python of its own. Two things that a package manager brings on the other
# systems are inside too: git (MinGit), and the setup.exe of aiseed office, which runs only on a PC
# without it (packaging/windows/officepress.iss). Nothing is signed.
set -Eeuo pipefail
cd "$(dirname "$0")/.."
# The log of a run needs a sign-in on GitHub, an annotation does not
[ -z "${GITHUB_ACTIONS:-}" ] || trap 'echo "::error title=make-officepress-windows.sh::line $LINENO, exit code $?: $BASH_COMMAND"' ERR

WHEEL="${1:?usage: make-officepress-windows.sh <officepress wheel> <setup.exe of aiseed office>}"
OFFICE="${2:?usage: make-officepress-windows.sh <officepress wheel> <setup.exe of aiseed office>}"
for f in "$WHEEL" "$OFFICE"; do
  [ -f "$f" ] || { echo "error: $f is not there" >&2; exit 1; }
done
case "$(uname -s)" in
  MINGW*|MSYS*) ;;
  *) echo "error: this runs on Windows, in Git Bash" >&2; exit 1;;
esac
# Git Bash must not take the arguments of Windows programs (/DVersion=...) for paths
export MSYS2_ARG_CONV_EXCL='*'

PY_VER="3.14.6"
PY_TAG="20260610"
PY_SHA="49f0c7e8d1c2eaba70c5516ca6c01b6b766f6ff473f1209a76fd01783e7c75ae"
PY_TGZ="packaging/cache/cpython-${PY_VER}-windows.tar.gz"
GIT_VER="2.56.1.2"
GIT_TAG="v2.56.1.windows.2"
GIT_SHA="e9a9cad9be796c049d2bf709aadb728d85615011675b8e0c67548bda66f30d28"
GIT_ZIP="packaging/cache/MinGit-${GIT_VER}-64-bit.zip"

VER=$(sed -n 's/^version = "\(.*\)"\r\{0,1\}$/\1/p' officepress/pyproject.toml)
case "$(basename "$WHEEL")" in
  "officepress-${VER}-"*) ;;
  *) echo "error: $WHEEL is not version $VER (officepress/pyproject.toml)" >&2; exit 1;;
esac
DIST="packaging/out/windows-officepress"
PY="$DIST/python"
echo "== aiseed press ${VER}"

# ---- 1. Python and git ---------------------------------------------------------
# get <file> <sha256> <url>
get() {
  if [ ! -f "$1" ]; then
    echo "-- download $(basename "$1") (the first time only)"
    mkdir -p "$(dirname "$1")"
    curl -fsSL --retry 5 -o "$1.part" "$3"
    mv "$1.part" "$1"
  fi
  echo "$2  $1" | sha256sum -c --quiet
}
get "$PY_TGZ" "$PY_SHA" "https://github.com/astral-sh/python-build-standalone/releases/download/${PY_TAG}/cpython-${PY_VER}%2B${PY_TAG}-x86_64-pc-windows-msvc-install_only_stripped.tar.gz"
get "$GIT_ZIP" "$GIT_SHA" "https://github.com/git-for-windows/git/releases/download/${GIT_TAG}/MinGit-${GIT_VER}-64-bit.zip"
rm -rf "packaging/out/windows-officepress"
mkdir -p "$DIST/git"
tar xzf "$PY_TGZ" -C "$DIST"
# The Git Bash of the GitHub runner has no unzip
"$PY/python.exe" -I -m zipfile -e "$GIT_ZIP" "$DIST/git"
# `site.use_own_git()` looks for this folder
[ -f "$DIST/git/cmd/git.exe" ] || { echo "error: no cmd/git.exe in $GIT_ZIP" >&2; exit 1; }
# THIRD-PARTY.txt names the two licences
[ -f "$PY/LICENSE.txt" ] || cp "$PY/Lib/LICENSE.txt" "$PY/LICENSE.txt"
[ -f "$DIST/git/LICENSE.txt" ] || { echo "error: no LICENSE.txt in $GIT_ZIP" >&2; exit 1; }

# ---- 2. aiseed press and what it needs --------------------------------------------
echo "-- install the wheels"
"$PY/python.exe" -I -m pip install --quiet --disable-pip-version-check --no-compile --no-warn-script-location \
  --only-binary :all: "officepress[app,cloudflare] @ file:///$(cygpath -m "$(realpath "$WHEEL")")"
# `_siteserver.packaged()` looks for this file
touch "$PY/officepress-app"

# What a finished program does not use (the same as in make-officepress.sh)
LIB="$PY/Lib"
rm -rf "${PY:?}"/{Scripts,include,libs,tcl} "${PY:?}"/DLLs/_tkinter* "${PY:?}"/DLLs/tcl* "${PY:?}"/DLLs/tk* \
  "${LIB:?}"/{test,idlelib,tkinter,turtledemo,ensurepip,pydoc_data} "${LIB:?}/turtle.py" \
  "${LIB:?}/site-packages/pip" "${LIB:?}"/site-packages/pip-*
find "$PY" -name '*.pdb' -delete
find "$PY" -name __pycache__ -type d -prune -exec rm -rf {} +
"$PY/python.exe" -I -m compileall -q -j 0 --invalidation-mode unchecked-hash \
  -s "$(cygpath -w "$DIST")" "$(cygpath -w "$LIB")" > /dev/null

# ---- 3. the command, the icon and the licences --------------------------------------
# -I: the settings and the packages of the user's own Python are not used.
# -X utf8: the text of the files and of the commands is UTF-8, as on the other systems.
printf '@"%%~dp0python\\python.exe" -X utf8 -I -m officepress %%*\r\n' > "$DIST/officepress.cmd"
cp packaging/icons/dev.aiseed.officepress.ico "$DIST/"
cp officepress/LICENSE "$DIST/LICENSE.txt"
cat > "$DIST/THIRD-PARTY.txt" <<TXT
aiseed press for Windows comes with these programs, unchanged:

git\\      Git for Windows ${GIT_VER} (MinGit), GNU General Public License version 2: git\\LICENSE.txt
         The source: https://github.com/git-for-windows/git/tree/${GIT_TAG}
python\\   Python ${PY_VER} (python-build-standalone ${PY_TAG}): python\\LICENSE.txt
         The source: https://github.com/astral-sh/python-build-standalone/tree/${PY_TAG}
         The licences of its packages are in python\\Lib\\site-packages\\*.dist-info
TXT

# ---- 4. the setup.exe -------------------------------------------------------------------
ISCC="$(command -v ISCC.exe || true)"
for d in "/c/Program Files (x86)" "/c/Program Files"; do
  for v in 7 6; do
    [ -n "$ISCC" ] || [ ! -f "$d/Inno Setup $v/ISCC.exe" ] || ISCC="$d/Inno Setup $v/ISCC.exe"
  done
done
[ -n "$ISCC" ] || { echo "error: Inno Setup is not installed" >&2; exit 1; }
"$ISCC" /Qp "/DVersion=$VER" "/DSrc=$(cygpath -w "$(realpath "$DIST")")" \
  "/DOffice=$(cygpath -w "$(realpath "$OFFICE")")" 'packaging\windows\officepress.iss'
echo "== packaging/out/aiseed-press-${VER}-windows-x86_64-setup.exe"
