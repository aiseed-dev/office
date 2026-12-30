#!/usr/bin/env bash
# Build the signed apt repository for aiseed office.
#
#   packaging/make-apt-repo.sh <deb-dir> <out-dir>
#
# <deb-dir> holds the .deb files to publish. <out-dir> becomes the site root
# of the repository (it gets pool/, dists/, the public key and index.html).
#
# Environment:
#   GNUPGHOME   a GnuPG home that already holds the signing key (secret).
#   APT_KEY_ID  fingerprint or id of that key (default: the first secret key).
#   APT_PUBKEY  the armored public key to publish (default packaging/apt/aiseed-office.asc).
#
# The key is never made or read from here: the caller imports it.
set -euo pipefail
cd "$(dirname "$0")/.."

DEBS="${1:?usage: make-apt-repo.sh <deb-dir> <out-dir>}"
SITE="${2:?usage: make-apt-repo.sh <deb-dir> <out-dir>}"
PUBKEY="${APT_PUBKEY:-packaging/apt/aiseed-office.asc}"

[ -f "$PUBKEY" ] || { echo "error: $PUBKEY is missing" >&2; exit 1; }
KEYID="${APT_KEY_ID:-$(gpg --batch --list-secret-keys --with-colons | awk -F: '/^fpr:/{print $10; exit}')}"
[ -n "$KEYID" ] || { echo "error: no secret key in GNUPGHOME" >&2; exit 1; }

mapfile -t FILES < <(find "$DEBS" -maxdepth 1 -name '*.deb' | sort)
[ "${#FILES[@]}" -gt 0 ] || { echo "error: no .deb in $DEBS" >&2; exit 1; }

REPO="$(realpath -m "$SITE")/apt"
rm -rf "$REPO"
POOL="$REPO/pool/main/a/aiseed-office"
BIN="$REPO/dists/stable/main/binary-amd64"
mkdir -p "$POOL" "$BIN"
for f in "${FILES[@]}"; do
  v=$(dpkg-deb -f "$f" Version)
  # Old .deb files of aiseed office have a version that sorts wrongly (no "~"). The reading
  # dictionary has the version of the Mozc commit date, and aiseed press never had such a version.
  if [ "$(dpkg-deb -f "$f" Package)" = aiseed-office ]; then
    case "$v" in *"~"*) ;; *) echo "error: $f has Version $v (no ~)" >&2; exit 1;; esac
  fi
  cp "$f" "$POOL/"
done

# Paths in Packages are relative to the repository root (the directory
# that holds dists/ and pool/).
( cd "$REPO" && apt-ftparchive packages pool > dists/stable/main/binary-amd64/Packages )
gzip -9nk "$BIN/Packages"
( cd "$REPO" && apt-ftparchive \
    -o APT::FTPArchive::Release::Origin="aiseed office" \
    -o APT::FTPArchive::Release::Label="aiseed office" \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Architectures=amd64 \
    -o APT::FTPArchive::Release::Components=main \
    release dists/stable > Release.tmp )
mv "$REPO/Release.tmp" "$REPO/dists/stable/Release"

gpg --batch --yes --pinentry-mode loopback --default-key "$KEYID" \
    --clearsign -o "$REPO/dists/stable/InRelease" "$REPO/dists/stable/Release"
gpg --batch --yes --pinentry-mode loopback --default-key "$KEYID" \
    --armor --detach-sign -o "$REPO/dists/stable/Release.gpg" "$REPO/dists/stable/Release"

cp "$PUBKEY" "$REPO/aiseed-office.asc"

cat > "$REPO/index.html" <<'HTML'
<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>aiseed office apt repository</title></head>
<body>
<h1>aiseed office apt repository</h1>
<p>For Debian and Ubuntu (amd64). Install once, then update with apt.</p>
<pre>
sudo curl -fsSL https://aiseed-dev.github.io/office/apt/aiseed-office.asc -o /usr/share/keyrings/aiseed-office.asc
echo "Types: deb
URIs: https://aiseed-dev.github.io/office/apt
Suites: stable
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/aiseed-office.asc" | sudo tee /etc/apt/sources.list.d/aiseed-office.sources
sudo apt update
sudo apt install aiseed-office
sudo apt install aiseed-press     # aiseed press: write and publish a website
</pre>
<p>Update later with <code>sudo apt update &amp;&amp; sudo apt upgrade</code>.</p>
<p>Source: <a href="https://github.com/aiseed-dev/office">github.com/aiseed-dev/office</a></p>
</body></html>
HTML
# GitHub Pages: do not run Jekyll over the repository files
touch "$REPO/../.nojekyll"
echo "apt repository written to $REPO"
