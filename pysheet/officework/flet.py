"""The spreadsheet, the document and the form as controls of a Flet program.

    import flet as ft
    from officework.flet import Sheet, Doc, Form, run

    def main(page: ft.Page):
        sh = Sheet(src="orders.xlsx", sheet="Orders", expand=True,
                   watch="A2:F500", on_change=changed)
        page.add(sh)

    async def changed(e):
        df = await e.control.read_df("A1:F500")

    run(main)       # the window of aiseed office
    ft.run(main)    # Flet's own window: the same program

The three controls are the same ones that `flet_office` gives. A control decides
which window it is in when it is placed (`in_window()`): in the aiseed office
window (`run`) a Sheet or a Doc is the editable grid or document of that window;
in Flet's own window (`ft.run`) it draws the pages as they print. A Form draws
its pages with Flet's `Stack` and `Canvas` in both windows (the aiseed office
window draws those two), and its fields can be written in both. They are made in
`_flet_view.py`; the controls of the aiseed office
window are `_EmbeddedSheet` and `_EmbeddedDoc` below, whose wire names (`_c`)
are `OfficeworkSheet` and `OfficeworkDoc`. The Flet client from the Flutter
project does not know those two and shows "OfficeworkSheet (not supported)",
so they are never sent to it.

Importing this module imports `flet`; the rest of officework does not.
The rules are in docs/design/flet-client.ja.adoc, "表計算と文書の部品".

A DataFrame never goes through msgpack. `write_df` turns it into the bytes
of an Arrow IPC stream (any object with `__arrow_c_stream__`: polars,
pyarrow, pandas), sends them on the control's data channel and then calls
the method; `read_df` calls the method, which sends the bytes first and
then answers, and the bytes become a `polars.DataFrame` when polars is
installed (the Arrow-exporting `Frame` otherwise), as `Sheet.read_df` of
`officework.sheet` does.
"""

import asyncio
import contextlib
import json
import os
import shutil
import socket
import sys
import tempfile
from typing import Any, Optional

import flet as ft

from . import _sheet as _engine

__all__ = ["Sheet", "Doc", "Form", "run", "in_window"]

# True while `run` is running the program: the window is aiseed office. Set before
# Flet's server starts, so it holds when `main` is called and the controls are built.
# It is the one way a control learns the window: the Flet client does not say what it
# is, and `ft.run` never sets it.
_IN_WINDOW = False


def in_window() -> bool:
    """True when the program runs in the aiseed office window (it was started with
    `officework.flet.run`); False in Flet's own window."""
    return _IN_WINDOW

# How long a DataFrame call waits for the window to open the data channel
# (it opens when the control is shown)
_CHANNEL_WAIT = 10.0


def _absolute(path) -> Optional[str]:
    """`src` is opened by the window, whose working folder is not the
    program's: send an absolute path"""
    if path is None or path == "":
        return None
    return os.path.abspath(os.path.expanduser(os.fspath(path)))


def _grid(values) -> list:
    """The two-dimensional list `set` takes: a value is one cell, a list
    of values one row, a list of lists the rows"""
    if not isinstance(values, (list, tuple)):
        return [[_cell(values)]]
    if all(isinstance(v, (list, tuple)) for v in values):
        return [[_cell(c) for c in row] for row in values]
    if any(isinstance(v, (list, tuple)) for v in values):
        raise ValueError("values: rows must all be lists, or none of them")
    return [[_cell(c) for c in values]]


def _cell(v) -> Any:
    if v is None or isinstance(v, (bool, int, float, str)):
        return v
    return str(v)


def _rows_of_array(arr) -> list:
    """The rows of a numpy array (or anything with the buffer protocol, or a list of
    lists) for `set`: a one-dimensional array is one column (the rule of cell functions
    that spill), a two-dimensional one its rows. numpy is not imported: the buffer is
    read with `memoryview`; an array of text, objects or dates goes through `tolist()`."""
    data = None
    try:
        data = memoryview(arr).tolist()
    except (TypeError, ValueError, NotImplementedError):
        tl = getattr(arr, "tolist", None)
        data = tl() if callable(tl) else arr
    if not isinstance(data, (list, tuple)):
        return [[_cell(data)]]
    if all(isinstance(v, (list, tuple)) for v in data):
        return [[_cell(c) for c in row] for row in data]
    if any(isinstance(v, (list, tuple)) for v in data):
        raise ValueError("an array has to be one-dimensional or two-dimensional")
    return [[_cell(c)] for c in data]


