# -*- coding: utf-8 -*-
"""officework.app.doc: edits the document that is open in aiseed office, by blocks.

A macro attaches to the open document and reads and writes it by
block (a paragraph, a heading, a list item, a table). The names are the ones of
``officework.doc``, so a macro written against a file runs on the open document
when the open call is swapped::

    # on a file (no app needed)          # on the open document
    from officework import doc           from officework.app import doc
    d = doc.Document("a.docx")           d = doc.Doc.attach()
    d.replace_blocks(2, 2, "New text.")  d.replace_blocks(2, 2, "New text.")
    d.save("a.docx")                     d.save()

Only the blocks that are addressed change: the rest of a docx or an odt (the
formatting, pictures, fields, tracked changes) stays as it is. When Track changes
is on, the edits are recorded as changes like a person's. Everything a macro does
in one run is one step of Undo.

The connection is the one of ``officework.app.sheet``: JSON, one line at a time, over
the socket of the running app, on this machine only. A macro that the app runs
finds its document by the environment variable ``OFFICEWORK_DOC``.
"""

import contextlib
import os

from .. import OfficeworkError, app_name as _target_app, call as _shared_call

__all__ = ["Doc", "attach"]


def _call(cmd, **kw):
    # The app that runs a macro tells which document it belongs to; in the
    # combined app the request then goes to that tab, also when the person looks
    # at another one meanwhile
    doc = os.environ.get("OFFICEWORK_DOC")
    if doc and "doc" not in kw:
        kw["doc"] = doc
    return _shared_call(_target_app("writer"), cmd, **kw)


