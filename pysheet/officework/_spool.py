# -*- coding: utf-8 -*-
"""Send a document to a printer of the operating system.

This is the engine side of ``print_out``: it works without the app. Linux and macOS send the PDF
with CUPS (the ``lp`` command). Windows has no ``lp``: the engine draws the pages it would write
to the PDF on the printer itself (the print spooler of Windows), so nothing else has to be
installed.
"""

import os as _os
import shutil as _shutil
import subprocess as _subprocess
import tempfile as _tempfile


def lp_args(printer, copies, path):
    """The arguments of ``lp`` (without the command name) for one PDF.
    ``printer`` is None for the system default."""
    copies = int(copies)
    if copies < 1:
        raise ValueError("copies must be 1 or more")
    args = []
    if printer is not None:
        if not printer or str(printer).startswith("-"):
            raise ValueError("invalid printer name: {!r}".format(printer))
        args += ["-d", str(printer)]
    args += ["-n", str(min(copies, 32767)), _os.fspath(path)]
    return args


def print_pdf(path, printer=None, copies=1):
    """Send the PDF at ``path`` to ``printer`` (None: the system default) with ``lp``.
    Returns what ``lp`` answers. Raises RuntimeError with the spooler's message
    when the job is refused."""
    args = lp_args(printer, copies, path)
    lp = _shutil.which("lp")
    if lp is None:
        raise RuntimeError("lp was not found: printing needs CUPS (Linux and macOS). Use to_pdf instead")
    env = dict(_os.environ, LC_ALL="C")
    r = _subprocess.run([lp] + args, capture_output=True, text=True, env=env)
    if r.returncode != 0:
        raise RuntimeError((r.stderr or r.stdout).strip() or "lp failed ({})".format(r.returncode))
    return r.stdout.strip()


def print_with(make_pdf, printer=None, copies=1):
    """Make a PDF in a private temporary folder with ``make_pdf(path)``, send it, and
    remove it again. On Windows the pages that ``make_pdf`` writes are drawn on the printer."""
    if _os.name == "nt":
        from . import _sheet
        if printer is not None and not printer:
            raise ValueError("invalid printer name: {!r}".format(printer))
        if int(copies) < 1:
            raise ValueError("copies must be 1 or more")
        return _sheet.print_pages(make_pdf, printer, int(copies))
    lp_args(printer, copies, "x.pdf")  # refuse a bad printer or count before any work
    d = _tempfile.mkdtemp(prefix="officework-print-")
    try:
        path = _os.path.join(d, "print.pdf")
        make_pdf(path)
        return print_pdf(path, printer, copies)
    finally:
        _shutil.rmtree(d, ignore_errors=True)