def _array_of_rows(rows: list):
    """What `read_array` returns: a float64 `ndarray` for numbers only (int64 when all of
    them are whole), bool for booleans only, otherwise the values as they are. Without numpy
    it is the list of rows."""
    flat = [v for r in rows for v in r]
    try:
        import numpy as np
    except ImportError:
        return rows
    if flat and all(isinstance(v, bool) for v in flat):
        return np.array(rows, dtype=bool)
    if flat and all(isinstance(v, (int, float)) and not isinstance(v, bool) for v in flat):
        whole = all(float(v).is_integer() for v in flat)
        return np.array(rows, dtype=np.int64 if whole else np.float64)
    return np.array(rows, dtype=object)


class _ArrowChannel:
    """The data channel of a control, for DataFrames. The window opens it
    when the control is shown and tells the control with the event
    `data_channel_open` (`flet/data_channel.py`)."""

    def __init__(self) -> None:
        self._channel = None
        self._opened: Optional[asyncio.Event] = None
        # The payload that arrived last, and a lock so that one DataFrame
        # call is in flight at a time (the bytes belong to the call)
        self.last: Optional[bytes] = None
        self._lock: Optional[asyncio.Lock] = None

    def lock(self) -> asyncio.Lock:
        if self._lock is None:
            self._lock = asyncio.Lock()
        return self._lock

    def _event(self) -> asyncio.Event:
        if self._opened is None:
            self._opened = asyncio.Event()
        return self._opened

    def attach(self, channel) -> None:
        self._channel = channel
        channel.on_bytes(self._on_bytes)
        self._event().set()

    def _on_bytes(self, payload: bytes) -> None:
        self.last = bytes(payload)

    async def get(self):
        if self._channel is None:
            try:
                await asyncio.wait_for(self._event().wait(), _CHANNEL_WAIT)
            except asyncio.TimeoutError:
                raise RuntimeError(
                    "the data channel is not open: the control has to be shown "
                    "in a window that is officework"
                ) from None
        return self._channel


