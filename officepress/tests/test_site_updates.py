# Tests of 更新を確認: the order of the versions, which version is offered for each system, what is
# asked of GitHub, and the answers that are refused. A web server of the test plays GitHub; no
# network is used. Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_updates.py
import http.server
import json
import os
import re
import sys
import tempfile
import threading

for name in ("http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"):
    os.environ.pop(name, None)

import officepress  # noqa: E402
from officepress import _updates as updates  # noqa: E402
from officepress.site import SiteError  # noqa: E402


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


# the version that the app compares is the one of the package
here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
with open(os.path.join(here, "pyproject.toml"), encoding="utf-8") as f:
    check(re.search(r'^version = "(.*)"$', f.read(), re.M)[1] == officepress.__version__, "__init__.py and pyproject.toml")

names = ["0.1.0a2", "0.1.0a10", "0.1.0b1", "0.1.0rc1", "0.1.0", "0.1.1a1", "0.2.0", "0.10.0", "1.0.0"]
check(sorted(reversed(names), key=updates.order) == names, "the order")
check([updates.order(x) for x in ("", "0.1", "0.1.0a", "0.1.0-alpha.1", "v0.1.0", "0.1.0a2/..", "0.1.0\n")] == [None] * 7, "not versions")

asked, answers = [], {}


class GitHub(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        asked.append((self.path, dict(self.headers)))
        code, body = answers.get(self.path, (404, {"message": "Not Found"}))
        data = body if isinstance(body, bytes) else json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *a):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), GitHub)
threading.Thread(target=server.serve_forever, daemon=True).start()
updates.API = f"http://127.0.0.1:{server.server_port}"
LIST = "/git/matching-refs/tags/officepress-v"


def github(**releases):
    """The tags and their files: `v0_1_0a3=["deb", "exe"]`; None for a tag without a release."""
    asked.clear()
    answers.clear()
    tags = [k[1:].replace("_", ".") for k in releases]
    answers[LIST] = (200, [{"ref": "refs/tags/officepress-v" + v} for v in tags])
    for v, files in zip(tags, releases.values()):
        if files is not None:
            answers["/releases/tags/officepress-v" + v] = (200, {
                "html_url": "https://example.com/bad", "assets": [{"name": {
                    "deb": f"aiseed-press_{v}_amd64.deb", "dmg": f"aiseed-press-{v}-macos-arm64.dmg", "whl": f"officepress-{v}-py3-none-any.whl",
                    "exe": f"officepress-{v}-windows-x86_64-setup.exe"}[f], "browser_download_url": "https://example.com/bad"} for f in files]})


def found(current, system="linux"):
    u = updates.check(current, system)
    return u and u.version


def fails(current="0.1.0a2"):
    try:
        updates.check(current, "linux")
    except SiteError:
        return True
    return False


real = updates.installed_with
updates.installed_with = lambda _system=None: "file"
github(v0_1_0a2=["deb", "dmg"], v0_1_0a10=["deb", "exe"], v0_1_0a9=["deb", "dmg", "exe"])
u = updates.check("0.1.0a2", "linux")
check(u == updates.Update("0.1.0a10", "https://github.com/aiseed-dev/office/releases/tag/officepress-v0.1.0a10"), u)
# plain requests, which say nothing about this PC or the version in use
check([p for p, _h in asked] == [LIST, "/releases/tags/officepress-v0.1.0a10"], asked)
check(all(set(h) <= {"Host", "Accept", "Accept-Encoding", "Connection", "User-Agent"} and h["User-Agent"] == "officepress"
          for _p, h in asked), asked)
check(found("0.1.0a10") is None and found("0.1.0a11") is None and found("0.1.0") is None, "nothing newer")
check(len(asked) == 5, "one request is enough when there is nothing newer")
check(found("0.1.0a2", "win32") == "0.1.0a10" and found("0.1.0a2", "darwin") == "0.1.0a9", "the newest one with the file of the system")
check(found("0.1.0a9", "darwin") is None, "the .dmg of the newest one is not there yet")
github(v0_1_0a2=["deb"], v0_1_0a3=None)
check(found("0.1.0a2") is None, "a tag without a release")
github(v0_1_0=["deb"], v0_2_0a1=["deb"])
check(found("0.1.0") is None and found("0.1.0a2") == "0.2.0a1", "an alpha is offered to the users of an alpha only")
github(v0_1_0a2=["deb"])
answers[LIST][1].extend([{"ref": "refs/tags/officepress-v9.9.9/../../x"}, {"ref": "refs/tags/app-v9.9.9"}, {"ref": 5}, "x"])
check(found("0.1.0a2") is None, "names that are not versions")

# apt and brew: the command. A wheel: the file is the wheel
github(v0_1_0a3=["deb", "dmg", "whl"])
for way, command in (("apt", "sudo apt update && sudo apt upgrade"), ("brew", "brew update && brew upgrade"), ("wheel", ""), ("file", "")):
    updates.installed_with = lambda _system=None, way=way: way
    check(updates.check("0.1.0a2", "darwin" if way == "brew" else "linux").command == command, way)
github(v0_1_0a3=["deb"])
updates.installed_with = lambda _system=None: "wheel"
check(found("0.1.0a2") is None, "no wheel")
updates.installed_with = real

# how it was installed
packaged, d = updates._server.packaged, tempfile.mkdtemp(prefix="ow-updates-")
updates._server.packaged = lambda: False
check(real("linux") == "wheel", "a Python that is not the one of the package")
updates._server.packaged = lambda: True
updates.APT_SOURCE, updates.CASKS = os.path.join(d, "a.sources"), (os.path.join(d, "Caskroom"),)
check([real(s) for s in ("linux", "darwin", "win32")] == ["file"] * 3, "by hand")
open(updates.APT_SOURCE, "w").close()
os.mkdir(updates.CASKS[0])
check([real(s) for s in ("linux", "darwin", "win32")] == ["apt", "brew", "file"], "apt and brew")
updates._server.packaged = packaged
os.remove(updates.APT_SOURCE)
os.rmdir(updates.CASKS[0])
os.rmdir(d)

# answers that say nothing
for body in ((200, []), (200, {}), (200, b"<html>"), (403, {"message": "rate limit"}), (500, b"")):
    github()
    answers[LIST] = body
    check(fails(), body)
github(v0_1_0a3=["deb"])
answers["/releases/tags/officepress-v0.1.0a3"] = (500, b"")
check(fails(), "the second request fails")
github(v0_1_0a3=["deb"])
check(fails("dev"), "the version in use is not a version")
server.shutdown()
server.server_close()
check(fails(), "no network")
print("ok")
