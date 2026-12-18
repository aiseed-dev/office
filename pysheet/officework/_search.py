# -*- coding: utf-8 -*-
"""Search a folder: `officework.search`.

The same search as the dialog "Search a folder" of aiseed office (the Rust code is
shared), so a macro finds the files the dialog finds, in the same order.
"""

import os
from dataclasses import dataclass, field
from typing import List, Optional, Tuple

from . import _sheet as _engine


@dataclass
class SearchHit:
    """One line of a file that holds the words."""

    line: int                   # counted from 1
    text: str                   # the whole line
    spans: List[Tuple[int, int]]  # where the found words are in `text` (start, end; characters)
    near: bool                  # a near match (okurigana put in or left out)

    def highlighted(self, left="[", right="]"):
        """The line with the found words between `left` and `right`."""
        out, at = [], 0
        for s, e in sorted(self.spans):
            if s < at:
                continue
            out.append(self.text[at:s])
            out.append(left + self.text[s:e] + right)
            at = e
        out.append(self.text[at:])
        return "".join(out)


@dataclass
class SearchResult:
    """One file that matched."""

    path: str
    size: int
    modified: Optional[float]   # seconds since 1970
    near: bool                  # some word matched only as a near match
    hits: List[SearchHit] = field(default_factory=list)

    @property
    def name(self):
        return os.path.basename(self.path)


class SearchResults(list):
    """The list of [`SearchResult`], with the counts of the search."""

    looked = 0     # files whose contents were read
    unread = 0     # files that could not be read
    hits = 0       # lines found in all
    cut = False    # the search stopped at a limit (so some files were not looked at)


def search(folder, query, fuzzy=True, case=False, files="", limit=None,
           max_files=4000, max_hits=3000):
    """Searches the files in `folder` (and the folders under it) for the words in `query`.

    `query` is words separated by spaces (all must be in the file), "a phrase", and
    `-word` (leave out the files that hold it). With `fuzzy=True` (the default) the
    width of letters, hiragana and katakana, and hyphens are ignored, and a word with
    okurigana put in or left out is a near match; the files are ranked. With
    `fuzzy=False` the characters must be the same. `case=True` tells upper and lower
    case apart. `files` limits the file names (`"*.docx;*.xlsx"`). `limit` is the
    largest number of files returned. The words of docx, doc, odt, xlsx, xls and ods
    are searched too. Returns a [`SearchResults`] list in the order of the dialog.
    """
    found, (looked, matched, hits, unread, cut) = _engine.search_folder(
        os.fspath(folder), query, bool(fuzzy), bool(case), files or "", max_files, max_hits
    )
    out = SearchResults()
    for path, size, mtime, near, hs in found:
        out.append(SearchResult(
            path, size, mtime, near,
            [SearchHit(line, text, spans, hnear) for line, text, spans, hnear in hs],
        ))
    if limit is not None:
        del out[max(0, int(limit)):]
    out.looked, out.unread, out.hits, out.cut = looked, unread, hits, cut
    return out