@ft.control("OfficeworkSheet")
class _EmbeddedSheet(ft.LayoutControl):
    """A spreadsheet: the grid of officework's calc, drawn in the window.

    Editing, moving, selecting and calculating happen in the window; Python
    is told only when a value in `watch` is confirmed (`on_change`) and,
    when a handler is set, when the selection changes (`on_select`).
    Values are fetched with `get` and `read_df`, not mirrored in properties.
    """

    src: Optional[str] = None
    """The file to open (xlsx, ods, csv). Made absolute here. Empty: an empty sheet."""

    reloads: int = 0
    """Counted up to open the file of `src` again."""

    sheet: Optional[str] = None
    """The name of the sheet to show. Default: the first sheet."""

    read_only: bool = False
    """Typing is refused."""

    watch: Optional[str] = None
    """The range `on_change` is sent for, such as "A2:F500". None: the whole sheet."""

    show_headers: bool = True
    """Row numbers and column letters."""

    show_grid: bool = True
    """Grid lines."""

    zoom: ft.Number = 1.0

    history: bool = True
    """True: a save writes the version before it under `.jo-history/<file name>/`
    next to the file (up to 9 versions), as the application does. False: a save
    writes no `.jo-history` folder. Applies to `save()` and to Ctrl+S."""

    ribbon: bool = False
    """True: the ribbon (its tab row and its buttons) stands above the grid, inside
    the control's own room. There is no title row and no File tab: opening, saving
    and printing stay with your program. False: the grid only."""

    on_change: Optional[ft.ControlEventHandler["_EmbeddedSheet"]] = None
    """A value in `watch` was confirmed. `e.data` is the changed range as text
    ("C5", or "B2:D9" after a paste). One event per confirmed edit."""

    on_select: Optional[ft.ControlEventHandler["_EmbeddedSheet"]] = None
    """The selection changed. `e.data` is the selected range as text. Sent only
    when a handler is set."""

    on_warning: Optional[ft.ControlEventHandler["_EmbeddedSheet"]] = None
    """A save kept only part of the workbook because of its format. `e.data` is a
    list of str with one sentence, in the interface language. Sent after `save()`
    wrote a csv of a workbook with more than one sheet: only the current sheet
    was written (its values). Like Euro-Office, it is not sent when a file is
    opened, and not for xlsx or ods. Information only: the save is done, and
    nothing is raised or asked."""

    on_data_channel_open: Optional[ft.EventHandler[ft.DataChannelOpenEvent]] = None

    def init(self):
        super().init()
        self._arrow = _ArrowChannel()
        self.on_data_channel_open = self._on_channel

    def before_update(self):
        super().before_update()
        self.src = _absolute(self.src)

    def _on_channel(self, e: ft.DataChannelOpenEvent):
        if e.channel_name == "arrow":
            self._arrow.attach(self.get_data_channel(e.channel_id))

    # -- cells ------------------------------------------------------------

    async def get(self, range: str) -> list:
        """The calculated values of `range` ("B2" or "B2:D9") as a list of rows.
        A number is a float or int, text a str, a boolean a bool, an empty cell None."""
        r = await self._invoke_method("get", {"range": range})
        return r

    async def set(self, range: str, values) -> int:
        """Writes `values` from the first cell of `range`. Text that starts with
        "=" is a formula, formatting stays, and one call is one undo step.
        A value is one cell, a list of values one row, a list of lists the rows.
        Returns the number of cells written."""
        r = await self._invoke_method("set", {"range": range, "values": _grid(values)})
        return r

    # -- DataFrames ---------------------------------------------------------

    async def read_df(self, range: Optional[str] = None, header: bool = True):
        """The range (the used range when None) as a DataFrame; with `header`
        the first row names the columns. A `polars.DataFrame` when polars is
        installed, otherwise the Arrow-exporting `Frame` (`pyarrow.table(frame)`)."""
        ch = self._arrow
        async with ch.lock():
            await ch.get()
            ch.last = None
            res = await self._invoke_method("read_df", {"range": range, "header": header})
            data = ch.last
            ch.last = None
        size = res.get("size") if isinstance(res, dict) else None
        if data is None or size != len(data):
            raise RuntimeError(
                f"read_df: the table did not arrive (expected {size} bytes, got "
                f"{None if data is None else len(data)})"
            )
        frame = _engine.frame_from_ipc(data)
        try:
            import polars as pl
        except ImportError:
            return frame
        return pl.DataFrame(frame)

    async def write_df(self, df, at: str = "A1", header: bool = True) -> tuple:
        """Writes a DataFrame (polars, pyarrow or pandas) from `at`, the column names
        first when `header`. Formatting stays. Returns (rows, columns) written,
        the header counted."""
        data = _engine.frame_to_ipc(df)
        ch = self._arrow
        async with ch.lock():
            channel = await ch.get()
            # One socket: the bytes reach the window before the call does
            channel.send(data)
            res = await self._invoke_method(
                "write_df", {"at": at, "header": header, "size": len(data)}
            )
        return (res["rows"], res["cols"])

    # -- numpy ----------------------------------------------------------------

    async def write_array(self, arr, at: str = "A1") -> tuple:
        """Writes a numpy array (one- or two-dimensional; a one-dimensional array is one
        column) from `at`. numpy is not imported here. Formatting stays, one undo step.
        Returns (rows, columns) written."""
        rows = _rows_of_array(arr)
        if not rows:
            return (0, 0)
        await self.set(at, rows)
        return (len(rows), len(rows[0]))

    async def read_array(self, range: str):
        """The range as a numpy array: float64 for numbers only (int64 when all of them are
        whole), bool for booleans only, object otherwise. The list of rows when numpy is not
        installed. An empty cell is None (nan in a float array is not made up)."""
        return _array_of_rows(await self.get(range))

    # -- files --------------------------------------------------------------

    async def save(self, path: Optional[str] = None) -> str:
        """Saves to `path`, or to the file that was opened. Returns the path. A `.csv`
        path writes the values of the current sheet only, and the workbook stays tied
        to the file it was opened from; with more than one sheet it sends `on_warning`."""
        r = await self._invoke_method(
            "save", {"path": _absolute(path) if path else None}
        )
        return r


