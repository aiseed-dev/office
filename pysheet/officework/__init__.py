# -*- coding: utf-8 -*-
"""officework — an engine that does not break forms, and a way to drive office apps.

    from officework import sheet             # xlsx, ods and .sheet.adoc files. No app needed
    from officework import doc               # docx, odt, .adoc and .md files. No app needed
    from officework.app import sheet as xw   # the workbook that is open in aiseed office
    from officework.app import doc           # the document that is open in aiseed office

`officework.app.sheet` and `officework.app.doc` were `officework.calc` and
`officework.writer` before 0.21. The old names still work.

The **engine** is Rust (pyo3). It keeps the original as the source of truth and
writes back only what changed, so borders, merged cells, column widths and shapes
are not broken the way openpyxl breaks them. docx works the same way: styles,
headers, shapes and tracked changes do not fall apart the way python-docx makes
them. Anything that could not be read is listed in `unsupported` (nothing is
dropped silently). A pptx engine is planned in the same namespace
(officework.slide).

The **connection** is pure Python. It sends JSON one line at a time to a socket
(the path in the environment variable OFFICEWORK_SOCK when a macro of the app set
it, otherwise $XDG_RUNTIME_DIR/aiseed-office/aiseed-office.sock, or aiseed-office-UID/ in
the system's temporary folder when the path would go over the 108-character limit
of AF_UNIX). A macro of the app gets its own socket, which reaches only its own
book or document. The connection stays **inside this machine** and never goes
out to the network.

For spreadsheets, use `from officework.app import sheet as xw` (Book / Range in the
xlwings style). For documents, use `from officework.app import doc`
(`doc.Doc.attach()`; the block names of `officework.doc`).
To search the files of a folder as the app's dialog does, use
`officework.search(folder, "見積書 -下書き")`.
"""

import json
import os
import socket

# エンジン(Rust)。橋だけを使うときは無くてよいが、**黙って None にしない** —
# 触ったときに、入っていない理由をそのまま見せる。
# sheet.py / _doc.py は _sheet(Rust)を包んだ純 Python の互換層
# (openpyxl / python-docx の口。台帳: docs/pysheet-compat.ja.md)
try:
    from . import sheet  # noqa: F401
    from . import _doc as doc  # noqa: F401
    # **長さと色は本家と同じ置き場にも出します**(2026-09-01)。
    # 本家の見本は `docx.shared.Pt` と書くので、`officework.shared.Pt`
    # でも通るようにします
    from . import shared  # noqa: F401
    from . import enum  # noqa: F401
    # **文書を作る口は頭にも置きます**(2026-09-01)。本家は
    # `docx.Document()` と書くので、`officework.Document()` でも通します
    from ._doc import Document  # noqa: F401
    # **表計算も本家と同じ置き場に出します**(2026-09-01)。openpyxl は
    # `openpyxl.Workbook()` と `openpyxl.styles` と書きます
    from . import styles  # noqa: F401
    from . import utils  # noqa: F401
    from .sheet import Workbook, load_workbook  # noqa: F401
    # The folder search of the app's dialog "Search a folder"
    from ._search import search  # noqa: F401
    # The readings of a Japanese text (the Mozc dictionary, an add-on)
    from ._yomi import yomi, yomi_parts  # noqa: F401
    _sheet_error = None
except Exception as e:  # pragma: no cover
    # **名前を作らない** — None を入れると from officework import sheet が
    # 黙って None を返し、後で意味不明な AttributeError になる
    _sheet_error = e


def __getattr__(name):
    # sheet も doc も同じ拡張(_sheet.so)の中にいるので、読めない理由は1つ
    if name in ("sheet", "doc", "shared", "enum", "Document",
                "styles", "utils", "Workbook", "load_workbook", "search",
                "yomi", "yomi_parts"):
        raise ImportError(
            "officework のエンジン(_sheet)が読めません: {!r}".format(_sheet_error)
        ) from _sheet_error
    raise AttributeError(name)


class OfficeworkError(RuntimeError):
    pass


# 旧名との互換
JoofficeError = OfficeworkError
JocalcError = OfficeworkError


