# -*- coding: utf-8 -*-
"""aiseed office, the app: starting it, and working on what is open in it.

* ``officework.app.sheet``: the open workbook (Book, Range... in the shape of xlwings)
* ``officework.app.doc``: the open document, by blocks

They need the running app. To read and write a file without it, use
``officework.sheet`` (xlsx, ods, .sheet.adoc) and ``officework.doc`` (docx, odt,
.adoc, .md). This module itself is the command ``aiseed-office``.

アプリ(aiseed office)を起こすコマンド。

    aiseed-office                   窓を開く
    aiseed-office 台帳.xlsx         そのファイルを開く
    aiseed-office 報告.docx         同じ窓の別のタブで開く
    aiseed-office --install-desktop アプリの一覧に出す(Linux)
    aiseed-office --help            何ができるかを見る

表も文書も同じ窓のタブで開くので、コマンドは 1 本です。

**実行ファイルはこの wheel に入っていません。** このコマンドは、機械に入っている
aiseed office を探して起こすだけです。入っていなければ、入れ方を言って
終わります。

画面(aiseed office)は deb / tar.gz / dmg / setup.exe / Flatpak で配ります。
実行ファイルの名前は `aiseed-office` です(2026-12-16 の決め。DESIGN
「決め: リポジトリは office、アプリは aiseed office、エンジンは officework」)。
pip の名前(`officework`)はエンジンの名前で、変えません。
"""

import os
import subprocess
import sys

APP = "aiseed-office"

# 開ける物の MIME 型。**受け渡しの2つ(xlsx / docx)と、うちの形**。
# `.adoc` と `.sheet.adoc` には決まった MIME 型が無いので、
# `text/x-asciidoc` を使います(asciidoctor の界隈で通っている名前)
MIMES = (
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "text/x-asciidoc",
)


def _exe(app=APP):
    """機械に入っているアプリを探す。環境変数 → 手元の木 → PATH →
    macOS と Windows の、入れた先のフォルダー。

    **wheel の中は見ません**(2026-08-21)。同梱をやめたので、そこには
    ありません。見に行くと「あるはずの所に無い」という遠回りな失敗の仕方に
    なります。
    """
    name = app + (".exe" if sys.platform == "win32" else "")
    here = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # officework/
    # (1) 名指し(別の場所に入れた場合・開発中)
    env = os.environ.get("OFFICEWORK_" + app.upper().replace("-", "_"))
    if env and os.path.exists(env):
        return env
    # (2) 手元の木(officework をソースから触っているとき)
    for up in range(2, 6):
        root = os.path.abspath(os.path.join(here, *([".."] * up)))
        p = os.path.join(root, "target", "release", name)
        if os.path.exists(p):
            return p
    # (3) PATH(deb / Flatpak で入れた物はここに出ます。setup.exe の物は出ません)
    found = _on_path(name)
    if found:
        return found
    # (4) macOS: PATH に出ない .dmg の中身(packaging/make-macos.sh の
    # `aiseed office.app/Contents/MacOS/aiseed-office`)
    if sys.platform == "darwin" and app == APP:
        for base in ("/Applications", os.path.expanduser("~/Applications")):
            p = os.path.join(base, "aiseed office.app", "Contents", "MacOS", app)
            if os.path.exists(p):
                return p
    # (5) Windows: setup.exe does not put the app on PATH
    if sys.platform == "win32" and app == APP:
        for p in _windows_places(name):
            if os.path.exists(p):
                return p
    return None


# The uninstall entry Inno Setup writes for the app: `AppId` of
# packaging/windows/aiseed-office.iss with "_is1" after it
_INNO_KEY = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F3A6C21-7B4E-4E2A-9C1D-0A5E2B7D3F60}_is1"