@ft.control("OfficeworkDoc")
class _EmbeddedDoc(ft.LayoutControl):
    """A document: the pages of officework's writer, drawn in the window."""

    src: Optional[str] = None
    """The file to open (docx, odt, adoc). Made absolute here. Empty: an empty document."""

    reloads: int = 0
    """Counted up to open the file of `src` again."""

    read_only: bool = False
    """Typing is refused."""

    pages: bool = True
    """True: sheets of paper one above the other. False: one continuous page."""

    history: bool = True
    """True: a save writes the version before it under `.jo-history/<file name>/`
    next to the file (up to 9 versions), as the application does. False: a save
    writes no `.jo-history` folder. Applies to `save()` and to Ctrl+S."""

    ribbon: bool = False
    """True: the ribbon (its tab row and its buttons) stands above the pages, inside
    the control's own room. There is no title row and no File tab: opening, saving
    and printing stay with your program. False: the pages only."""

    on_change: Optional[ft.ControlEventHandler["_EmbeddedDoc"]] = None
    """About a second after typing stopped. No data."""

    on_warning: Optional[ft.ControlEventHandler["_EmbeddedDoc"]] = None
    """A save lost everything but the text. `e.data` is a list of str with one
    sentence, in the interface language. Sent after `save()` or Ctrl+S wrote a
    plain-text format (txt, md, py, toml, json, csv) and the file that was opened
    was not in that format. Like Euro-Office, it is not sent when a file is
    opened, and it carries no note per element. Information only: the save is
    done, and nothing is raised or asked. `get_warnings()` has the notes the
    reader made when the file was opened."""

    def before_update(self):
        super().before_update()
        self.src = _absolute(self.src)

    # -- the blocks (the names and the answers of officework.app.doc) ----------

    async def _rpc(self, cmd: str, **kw) -> dict:
        req = {"cmd": cmd}
        req.update(kw)
        raw = await self._invoke_method("rpc", {"line": json.dumps(req, ensure_ascii=False)})
        resp = json.loads(raw)
        if "err" in resp:
            raise RuntimeError(resp["err"])
        return resp

    async def block_count(self) -> int:
        """The number of blocks (the numbers are 0 to block_count-1)."""
        return int((await self._rpc("status"))["blocks"])

    async def cursor_block(self) -> int:
        """The number of the block the cursor is in (the last block when the cursor is in a
        table or outside the body)."""
        return int((await self._rpc("cursor_block"))["block"])

    async def insert_at_cursor(self, adoc: str) -> int:
        """Inserts a piece of AsciiDoc after the block the cursor is in. Returns the number
        put in."""
        n = await self.block_count()
        at = min(await self.cursor_block() + 1, n)
        return await self.insert_blocks(at, adoc)

    async def outline(self) -> list:
        """The map of the document: ``[(number, level, text), ...]``. The title is level 0."""
        r = await self._rpc("outline")
        return [(h["index"], h["level"], h["text"]) for h in r["outline"]]

    async def blocks(self, start: int, end: Optional[int] = None) -> list:
        """Blocks ``start`` to ``end`` (both included) as ``[(number, stamp, AsciiDoc), ...]``.
        Pass the stamps to ``replace_blocks`` or ``delete_blocks`` to be refused when the
        block changed since it was read."""
        r = await self._rpc("read_blocks", **{"from": int(start), "to": int(start if end is None else end)})
        return [(b["index"], b["stamp"], b["adoc"]) for b in r["blocks"]]

    async def find_blocks(self, text: str) -> list:
        """The blocks that contain ``text``: ``[(number, the text around it), ...]``."""
        return [(h["index"], h["around"]) for h in (await self._rpc("find", text=text))["hits"]]

    async def replace_blocks(self, start: int, end: int, adoc: str, stamps=None) -> int:
        """Replaces blocks ``start`` to ``end`` by a piece of AsciiDoc. One undo step.
        Returns the number of blocks put in."""
        kw = {"from": int(start), "to": int(end), "adoc": adoc}
        if stamps:
            kw["stamps"] = ",".join(stamps)
        return int((await self._rpc("replace_blocks", **kw))["replaced"])

    async def insert_blocks(self, at: int, adoc: str) -> int:
        """Inserts a piece of AsciiDoc before block ``at`` (at the end when ``at`` is the
        number of blocks). Returns the number put in."""
        return int((await self._rpc("insert_blocks", at=int(at), adoc=adoc))["inserted"])

    async def delete_blocks(self, start: int, end: Optional[int] = None, stamps=None) -> int:
        """Deletes blocks ``start`` to ``end``. Returns the number deleted."""
        kw = {"from": int(start), "to": int(start if end is None else end)}
        if stamps:
            kw["stamps"] = ",".join(stamps)
        return int((await self._rpc("delete_blocks", **kw))["deleted"])

    async def fields(self) -> list:
        """The named fill-in fields as ``[(name, value), ...]``."""
        return [(f["name"], f["value"]) for f in (await self._rpc("fields")).get("values", [])]

    async def fill(self, name: str, value) -> int:
        """Writes ``value`` into every field named ``name``. Returns the number of fields
        written; a name that no field has stops with ``KeyError``."""
        n = int((await self._rpc("fill_fields", values=[[name, str(value)]])).get("filled", 0))
        if n == 0:
            raise KeyError("no fill-in field named {!r} (fields() lists the names)".format(name))
        return n

    async def get_adoc(self) -> str:
        """The text of the document as AsciiDoc."""
        return await self._invoke_method("get_adoc", {})

    async def set_adoc(self, text: str) -> None:
        """Replaces the document with `text`, written in AsciiDoc. One undo step."""
        await self._invoke_method("set_adoc", {"text": text})

    async def get_warnings(self) -> list:
        """What the reader noted when the file was opened, as a list of str
        (empty when there is nothing), such as elements it could not take in. The
        strings are in the language the engine writes them in. Information only;
        `on_warning` does not send them."""
        return await self._invoke_method("get_warnings", {})

    async def save(self, path: Optional[str] = None) -> str:
        """Saves to `path`, or to the file that was opened. Returns the path.
        A save to a plain-text format sends `on_warning`; the save is done either way."""
        return await self._invoke_method(
            "save", {"path": _absolute(path) if path else None}
        )