class Doc:
    """The document that is open in officework (the one the macro started from)."""

    def __init__(self):
        raise TypeError("use Doc.attach() (the document is the one that is open)")

    @staticmethod
    def attach():
        """Attach to the open document. Nothing is opened and nothing is started."""
        r = _call("ping")
        if r.get("showing") == "sheet" and not os.environ.get("OFFICEWORK_DOC"):
            raise OfficeworkError(
                "the tab that is shown is a workbook, not a document "
                "(open the document, or run the macro from it)"
            )
        d = Doc.__new__(Doc)
        _call("status")  # fails here, not later, when the app has no document
        return d

    # ---- the file ----

    @property
    def path(self):
        """The path of the open document, or None while it is not saved yet."""
        return _call("status").get("path") or None

    @property
    def name(self):
        p = self.path
        return os.path.basename(p) if p else None

    @property
    def read_only(self):
        """True while the document is only shown (a docx opened for viewing). Reading
        works; changing is refused with the reason."""
        return bool(_call("status").get("view_only"))

    @property
    def dirty(self):
        """True while the document has changes that are not saved."""
        return bool(_call("status").get("dirty"))

    def save(self, overwrite=False):
        """Save the document where it is (the same as Ctrl+S). When another program changed the
        file since the app read it, nothing is written and an error tells so;
        ``overwrite=True`` writes over it."""
        _call("save", **({"overwrite": True} if overwrite else {}))

    @property
    def format(self):
        """The name of the format the open document uses, or None when it names none (it
        then uses the ``標準`` of its folder). Assign a name to change it, like choosing
        it in the list of the right panel; ``None`` or ``"標準"`` takes the name away.
        One step of Undo. Only an ``.adoc`` or an ``.md`` can be changed::

            d = doc.Doc.attach()
            d.format = "通知文"
        """
        return _call("format").get("format")

    @format.setter
    def format(self, name):
        _call("set_format", name="" if name is None else str(name))

    @property
    def format_file(self):
        """The path of the file the format is read from, or None when none is (the
        built-in default is used)."""
        return _call("format").get("file")

    def export(self, path):
        """Write a copy as ``.pdf``, ``.html``, ``.docx``, ``.odt``, ``.md`` or ``.adoc`` (the
        format is the extension). The ``.html`` and the ``.pdf`` of an ``.adoc`` or an ``.md`` use
        the format files of the document (``名前-web.toml`` for the Web page, ``名前-印刷.toml`` for
        the PDF when they exist). The open document stays as it is: its name, its place and
        its unsaved changes do not move. A document that is only shown can be exported."""
        _call("export", out=os.path.abspath(os.fspath(path)))

    def print_out(self, printer=None, copies=1):
        """Print the document on a printer of the operating system (CUPS on Linux and macOS,
        the print spooler on Windows), with the pages of the PDF the app writes. ``printer=None`` is the system
        default printer; ``copies`` is 1 or more. It returns what the spooler answers, and
        raises with the spooler's message when the job is refused."""
        kw = {"copies": int(copies)}
        if printer is not None:
            kw["printer"] = printer
        return _call("print", **kw).get("note", "")

    # ---- the blocks (the names of officework.doc) ----

    def adoc(self):
        """The whole document as AsciiDoc."""
        return _call("adoc")["adoc"]

    def text(self):
        """The body text, one paragraph a line (tables are not in it)."""
        return _call("text")["text"]

    def set_text(self, text):
        """Replace the body by plain text, one paragraph a line. This is for a document
        that is shown as text (an .adoc in the code view), where blocks are not edited."""
        _call("set_text", text=text)

    @property
    def block_count(self):
        """The number of blocks (the numbers are 0 to block_count-1)."""
        return int(_call("status")["blocks"])

    def outline(self):
        """The map of the document: ``[(number, level, text), ...]``. The title is
        level 0, ``==`` is level 1."""
        return [(h["index"], h["level"], h["text"]) for h in _call("outline")["outline"]]

    def blocks(self, start, end=None):
        """Read blocks ``start`` to ``end`` (both included; one block when ``end`` is
        left out) as ``[(number, stamp, AsciiDoc), ...]``. Pass the stamps to
        ``replace_blocks`` or ``delete_blocks`` to be refused when the block changed
        since it was read."""
        r = _call("read_blocks", **{"from": int(start), "to": int(start if end is None else end)})
        return [(b["index"], b["stamp"], b["adoc"]) for b in r["blocks"]]

    def replace_blocks(self, start, end, adoc, stamps=None):
        """Replace blocks ``start`` to ``end`` by a piece of AsciiDoc (any number of
        blocks, separated by blank lines). Returns the number of blocks put in."""
        kw = {"from": int(start), "to": int(end), "adoc": adoc}
        if stamps:
            kw["stamps"] = ",".join(stamps)
        return int(_call("replace_blocks", **kw)["replaced"])

    def insert_blocks(self, at, adoc):
        """Insert a piece of AsciiDoc before block ``at`` (at the end when ``at`` is
        ``block_count``). A table is ``|===`` ... ``|===``. Returns the number put in."""
        return int(_call("insert_blocks", at=int(at), adoc=adoc)["inserted"])

    def delete_blocks(self, start, end=None, stamps=None):
        """Delete blocks ``start`` to ``end``. Returns the number deleted."""
        kw = {"from": int(start), "to": int(start if end is None else end)}
        if stamps:
            kw["stamps"] = ",".join(stamps)
        return int(_call("delete_blocks", **kw)["deleted"])

    _FORMAT_KEYS = ("bold", "italic", "underline", "strike", "highlight", "color", "font", "size",
                    "align", "line_spacing", "space_before", "space_after")

    def format_blocks(self, start, end=None, **look):
        """Give blocks ``start`` to ``end`` a look, as the Home tab does. Returns the
        number of blocks formatted. The names are ``bold``, ``italic``, ``underline``,
        ``strike``, ``highlight`` (a colour name), ``color`` (``"FF0000"``), ``font``,
        ``size`` (pt), ``align`` (``left``, ``center``, ``right``, ``justify``,
        ``distribute``), ``line_spacing`` (a multiple), ``space_before`` and
        ``space_after`` (pt). ``None`` takes the setting away (the look of the style
        shows again). Every run of a paragraph is given it, every cell of a table."""
        if not look:
            raise TypeError("give one look or more: " + ", ".join(self._FORMAT_KEYS))
        kw = {"from": int(start), "to": int(start if end is None else end)}
        for k, v in look.items():
            if k not in self._FORMAT_KEYS:
                raise TypeError("no look named {!r} (use {})".format(k, ", ".join(self._FORMAT_KEYS)))
            kw[k] = "" if v is None else ("true" if v is True else "false" if v is False else str(v))
        return int(_call("format_blocks", **kw)["formatted"])

    def find_blocks(self, text):
        """The blocks that contain ``text``: ``[(number, the text around it), ...]``."""
        return [(h["index"], h["around"]) for h in _call("find", text=text)["hits"]]

    # ---- fields ----

    def fields(self):
        """The named fill-in fields as ``[(name, value), ...]`` (the same name twice
        when it stands in two places)."""
        return [(f["name"], f["value"]) for f in _call("fields").get("values", [])]

    def fill(self, name, value):
        """Write ``value`` into every field named ``name``. Returns the number of
        fields written. A name that no field has stops with ``KeyError`` (the same
        as ``officework.doc``): a typo is never a silent no-op."""
        r = _call("fill_fields", values=[[name, str(value)]])
        n = int(r.get("filled", 0))
        if n == 0:
            raise KeyError("no fill-in field named {!r} (d.fields() lists the names)".format(name))
        return n

    def extract(self, name):
        """The value of the first field named ``name``, or None when there is none."""
        for n, v in self.fields():
            if n == name:
                return v
        return None

    def merge_fields(self):
        """The names of the ``{{name}}`` merge places in the body that are not filled
        yet. They are not the fill-in fields of ``fields()``."""
        return list(_call("merge_fields").get("merge_fields", []))

    def render(self, values):
        """Fill the ``{{name}}`` merge places of the body from a dict (the name of
        ``officework.doc``). Returns the number of places still empty afterwards."""
        return self.fill_template(values)

    def fill_template(self, values):
        """Fill the ``{{name}}`` merge places from a dict. Returns the number of
        places that are still empty afterwards."""
        left = 0
        for name, value in values.items():
            left = int(_call("fill_one", name=str(name), value=str(value)).get("unknown", 0))
        return left

    # ---- one run, one step of Undo ----

    @contextlib.contextmanager
    def undo_group(self):
        """``with d.undo_group():`` makes everything inside one step of Undo. A macro
        that the app runs is already one step; this is for a macro that is run from
        a notebook or a terminal."""
        _call("macro_begin")
        try:
            yield self
        finally:
            _call("macro_end")


def attach():
    """``Doc.attach()``."""
    return Doc.attach()