def _windows_places(name):
    """Where setup.exe may have put the app, most certain first: the folder
    its uninstall entry names (installed for the user, then for the machine),
    then the folders it proposes (`{autopf}\\aiseed office`: under the user's
    Programs without administrator rights, under Program Files with them)."""
    out = []
    try:
        import winreg

        for root in (winreg.HKEY_CURRENT_USER, winreg.HKEY_LOCAL_MACHINE):
            try:
                with winreg.OpenKey(root, _INNO_KEY) as k:
                    out.append(os.path.join(winreg.QueryValueEx(k, "InstallLocation")[0], name))
            except OSError:
                pass
    except ImportError:
        pass
    local, machine = os.environ.get("LOCALAPPDATA"), os.environ.get("ProgramFiles")
    if local:
        out.append(os.path.join(local, "Programs", "aiseed office", name))
    if machine:
        out.append(os.path.join(machine, "aiseed office", name))
    return out


# pip's launcher of this package has the app's name (`[project.scripts]`
# aiseed-office = "officework.app:main"), and with a venv activated its folder
# is first on PATH. Taking it for the app made the launcher start itself
# without end (0.12.0 and 0.13.0). So the lookup skips it, and a launcher that
# was started as the app says so and stops.
_MARK = b"officework.app"
# What the launcher tells the process it starts: the path it took for the app
_STARTED = "OFFICEWORK_STARTED_AS_APP"


def _is_launcher(path):
    """True for pip's launcher of this package, of any environment.

    A launcher is a script that imports `officework.app`: a text file on
    Linux and macOS, and on Windows an .exe with a zip at its end that holds
    the script as `__main__.py`. The app itself is neither. A script that
    wraps the app (the tar.gz has one) does not name `officework.app` and is
    not taken for a launcher.
    """
    import zipfile

    try:
        with open(path, "rb") as f:
            head = f.read(2048)
            f.seek(0, os.SEEK_END)
            f.seek(max(0, f.tell() - 4096))
            tail = f.read()
        if _MARK in head or _MARK in tail:
            return True
        if zipfile.is_zipfile(path):
            with zipfile.ZipFile(path) as z:
                if "__main__.py" in z.namelist():
                    return _MARK in z.read("__main__.py")
    except (OSError, zipfile.BadZipFile):
        pass
    return False


def _on_path(name):
    """The first `name` on PATH that can be run and is not pip's launcher"""
    for folder in os.environ.get("PATH", "").split(os.pathsep):
        if not folder:
            continue
        p = os.path.join(folder, name)
        if os.path.isfile(p) and os.access(p, os.X_OK) and not _is_launcher(p):
            return p
    return None


def _child_env(exe):
    """The environment for the process started as the app: it says which
    file was started, so that a launcher started by mistake can tell"""
    env = dict(os.environ)
    env[_STARTED] = os.path.realpath(exe)
    return env


def _started_as_app():
    """True when this process is a launcher that another launcher (or
    `officework.flet.run`) started in place of the app"""
    mark = os.environ.get(_STARTED)
    if not mark:
        return False
    me = sys.argv[0]
    for mine in (me, me + ".exe"):  # pip's script drops ".exe" from argv[0]
        try:
            if os.path.samefile(mine, mark):
                return True
        except OSError:
            pass
    return False


# **入れ方**。無いものを「無い」とだけ言って終わらせません
_HOWTO = (
    "画面(aiseed office)がこの機械に入っていません。\n"
    "この pip の荷物は docx / xlsx のファイル操作エンジンで、\n"
    "画面は別に配っています:\n"
    "  https://github.com/aiseed-dev/office/releases\n"
    "  (Linux は .deb / Flatpak、mac は .dmg、Windows は setup.exe)\n\n"
    "別の場所に入れてあるなら、OFFICEWORK_AISEED_OFFICE に径路を入れてください。\n\n"
    "ファイルを触るだけなら画面は要りません:\n"
    "    from officework import sheet, doc"
)


# **画面が要る物**。wheel には入れられない(pip はシステムの共有ライブラリを
# 入れられない)ので、無ければ入れ方を言う。Debian 系の名前で書き、
# 他の配り物では apt が無いことを断る
_APT = (
    "libxkbcommon0 libxkbcommon-x11-0 libxcb1 libxcb-xkb1 libfontconfig1 "
    "fonts-noto-cjk"
)


