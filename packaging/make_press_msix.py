#!/usr/bin/env python3
"""Makes the package of aiseed press for the Microsoft Store (MSIX, x64).

    python packaging/make_press_msix.py --app <folder> --office <folder> [--out <folder>] [--pack]

`--app` is the folder that packaging/make-officepress-windows.sh leaves in
packaging/out/windows-officepress (a Python with OfficePress, and git). `--office` is the folder of
an installed aiseed office. The result is a folder with AppxManifest.xml, which a PC in the
developer mode can register as it is (Add-AppxPackage -Register), and with `--pack` (on Windows,
with the Windows SDK) an .msix. The .msix is not signed: the Store signs it.

aiseed press is OfficePress with fewer screens (officepress/src/officepress/_edition.py). The file
python/officepress-app says so. The name and the publisher of the identity are those that Partner
Center gives with the reserved name; the values here are for a trial. Needs Pillow (`--app` has it).
"""

from __future__ import annotations

import argparse
import glob
import os
import re
import shutil
import subprocess
import sys
from xml.sax.saxutils import quoteattr

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
PRESS = "aiseed press Personal"
ICON = os.path.join(HERE, "icons", "hicolor", "512x512", "dev.aiseed.officepress.png")
ASSETS = {"StoreLogo": 50, "Square44x44Logo": 44, "Square150x150Logo": 150}

MANIFEST = """<?xml version="1.0" encoding="utf-8"?>
<Package
    xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
    xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
    xmlns:uap11="http://schemas.microsoft.com/appx/manifest/uap/windows10/11"
    xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
    IgnorableNamespaces="uap uap11 rescap">
  <Identity Name={identity} Publisher={publisher} Version="{version}" ProcessorArchitecture="x64"/>
  <Properties>
    <DisplayName>aiseed press Personal</DisplayName>
    <PublisherDisplayName>{publisher_name}</PublisherDisplayName>
    <Logo>assets\\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <!-- Windows 11: uap11:Parameters gives the program its arguments -->
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.22000.0" MaxVersionTested="10.0.26100.0"/>
  </Dependencies>
  <Resources>
    <Resource Language="ja-JP"/>
  </Resources>
  <Applications>
    <Application Id="AiseedPress" Executable="python\\pythonw.exe" EntryPoint="Windows.FullTrustApplication"
        uap11:Parameters="-X utf8 -I -m officepress app">
      <uap:VisualElements DisplayName="aiseed press Personal" Description="自分のサイトを作り、公開するファイルを書き出すアプリ"
          BackgroundColor="transparent" Square150x150Logo="assets\\Square150x150Logo.png"
          Square44x44Logo="assets\\Square44x44Logo.png"/>
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust"/>
  </Capabilities>
</Package>
"""


def store_version(version: str) -> str:
    """The version for the Store: four numbers, the first not 0 and the last 0, in the same order
    as ours (0.1.0a3 -> 1.1.3.0, 0.1.0b1 -> 1.1.301.0, 0.1.0 -> 1.1.999.0, 0.1.1 -> 1.1.1999.0)."""
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:(a|b|rc)(\d+))?", version)
    if not m or int(m[3]) > 64 or int(m[5] or 0) > 299:
        raise SystemExit(f"error: {version} has no version for the Store")
    stage = {"a": 0, "b": 300, "rc": 600, None: 999}[m[4]] + int(m[5] or 0)
    return f"{int(m[1]) + 1}.{int(m[2])}.{int(m[3]) * 1000 + stage}.0"


def need(*path) -> str:
    p = os.path.join(*path)
    if not os.path.isfile(p):
        raise SystemExit(f"error: {p} is not there")
    return p


def make(app: str, office: str, out: str, source: str, identity: str, publisher: str, publisher_name: str) -> str:
    """Writes the folder of the package. Returns the version of OfficePress in it."""
    need(app, "python", "pythonw.exe"), need(app, "git", "cmd", "git.exe"), need(office, "aiseed-office.exe")
    # only a folder that an earlier run made is replaced
    if os.path.exists(out) and os.listdir(out):
        need(out, "AppxManifest.xml")
        shutil.rmtree(out)
    for part in ("python", "git"):
        shutil.copytree(os.path.join(app, part), os.path.join(out, part))
    for name in ("LICENSE.txt", "THIRD-PARTY.txt"):
        shutil.copy(need(app, name), out)
    shutil.copytree(office, os.path.join(out, "office"), ignore=shutil.ignore_patterns("unins*"))
    package = os.path.join(out, "python", "Lib", "site-packages", "officepress")
    if source:      # a trial with the code of this folder in place of the installed version
        shutil.rmtree(package)
        shutil.copytree(source, package, ignore=shutil.ignore_patterns("__pycache__"))
    need(package, "_edition.py")
    with open(need(package, "__init__.py"), encoding="utf-8") as f:
        version = re.search(r'^__version__ = "(.*)"$', f.read(), re.M)[1]
    with open(os.path.join(out, "python", "officepress-app"), "w", encoding="utf-8", newline="\n") as f:
        f.write(PRESS + "\n")
    with open(os.path.join(out, "THIRD-PARTY.txt"), "a", encoding="utf-8", newline="\n") as f:
        f.write("office\\   aiseed office, GNU Affero General Public License version 3: LICENSE.txt\n"
                "         The source: https://github.com/aiseed-dev/office\n")
    from PIL import Image
    os.makedirs(os.path.join(out, "assets"))
    with Image.open(ICON) as im:
        for name, size in ASSETS.items():
            im.convert("RGBA").resize((size, size), Image.LANCZOS).save(os.path.join(out, "assets", name + ".png"))
    with open(os.path.join(out, "AppxManifest.xml"), "w", encoding="utf-8", newline="\n") as f:
        f.write(MANIFEST.format(identity=quoteattr(identity), publisher=quoteattr(publisher),
                                publisher_name=publisher_name, version=store_version(version)))
    return version


def makeappx() -> str:
    kits = os.path.join(os.environ.get("ProgramFiles(x86)", ""), "Windows Kits", "10", "bin", "10.*", "x64", "makeappx.exe")
    found = sorted(glob.glob(kits), key=lambda p: [int(x) for x in re.findall(r"10\.\d+\.\d+\.\d+", p)[-1].split(".")])
    if not found:
        raise SystemExit("error: makeappx.exe is not there (Windows SDK)")
    return found[-1]


def main() -> int:
    p = argparse.ArgumentParser(description="Makes the package of aiseed press for the Microsoft Store.")
    p.add_argument("--app", required=True)
    p.add_argument("--office", required=True)
    p.add_argument("--out", default=os.path.join(HERE, "out", "windows-press"))
    p.add_argument("--source", default="", help="a folder `officepress` to use in place of the one in --app")
    p.add_argument("--identity", default="aiseed.press.trial")
    p.add_argument("--publisher", default="CN=aiseed press trial")
    p.add_argument("--publisher-name", default="aiseed press trial")
    p.add_argument("--pack", action="store_true", help="make the .msix too")
    a = p.parse_args()
    out = os.path.abspath(a.out)
    version = make(a.app, a.office, out, a.source, a.identity, a.publisher, a.publisher_name)
    print(out)
    if a.pack:
        msix = os.path.join(os.path.dirname(out), f"aiseed-press-{version}-x64.msix")
        subprocess.run([makeappx(), "pack", "/o", "/q", "/d", out, "/p", msix], check=True)
        print(msix)
    return 0


if __name__ == "__main__":
    sys.exit(main())
