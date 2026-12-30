#!/usr/bin/env python3
"""Writes the casks of the Homebrew tap (aiseed-dev/homebrew-tap).

    make_casks.py <folder of the tap> <aiseed-office .dmg> [<aiseed press .dmg>]
                  [--press-url URL]

The version comes from the name of each .dmg, and the hash from its bytes. An unsigned .dmg is
refused, except with `--press-url`, which is for a test: brew then takes the file from
that address. The users install both with one command, because Homebrew 6 trusts only the casks
it is told by name, not the ones they need:

    brew install --cask aiseed-dev/tap/aiseed-office aiseed-dev/tap/aiseed-press

The cask of aiseed press had the name officepress up to 0.1.0a3: `cask_renames.json` takes a Mac
with the old one to the new one.
"""
import argparse
import hashlib
import json
import os
import re
import sys

OLD_NAMES = {"officepress": "aiseed-press"}
RELEASES = "https://github.com/aiseed-dev/office/releases/download"

CASKS = {
    "aiseed-office": dict(
        file=r"aiseed-office-(\d[0-9A-Za-z.\-]*?)-macos-arm64(-unsigned)?\.dmg",
        url=RELEASES + "/app-v#{version}/aiseed-office-#{version}-macos-arm64.dmg",
        name="aiseed office",
        desc="Office suite with macros in Python",
        homepage="https://github.com/aiseed-dev/office",
        body='''  depends_on arch: :arm64
  depends_on :macos

  app "aiseed office.app"
'''),
    "aiseed-press": dict(
        file=r"aiseed-press-(\d[0-9A-Za-z.]*)-macos-arm64(-unsigned)?\.dmg",
        url=RELEASES + "/officepress-v#{version}/aiseed-press-#{version}-macos-arm64.dmg",
        name="aiseed press",
        desc="Write, manage and publish a website",
        homepage="https://github.com/aiseed-dev/office/tree/main/officepress",
        body='''  depends_on arch: :arm64
  depends_on cask: "aiseed-dev/tap/aiseed-office"
  depends_on :macos

  app "aiseed press.app"
  binary "#{appdir}/aiseed press.app/Contents/Resources/bin/officepress"

  zap trash: "~/.config/officepress"
'''),
}


def cask(token: str, dmg: str, url: str | None = None) -> str:
    c = CASKS[token]
    m = re.fullmatch(c["file"], os.path.basename(dmg))
    if not m or (m[2] and not url):
        raise SystemExit(f"error: {dmg} is not a signed .dmg of {token}")
    with open(dmg, "rb") as f:
        sha = hashlib.sha256(f.read()).hexdigest()
    return (f'cask "{token}" do\n  version "{m[1]}"\n  sha256 "{sha}"\n\n'
            f'  url "{url or c["url"]}"\n  name "{c["name"]}"\n  desc "{c["desc"]}"\n'
            f'  homepage "{c["homepage"]}"\n\n{c["body"]}end\n')


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("tap")
    p.add_argument("office")
    p.add_argument("press", nargs="?")
    p.add_argument("--press-url")
    a = p.parse_args()
    folder = os.path.join(a.tap, "Casks")
    os.makedirs(folder, exist_ok=True)
    for token, dmg, url in (("aiseed-office", a.office, None), ("aiseed-press", a.press, a.press_url)):
        if dmg:
            text = cask(token, dmg, url)
            with open(os.path.join(folder, token + ".rb"), "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
            print("wrote", os.path.join(folder, token + ".rb"))
    if a.press:     # only now the cask with the new name is there
        with open(os.path.join(a.tap, "cask_renames.json"), "w", encoding="utf-8", newline="\n") as f:
            f.write(json.dumps(OLD_NAMES, indent=2) + "\n")
        for old in OLD_NAMES:
            if os.path.exists(os.path.join(folder, old + ".rb")):
                os.remove(os.path.join(folder, old + ".rb"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