def _missing_libs(exe):
    """繋ぎ先で見つからない共有ライブラリの名前(Linux だけ)。

    **黙って落ちるのを防ぐため。** 無い状態で起こすと、端末に ld の
    そっけない1行が出るだけで、何を入れればいいか分からない。
    """
    if not sys.platform.startswith("linux"):
        return []
    try:
        out = subprocess.run(
            ["ldd", exe], capture_output=True, text=True, timeout=10
        ).stdout
    except Exception:
        return []  # ldd が無い機械では黙って先へ(判断材料が無い)
    return [l.split("=>")[0].strip() for l in out.splitlines() if "not found" in l]


def _libs_message(exe):
    """見つからない共有ライブラリがあるときの説明。無ければ None"""
    lack = _missing_libs(exe)
    if not lack:
        return None
    return (
        "画面を出すのに要るライブラリがこの機械にありません:\n"
        "  " + "\n  ".join(lack) + "\n\n"
        "pip では入れられないので、機械の側で入れてください。\n"
        "Debian / Ubuntu なら:\n"
        "  sudo apt install " + _APT + "\n"
        "(他の配り物では名前が違います。日本語のフォントも要ります)"
    )


def _run(argv):
    # Started in place of the app: starting anything again would not end
    if _started_as_app():
        sys.exit(_HOWTO)
    exe = _exe()
    if not exe:
        sys.exit(_HOWTO)
    msg = _libs_message(exe)
    if msg:
        sys.exit(msg)
    # **待たない。** アプリは窓を開けて動き続けるので、端末は返す
    if sys.platform == "win32":
        subprocess.Popen([exe] + argv, env=_child_env(exe))
    else:
        subprocess.Popen([exe] + argv, env=_child_env(exe), start_new_session=True)
    return 0


def install_desktop():
    """アプリの一覧に出す(Linux の .desktop を置く)。

    pip で入れると、実行ファイルはあるがアプリの一覧には出ません。
    これを一度走らせると出ます(消すときは --uninstall-desktop)。
    """
    if sys.platform != "linux":
        print("この口は Linux 用です(mac と Windows では要りません)")
        return 1
    exe = _exe()
    if not exe:
        sys.exit(_HOWTO)
    share = os.path.expanduser("~/.local/share/applications")
    os.makedirs(share, exist_ok=True)
    path = os.path.join(share, "dev.aiseed.office.desktop")
    with open(path, "w", encoding="utf-8") as f:
        f.write(
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=aiseed office\n"
            "Comment=表計算と文書\n"
            "Exec={} %f\n"
            "Terminal=false\n"
            "Categories=Office;Spreadsheet;WordProcessor;\n"
            "MimeType={};\n".format(exe, ";".join(MIMES))
        )
    subprocess.run(["update-desktop-database", share], capture_output=True)
    print("アプリの一覧に出しました:")
    print("  ", path)
    return 0


def uninstall_desktop():
    share = os.path.expanduser("~/.local/share/applications")
    n = 0
    for each in ("dev.aiseed.office.desktop",):
        p = os.path.join(share, each)
        if os.path.exists(p):
            os.remove(p)
            n += 1
    print("{} 件を消しました".format(n))
    return 0


def main():
    """`aiseed-office` を打ったとき。**引数があればそのまま窓へ渡す**"""
    args = sys.argv[1:]
    if args and args[0] == "--install-desktop":
        return install_desktop()
    if args and args[0] == "--uninstall-desktop":
        return uninstall_desktop()
    if args and args[0] in ("--help", "-h"):
        return _help()
    return _run(args)


def _help():
    print("aiseed office — 表計算と文書。Python でマクロが書けます。\n")
    print("  aiseed-office [ファイル]           窓を開く")
    print("  aiseed-office --install-desktop    アプリの一覧に出す(Linux)")
    print()
    print("Python から使う(こちらが主):")
    print("    from officework.app import sheet as xw")
    print("    wb = xw.Book()          # aiseed office が起ち上がる")
    print('    wb.sheets[0]["A1"].value = "こんにちは"')
    print()
    print("ファイルだけ触る(アプリは要りません):")
    print("    from officework import sheet, doc")
    print()
    print("  aiseed-office: {}".format(_exe() or "見つかりません"))
    return 0