# The controls a program uses: the same three in both windows. They hold the
# embedded classes above when the program runs in the aiseed office window.
from ._flet_view import Doc, Form, Sheet  # noqa: E402

# ── the entry point: officework as the window of the program ────────────────
#
# `ft.run(main)` starts Flet's own window (the `flet-desktop` package, which
# `ft.run` installs from PyPI when it is missing, and which is found in a
# different way on each OS). `run(main)` does not use it. It runs Flet's
# socket server without a window (`view=None`, `flet/app.py` `run_async`:
# `is_socket_server` is true, no desktop package is touched, and the call
# waits on `terminate`) at an address chosen here, and starts the installed
# officework as `[exe, page_url, pid_file]`, the form that
# `officework/src/flet.rs` `parse` recognises.

# How long to wait for Flet's server to listen before giving up
_SERVER_WAIT = 15.0
# How long the window gets to end by itself after Flet closed the socket
_EXIT_WAIT = 3.0


def _is_windows() -> bool:
    return sys.platform == "win32"


def _free_tcp_port() -> int:
    """A port the OS has just given out on the loopback address"""
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def _choose_address():
    """Where Flet's server listens, decided here so that the page URL is known
    before the server starts. Returns `(page_url, port, uds_path)`.

    `flet/messaging/flet_socket_server.py` `start()`: TCP on Windows or when
    `port > 0` (`page_url` is `tcp://localhost:<port>`), a Unix socket
    otherwise (`page_url` is the path in `FLET_SERVER_UDS_PATH`, which
    `flet/app.py` reads in `__run_socket_server`).
    """
    if _is_windows():
        port = _free_tcp_port()
        return f"tcp://localhost:{port}", port, None
    # A fresh folder, so that the path is new and nobody else can put a file
    # there first (the folder is private to the user). Kept short: a socket
    # path is limited to about 100 characters on macOS.
    path = os.path.join(tempfile.mkdtemp(prefix="ow-"), "flet.sock")
    return path, 0, path


