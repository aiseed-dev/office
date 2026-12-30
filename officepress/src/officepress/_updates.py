"""Looks for a newer version of aiseed press on GitHub, when the writer presses 更新を確認.

Only then: nothing here runs at the start or by itself. Two plain requests ask which versions
there are and whether the newest one has the file for this system. They say nothing about this
PC, the site or the version in use. Nothing is downloaded or replaced: the app shows the command
of apt or brew, or opens the page of the version.
"""

from __future__ import annotations

import json
import os
import re
import sys
import urllib.error
import urllib.request
from dataclasses import dataclass

from . import __version__
from . import _siteserver as _server
from .site import SiteError

API = "https://api.github.com/repos/aiseed-dev/office"
PAGE = "https://github.com/aiseed-dev/office/releases/tag/"
TAG = "officepress-v"
_VERSION = re.compile(r"(\d{1,4})\.(\d{1,4})\.(\d{1,4})(?:(a|b|rc)(\d{1,4}))?")
# The end of the name of the file for each system. The .dmg and the setup.exe come to a release
# after the others, so a version is new for a system only when its file is there.
FILES = {"linux": "_amd64.deb", "darwin": "-macos-arm64.dmg", "win32": "-windows-x86_64-setup.exe"}
WHEEL = "-py3-none-any.whl"
APT_SOURCE = "/etc/apt/sources.list.d/aiseed-office.sources"
# the cask had the name officepress up to 0.1.0a3
CASKS = tuple(d + "/Caskroom/" + n for d in ("/opt/homebrew", "/usr/local") for n in ("aiseed-press", "officepress"))
COMMANDS = {"apt": "sudo apt update && sudo apt upgrade", "brew": "brew update && brew upgrade"}


@dataclass
class Update:
    version: str
    page: str           # made from the version: no address of an answer is opened
    command: str = ""   # "" when the file of the page has to be installed by hand


def order(version: str) -> tuple | None:
    """What sorts the versions: 0.1.0a2 < 0.1.0b1 < 0.1.0rc1 < 0.1.0. None: not a version."""
    m = _VERSION.fullmatch(version)
    if not m:
        return None
    stage = {"a": 0, "b": 1, "rc": 2, None: 3}[m[4]]
    return int(m[1]), int(m[2]), int(m[3]), stage, int(m[5] or 0)


def installed_with(system: str = sys.platform) -> str:
    """"apt", "brew", "file" (the .deb without the repository, the .dmg, the setup.exe) or "wheel"."""
    if not _server.packaged():
        return "wheel"
    if system == "linux" and os.path.exists(APT_SOURCE):
        return "apt"
    if system == "darwin" and any(os.path.isdir(d) for d in CASKS):
        return "brew"
    return "file"


def _get(path: str):
    """The answer of the API, or None when there is no such thing (404)."""
    ask = urllib.request.Request(API + path, headers={"Accept": "application/vnd.github+json", "User-Agent": "officepress"})
    try:
        with urllib.request.urlopen(ask, timeout=15) as r:
            return json.loads(r.read(2_000_000))
    except urllib.error.HTTPError as e:
        e.close()
        if e.code == 404:
            return None
        raise SiteError(f"GitHub: {e.code}")
    except (OSError, ValueError) as e:
        raise SiteError(f"GitHub: {type(e).__name__}")


def check(current: str = __version__, system: str = sys.platform) -> Update | None:
    """The newest version for this PC, or None when the one in use is the newest. A version that is
    not an alpha, a beta or a candidate is not offered one of those. Raises SiteError."""
    now = order(current)
    tags = _get("/git/matching-refs/tags/" + TAG)
    if now is None or not isinstance(tags, list):
        raise SiteError("GitHub: ?")
    head = "refs/tags/" + TAG
    found = set()
    for x in tags:
        ref = str(x.get("ref", "")) if isinstance(x, dict) else ""
        if ref.startswith(head) and order(ref[len(head):]):
            found.add(ref[len(head):])
    if not found:
        raise SiteError("GitHub: ?")
    way = installed_with(system)
    end = WHEEL if way == "wheel" else FILES.get(system, WHEEL)
    newer = [v for v in found if order(v) > now and (now[3] < 3 or order(v)[3] == 3)]
    for v in sorted(newer, key=order, reverse=True)[:5]:
        release = _get("/releases/tags/" + TAG + v)     # None: the tag is there, the release is not yet
        files = release.get("assets") if isinstance(release, dict) else None
        if any(isinstance(f, dict) and str(f.get("name", "")).endswith(end) for f in files or []):
            return Update(v, PAGE + TAG + v, COMMANDS.get(way, ""))
    return None