def sock_path(app):
    # **Windows ではアプリはソケットを作らない**(2026-08-20 発注者の決め)。
    # ここで理由を言って断る — 黙って進むと AF_UNIX が無いという
    # 分かりにくいエラーで落ちる
    if os.name == "nt":
        raise OfficeworkError(
            "Windows ではアプリのソケットを作らないので、橋(officework.app.sheet)は"
            "使えません。エンジン(officework.sheet / officework.doc)は"
            "そのまま使えます"
        )
    # A macro the app started gets the path of its own socket here
    own = os.environ.get("OFFICEWORK_SOCK")
    if own:
        return own
    base = os.environ.get("XDG_RUNTIME_DIR")
    if base:
        p = os.path.join(base, "aiseed-office", app + ".sock")
        if len(p.encode()) <= 90:
            return p
    # The same rule as ops::sock_path in Rust: the system's temporary folder
    # (TMPDIR, which is not /tmp on the Mac), and the uid from /proc/self,
    # which is 0 where there is no /proc (the Mac). Using /tmp and the real
    # uid missed the app on the Mac
    import tempfile

    uid = os.stat("/proc/self").st_uid if os.path.exists("/proc/self") else 0
    folder = os.path.join(tempfile.gettempdir(), "aiseed-office-{}".format(uid))
    # The folder has a predictable name, so use it only when it is ours and
    # private (a real folder, owned by this user, closed to group and others).
    # The same rule as sock_dir_is_private in ops: a folder of ours that others
    # could read but never write (0755, made by older versions) is narrowed
    # to 0700 and used
    try:
        st = os.lstat(folder)
    except FileNotFoundError:
        st = None
    if st is not None:
        import stat

        mode = stat.S_IMODE(st.st_mode)
        if (
            not stat.S_ISDIR(st.st_mode)
            or st.st_uid != os.geteuid()
            or mode & 0o022
        ):
            raise OfficeworkError(
                "フォルダー {} は他の人のものか、他の人も書けるので、"
                "使いません".format(folder)
            )
        if mode & 0o077:
            os.chmod(folder, 0o700)
    return os.path.join(folder, app + ".sock")


def app_name(alone="calc"):
    """**橋の話し相手の名前。**

    配るのは `aiseed-office` の1本です。ただし calc と writer の
    単体は開発と試験の道具として残るので、**そちらが動いていればそちらへ
    繋ぎます** — 手元で単体を起こして試している人の邪魔をしないためです。

    どちらも動いていなければ `aiseed-office` を返します(起こす相手)。
    """
    if os.name == "nt" or os.environ.get("OFFICEWORK_SOCK"):
        return "aiseed-office"
    for each in ("aiseed-office", alone):
        try:
            if _alive(sock_path(each)):
                return each
        except OfficeworkError:
            break
    return "aiseed-office"


def _alive(path):
    """そのソケットに**今つながるか**。ファイルがあるだけでは足りない —
    落ちたアプリのソケットは残るので、存在で見ると死んだ相手を選んで
    「つながりません」になる(2026-09-05、Claude Code の道具で実際に踏んだ)。
    """
    if not os.path.exists(path):
        return False
    try:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.settimeout(0.5)
        s.connect(path)
        s.close()
        return True
    except OSError:
        return False


def _find_app(app):
    """アプリの実行ファイルを探す。**Python が主なので、こちらが起こす**
    (発注者 2026-08-15「主従が逆転」)。

    探し方は `officework.app` の1本に集める — 2箇所に書くと必ずずれる
    (実際、wheel に同梱していた頃、その実行ファイルをこちらが見て
    いなかった)。
    """
    from .app import _exe

    return _exe(app)


def launch(app, path=None, wait=20.0):
    """アプリを起こして、繋がるまで待つ。既に動いていれば何もしない。

    **openpyxl は画面を持たなかった。** aiseed office は画面があるので、
    Python から呼べば**画面が出て、そこを操れる**(発注者 2026-08-15)。

    画面は**この荷物には入っていません**(2026-08-21)。機械に入っている
    物を探して起こします。無ければ入れ方を言います。
    """
    import subprocess
    import time

    if os.path.exists(sock_path(app)):
        try:
            call(app, "ping")
            return False          # もう動いている
        except OfficeworkError:
            pass                  # 死んだソケットが残っているだけ
    exe = _find_app(app)
    if not exe:
        # **入れ方まで言います**(2026-08-21)。画面は別の荷物になったので、
        # 「見つかりません」だけでは、どこから取ればいいか分かりません
        from .app import _HOWTO

        raise OfficeworkError(_HOWTO)
    args = [exe] + ([os.path.abspath(path)] if path else [])
    subprocess.Popen(
        args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True
    )
    limit = time.time() + wait
    while time.time() < limit:
        try:
            call(app, "ping")
            return True
        except OfficeworkError:
            time.sleep(0.2)
    raise OfficeworkError(
        "{} を起こしましたが、{:.0f} 秒たっても繋がりません".format(app, wait)
    )


def call(app, cmd, **kw):
    req = {"cmd": cmd}
    req.update(kw)
    try:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        # The app answers when the work is done; a large file takes long. An app that hangs says
        # so after 5 seconds
        s.settimeout(120.0)
        s.connect(sock_path(app))
    except OSError as e:
        raise OfficeworkError(
            "{} に繋がりません({}: {})。"
            "officework.launch({!r}) で起こせます".format(
                app, sock_path(app), e, app
            )
        ) from None
    try:
        s.sendall((json.dumps(req, ensure_ascii=False) + "\n").encode("utf-8"))
        buf = b""
        while not buf.endswith(b"\n"):
            chunk = s.recv(65536)
            if not chunk:
                break
            buf += chunk
    finally:
        s.close()
    resp = json.loads(buf.decode("utf-8"))
    if "err" in resp:
        raise OfficeworkError(resp["err"])
    return resp