def _listening(page_url: str) -> bool:
    """True once Flet's server accepts connections.

    A Unix socket: the file exists. Flet binds and listens in the same turn
    of the event loop (asyncio's `create_unix_server`), and this check runs
    in that loop too, so the file is never seen between the two. TCP: a
    connection is tried and closed again at once; the server finds that no
    client registered and goes on waiting.
    """
    if page_url.startswith("tcp://"):
        host, _, port = page_url[len("tcp://"):].rpartition(":")
        try:
            socket.create_connection((host, int(port)), timeout=1).close()
            return True
        except OSError:
            return False
    return os.path.exists(page_url)


@contextlib.contextmanager
def _environ(**changes):
    """Sets (or, with None, removes) environment variables for a block"""
    saved = {k: os.environ.get(k) for k in changes}
    try:
        for k, v in changes.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
        yield
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


async def _serve(main, exe, page_url, port, pid_file, kw) -> None:
    """Runs Flet's server and the window, until either ends"""
    server = asyncio.ensure_future(ft.run_async(main, view=None, port=port, **kw))
    proc = None
    try:
        waited = 0.0
        while not _listening(page_url):
            if server.done():
                await server  # failed to start: raises why
                return
            if waited >= _SERVER_WAIT:
                raise RuntimeError(
                    "Flet's server did not start listening at " + page_url + ". "
                    "Flet starts a web server instead when FLET_FORCE_WEB_SERVER "
                    "is set or, on Linux, when DISPLAY is not set."
                )
            await asyncio.sleep(0.05)
            waited += 0.05
        from .app import _child_env

        proc = await asyncio.create_subprocess_exec(exe, page_url, pid_file, env=_child_env(exe))
        window = asyncio.ensure_future(proc.wait())
        await asyncio.wait({server, window}, return_when=asyncio.FIRST_COMPLETED)
        if not server.done():
            # The window was closed (or died): end Flet as Ctrl+C does.
            # Cancelling the task makes `await terminate.wait()` in
            # `run_async` raise, and its `finally` closes the connection.
            if window.result() != 0:
                print(f"officework: the window ended with code {window.result()}", file=sys.stderr)
            server.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await server
        else:
            await server  # Ctrl+C or an error; raises the error
    finally:
        if not server.done():
            server.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await server
        if proc is not None and proc.returncode is None:
            # Flet closed the socket, which ends the window (it exits on EOF)
            try:
                await asyncio.wait_for(proc.wait(), _EXIT_WAIT)
            except asyncio.TimeoutError:
                proc.terminate()
                await proc.wait()


def run(main, **kw) -> None:
    """Runs a Flet program with officework as its window; use it in place of
    `ft.run(main)`.

        run(main)

    Returns when the window is closed (the program's `main` and the Flet
    server end with it) or when Ctrl+C is pressed (the window closes).

    `kw` goes to Flet's `run_async`: `before_main`, `name`, `assets_dir`,
    `upload_dir`. The address and the window are chosen here, so `view`,
    `host` and `port` are not accepted.

    When officework (aiseed office) is not installed, the way to install it
    is printed and the program ends before Flet starts.
    """
    for k in ("view", "host", "port"):
        if k in kw:
            raise TypeError(f"run() does not take '{k}': the window is officework")
    from .app import _HOWTO, _exe, _libs_message

    exe = _exe()
    if not exe:
        sys.exit(_HOWTO)
    lacking = _libs_message(exe)
    if lacking:
        sys.exit(lacking)

    global _IN_WINDOW
    page_url, port, uds_path = _choose_address()
    folder = tempfile.mkdtemp(prefix="ow-")
    pid_file = os.path.join(folder, "window.pid")
    # `run_async` replaces the SIGINT and SIGTERM handlers and leaves its own
    # in place; put the program's back when it returns
    import signal

    saved = {s: signal.getsignal(s) for s in (signal.SIGINT, signal.SIGTERM)}
    _IN_WINDOW = True
    try:
        with _environ(FLET_SERVER_UDS_PATH=uds_path, FLET_SERVER_PORT=None):
            asyncio.run(_serve(main, exe, page_url, port, pid_file, kw))
    finally:
        _IN_WINDOW = False
        for s, h in saved.items():
            with contextlib.suppress(ValueError):  # not the main thread
                signal.signal(s, h)
        shutil.rmtree(folder, ignore_errors=True)
        if uds_path:
            shutil.rmtree(os.path.dirname(uds_path), ignore_errors=True)
