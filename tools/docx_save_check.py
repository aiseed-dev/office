#!/usr/bin/env python3
"""Checks what saving a docx from the Flet Doc control (an editable part) loses.

For each docx listed in LIST (one path per line) the ignored test
`writer::part::tests::docx_save_check` opens a copy the way the control does,
types one character at the start of the body and saves in place. This script
then compares the original and the saved zip:

  * parts added, removed and changed (byte-identical or not),
  * element counts by tag in every XML part, and the counts of the
    attributes that matter (styles, numbering ids, relationship ids),
  * the text: the saved text must be the original's plus the typed character.

Optional: --pdf converts both files with LibreOffice (a separate profile
folder, so the owner's settings and windows are untouched).

Usage:
  python3 tools/docx_save_check.py LIST OUT [--run] [--pdf] [--json FILE]

  --run   run the test first (it needs the built writer test binary; the
          test is started with a scratch HOME so settings.toml is not touched)
"""
import argparse
import collections
import difflib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile
import xml.etree.ElementTree as ET

NS = {
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main": "w",
    "http://schemas.openxmlformats.org/drawingml/2006/main": "a",
    "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing": "wp",
    "http://schemas.openxmlformats.org/drawingml/2006/picture": "pic",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingShape": "wps",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup": "wpg",
    "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas": "wpc",
    "http://schemas.openxmlformats.org/markup-compatibility/2006": "mc",
    "http://schemas.openxmlformats.org/officeDocument/2006/math": "m",
    "urn:schemas-microsoft-com:vml": "v",
    "urn:schemas-microsoft-com:office:office": "o",
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships": "r",
    "http://schemas.openxmlformats.org/package/2006/relationships": "rel",
    "http://schemas.microsoft.com/office/word/2010/wordml": "w14",
    "http://schemas.microsoft.com/office/word/2012/wordml": "w15",
    "http://schemas.openxmlformats.org/drawingml/2006/chart": "c",
    "http://schemas.openxmlformats.org/drawingml/2006/diagram": "dgm",
    "http://schemas.openxmlformats.org/package/2006/content-types": "ct",
}
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
# Attributes whose values are worth comparing as multisets
ATTRS = {"w:pStyle": "w:val", "w:rStyle": "w:val", "w:tblStyle": "w:val", "w:numId": "w:val",
         "w:ilvl": "w:val", "w:instrText": None, "a:blip": "r:embed", "v:imagedata": "r:id",
         "w:hyperlink": "r:id", "w:headerReference": "r:id", "w:footerReference": "r:id"}


def q(tag):
    if tag.startswith("{"):
        uri, local = tag[1:].split("}", 1)
        return NS.get(uri, uri) + ":" + local
    return tag


def count(xml):
    """Counter of tags and of (tag, attr, value) for the attributes that matter."""
    tags, attrs, text = collections.Counter(), collections.Counter(), []
    root = ET.fromstring(xml)
    for e in root.iter():
        t = q(e.tag)
        tags[t] += 1
        if t in ATTRS:
            if ATTRS[t] is None:
                attrs[(t, (e.text or "").strip())] += 1
            else:
                for k, v in e.attrib.items():
                    if q(k) == ATTRS[t]:
                        attrs[(t, q(k), v)] += 1
        if e.tag in (W + "t", W + "delText") and e.text:
            text.append(e.text)
    return tags, attrs, "".join(text)


def read_zip(path):
    with zipfile.ZipFile(path) as z:
        return {n: z.read(n) for n in z.namelist() if not n.endswith("/")}


def is_xml(name):
    return name.endswith((".xml", ".rels", ".vml")) or name == "[Content_Types].xml"


def compare(orig, saved):
    a, b = read_zip(orig), read_zip(saved)
    r = {"removed": sorted(set(a) - set(b)), "added": sorted(set(b) - set(a)), "changed": [], "same": 0,
         "tag_diffs": {}, "attr_diffs": {}}
    for n in sorted(set(a) & set(b)):
        if a[n] == b[n]:
            r["same"] += 1
            continue
        r["changed"].append(n)
        if is_xml(n):
            try:
                ta, aa, _ = count(a[n])
                tb, ab, _ = count(b[n])
            except ET.ParseError:
                continue
            d = {t: [ta[t], tb[t]] for t in set(ta) | set(tb) if ta[t] != tb[t]}
            if d:
                r["tag_diffs"][n] = d
            d = {"|".join(k): [aa[k], ab[k]] for k in set(aa) | set(ab) if aa[k] != ab[k]}
            if d:
                r["attr_diffs"][n] = d
    # Text of the body: saved == original + the typed character
    ta = count(a["word/document.xml"])[2] if "word/document.xml" in a else ""
    tb = count(b["word/document.xml"])[2] if "word/document.xml" in b else ""
    r["text_ok"] = tb != ta and ta.replace("字", "") == tb.replace("字", "") and tb.count("字") == ta.count("字") + 1
    if not r["text_ok"]:
        sm = difflib.SequenceMatcher(None, ta, tb, autojunk=False)
        r["text_diff"] = [(op, ta[i1:i2][:40], tb[j1:j2][:40]) for op, i1, i2, j1, j2 in sm.get_opcodes() if op != "equal"][:6]
    # Everything the edit may not touch: tags other than the ones an inserted character changes
    return r


FEATURES = ["w:drawing", "mc:AlternateContent", "wps:wsp", "wpg:wgp", "w:pict", "v:shape", "w:txbxContent",
            "pic:pic", "a:blip", "w:tbl", "w:sdt", "w:dataBinding", "w:fldChar", "w:fldSimple", "w:instrText",
            "w:bookmarkStart", "w:bookmarkEnd", "w:commentRangeStart", "w:commentReference", "w:ins", "w:del", "w:rPrChange",
            "w:footnoteReference", "w:endnoteReference", "w:sectPr", "w:headerReference", "w:footerReference",
            "w:hyperlink", "w:smartTag", "w:customXml", "m:oMath", "w:pStyle", "w:rStyle", "w:numPr", "w:tab",
            "w:br", "w:sym", "w:lastRenderedPageBreak", "w:cnfStyle", "w:tblLook", "w:tblDescription",
            "w:tblCaption", "w:ruby", "w:fitText", "w:eastAsianLayout", "w:textDirection", "w:cols",
            "w:docGrid", "w:titlePg", "w:object", "w:control", "w:framePr",
            # paragraph and table properties the model holds (2026-10-21)
            "w:keepNext", "w:widowControl", "w:snapToGrid", "w:pBdr", "w:tblpPr", "w:tblOverlap",
            "w:autoSpaceDE", "w:autoSpaceDN", "w:pageBreakBefore",
            # table and paragraph properties of step 2 (2026-10-21)
            "w:tblW", "w:gridBefore", "w:gridAfter", "w:wBefore", "w:wAfter", "w:cantSplit", "w:hideMark",
            "w:bidiVisual", "w:kinsoku", "w:wordWrap", "w:overflowPunct", "w:topLinePunct", "w:bidi", "w:rtl",
            "w:ilvl"]
KINDS = ("word/document.xml", "header", "footer", "footnotes", "endnotes", "comments")


def feature_summary(out, report):
    """Per tag: files that have it, files where the saved count is lower or higher, totals, biggest loss."""
    agg = {f: dict(files=0, lost=0, gained=0, before=0, after=0, worst=None) for f in FEATURES}
    for x in report:
        if "error" in x or "text_ok" not in x:
            continue
        d = os.path.join(out, x["dir"])
        a, b = read_zip(os.path.join(d, "orig.docx")), read_zip(os.path.join(d, "saved.docx"))
        ca, cb = collections.Counter(), collections.Counter()
        for src, c in ((a, ca), (b, cb)):
            for n in src:
                if n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS) and "/_rels" not in n:
                    c.update(count(src[n])[0])
        for f in FEATURES:
            g = agg[f]
            g["files"] += ca[f] > 0
            if cb[f] < ca[f]:
                g["lost"] += 1
                if g["worst"] is None or ca[f] - cb[f] > g["worst"][1]:
                    g["worst"] = (x["dir"], ca[f] - cb[f])
            g["gained"] += cb[f] > ca[f]
            g["before"] += ca[f]
            g["after"] += cb[f]
    return {f: g for f, g in agg.items() if g["before"] or g["after"]}


# What the saved file may not have fewer of, by the name used in the design document
# (docs/design/flet-client.ja.adoc, "部品の docx の保存の確認"). A file counts for a name
# when the saved file has fewer of any of its elements than the original
LOSS_TAGS = {
    "content control": ["w:sdt", "w:dataBinding", "w:lock", "w:showingPlcHdr", "w:placeholder"],
    "floating table": ["w:tblpPr", "w:tblOverlap"],
    "bookmark": ["w:bookmarkStart"], "gridAfter": ["w:gridAfter"], "cantSplit": ["w:cantSplit"],
    "hideMark": ["w:hideMark"], "jp typography flags": ["w:kinsoku", "w:wordWrap", "w:overflowPunct"],
    # `w:instrText` is not counted: a save joins the pieces of an instruction into one element
    # (the fields analysis below compares the instructions themselves)
    "field dropped": ["w:fldChar"], "hyperlink": ["w:hyperlink"],
    "keepNext": ["w:keepNext"], "textDirection": ["w:textDirection"], "rtl": ["w:bidi", "w:rtl"],
    "fitText": ["w:fitText", "w:eastAsianLayout"], "tracked change": ["w:ins", "w:del", "w:rPrChange"],
    # paragraph properties the model holds (2026-10-21)
    "widowControl": ["w:widowControl"], "snapToGrid": ["w:snapToGrid"], "autoSpace": ["w:autoSpaceDE", "w:autoSpaceDN"],
    # step 2 (2026-10-21)
    "tblW": ["w:tblW"], "tblCaption/Description": ["w:tblCaption", "w:tblDescription"],
    "wBefore/wAfter": ["w:wBefore", "w:wAfter"], "gridBefore": ["w:gridBefore"], "bidiVisual": ["w:bidiVisual"],
    "topLinePunct": ["w:topLinePunct"], "ilvl": ["w:ilvl"],
}


def loss_union(out, report):
    """{name: set of dirs} for LOSS_TAGS, over the files that were saved (a refused file is not saved)"""
    cat = collections.defaultdict(set)
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        za, zb = read_zip(os.path.join(d, "orig.docx")), read_zip(os.path.join(d, "saved.docx"))
        ca, cb = collections.Counter(), collections.Counter()
        for src, c in ((za, ca), (zb, cb)):
            for n in src:
                if n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS) and "/_rels" not in n:
                    c.update(count(src[n])[0])
        for name, tags in LOSS_TAGS.items():
            if any(cb[t] < ca[t] for t in tags):
                cat[name].add(x["dir"])
        pa, pb = prop_counts(os.path.join(d, "orig.docx")), prop_counts(os.path.join(d, "saved.docx"))
        for name, keys in {"spacing before/after": ["pPr/spacing@before", "pPr/spacing@after"],
                           "indent": ["pPr/ind@right"], "alignment": ["pPr/jc"]}.items():
            if any(pb[k] < pa[k] for k in keys):
                cat[name].add(x["dir"])
    return cat


def files_with_loss(out, report):
    """Directories where some feature tag or property element has fewer in the saved file"""
    bad = set()
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        a, b = prop_counts(os.path.join(d, "orig.docx")), prop_counts(os.path.join(d, "saved.docx"))
        if any(b[k] < a[k] for k in a):
            bad.add(x["dir"])
        za, zb = read_zip(os.path.join(d, "orig.docx")), read_zip(os.path.join(d, "saved.docx"))
        ca, cb = collections.Counter(), collections.Counter()
        for src, c in ((za, ca), (zb, cb)):
            for n in src:
                if n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS) and "/_rels" not in n:
                    c.update(count(src[n])[0])
        if any(cb[f] < ca[f] for f in FEATURES):
            bad.add(x["dir"])
    return bad


def pen_losses(out, report):
    """What the saved file lost of three things the check once found (2026-10-21):
      * a header or footer reference that names no relationship or no part,
      * a style that had w:numPr in the original and has none in the saved file (and a style written
        out of the order of CT_Style, ECMA-376 17.7.4.17),
      * a cell border side (w:tcBorders) whose w:val, w:sz or w:color differs from the original's.
    Returns {name: [files, count]}."""
    W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
    order = ["name", "aliases", "basedOn", "next", "link", "autoRedefine", "hidden", "uiPriority", "semiHidden",
             "unhideWhenUsed", "qFormat", "locked", "personal", "personalCompose", "personalReply", "rsid", "pPr",
             "rPr", "tblPr", "trPr", "tcPr", "tblStylePr"]
    res = collections.defaultdict(lambda: [set(), 0])

    def note(k, d, n=1):
        res[k][0].add(d)
        res[k][1] += n

    def dangling(z):
        """References in the body to a header/footer with no relationship or no part"""
        try:
            doc = ET.fromstring(z["word/document.xml"])
            rels = ET.fromstring(z["word/_rels/document.xml.rels"])
        except (KeyError, ET.ParseError):
            return 0
        targets = {r.get("Id"): r.get("Target") for r in rels}
        n = 0
        for tag in ("headerReference", "footerReference"):
            for e in doc.iter(W + tag):
                t = targets.get(e.get(R + "id"))
                if t is None or (t.lstrip("/") if t.startswith("/") else "word/" + t) not in z:
                    n += 1
        return n

    def styles(z):
        try:
            root = ET.fromstring(z["word/styles.xml"])
        except (KeyError, ET.ParseError):
            return {}
        out_ = {}
        for st in root.iter(W + "style"):
            kids = [c.tag.replace(W, "") for c in st]
            idx = [order.index(k) for k in kids if k in order]
            out_[st.get(W + "styleId")] = (st.find(W + "pPr/" + W + "numPr") is not None, idx == sorted(idx))
        return out_

    def sides(z):
        try:
            root = ET.fromstring(z["word/document.xml"])
        except (KeyError, ET.ParseError):
            return []
        rows = []
        for tc in root.iter(W + "tc"):
            b = tc.find(W + "tcPr/" + W + "tcBorders")
            rows.append({c.tag.replace(W, ""): (c.get(W + "val"), c.get(W + "sz"), (c.get(W + "color") or "auto").upper())
                         for c in b} if b is not None else {})
        return rows

    for x in report:
        if "error" in x:
            continue
        d = x["dir"]
        zo = read_zip(os.path.join(out, d, "orig.docx"))
        zs = read_zip(os.path.join(out, d, "saved.docx"))
        if dangling(zs) > dangling(zo):
            note("dangling header/footer reference", d, dangling(zs) - dangling(zo))
        so, ss = styles(zo), styles(zs)
        for k, (num, ok) in so.items():
            if k in ss and num and not ss[k][0]:
                note("style lost w:numPr", d)
            if k in ss and ok and not ss[k][1]:
                note("style children out of order", d)
        bo, bs = sides(zo), sides(zs)
        if len(bo) == len(bs):
            for a, b in zip(bo, bs):
                for side, v in a.items():
                    w = b.get(side)
                    if w and v != w and not (v[0] in ("nil", "none") and w[0] == "nil"):
                        note("cell border side changed", d)
    return {k: [len(v[0]), v[1]] for k, v in res.items()}


REVISIONS = {"ins", "del", "moveFrom", "moveTo", "moveFromRangeStart", "moveFromRangeEnd", "moveToRangeStart",
             "moveToRangeEnd", "cellIns", "cellDel", "cellMerge", "customXmlInsRangeStart", "customXmlInsRangeEnd",
             "customXmlDelRangeStart", "customXmlDelRangeEnd", "customXmlMoveFromRangeStart",
             "customXmlMoveFromRangeEnd", "customXmlMoveToRangeStart", "customXmlMoveToRangeEnd", "pPrChange",
             "rPrChange", "sectPrChange", "tblGridChange", "tblPrChange", "tblPrExChange", "tcPrChange",
             "trPrChange", "numberingChange"}


def revision_elements(path):
    """{part: sorted list} of the tracked change elements (ECMA-376 17.13.5) of every word/*.xml
    part. An item is the tag, the attributes without `w:id` (the writer numbers them again) and,
    for the elements that hold old properties, their children in canonical form"""
    out = {}
    for n, v in read_zip(path).items():
        if not (n.startswith("word/") and n.endswith(".xml")):
            continue
        try:
            root = ET.fromstring(v)
        except ET.ParseError:
            continue
        items = []
        for e in root.iter():
            if e.tag.startswith(W) and e.tag[len(W):] in REVISIONS:
                attrs = tuple(sorted((k, a) for k, a in e.attrib.items() if k != W + "id"))
                body = ""
                if len(e) and e.tag[len(W):] not in ("ins", "del", "moveFrom", "moveTo"):
                    kids = []
                    for c in e:
                        c2 = ET.fromstring(ET.tostring(c))
                        for x in c2.iter():
                            x.attrib.pop(W + "id", None)
                        kids.append(ET.canonicalize(ET.tostring(c2)))
                    body = "".join(kids)
                items.append((e.tag[len(W):], attrs, body))
        if items:
            out[n] = sorted(items)
    return out


def deleted_text(path):
    """The text of all w:delText elements of the document, in order"""
    z = read_zip(path)
    out = []
    for n in sorted(z):
        if n.startswith("word/") and n.endswith(".xml"):
            try:
                out += [e.text or "" for e in ET.fromstring(z[n]).iter(W + "delText")]
            except ET.ParseError:
                pass
    return "".join(out)


def revision_report(out, report):
    """For the files with tracked changes: are the same elements (with author, date and old
    properties) in the saved file? Returns the totals and the bad ones"""
    r = {"files": 0, "elements": 0, "same": 0, "bad": [], "kinds": collections.Counter(), "deleted_text_lost": []}
    for x in report:
        if "error" in x or not x.get("tracked"):
            continue
        d = os.path.join(out, x["dir"])
        a = revision_elements(os.path.join(d, "orig.docx"))
        b = revision_elements(os.path.join(d, "saved.docx"))
        r["files"] += 1
        n = sum(len(v) for v in a.values())
        r["elements"] += n
        for v in a.values():
            for t in v:
                r["kinds"][t[0]] += 1
        if a == b:
            r["same"] += 1
        else:
            for part in sorted(set(a) | set(b)):
                if a.get(part) != b.get(part):
                    ca, cb = collections.Counter(a.get(part, [])), collections.Counter(b.get(part, []))
                    r["bad"].append((x["dir"], part, dict(ca - cb), dict(cb - ca)))
        if deleted_text(os.path.join(d, "orig.docx")) != deleted_text(os.path.join(d, "saved.docx")):
            r["deleted_text_lost"].append(x["dir"])
    return r


def has_tracked_changes(path):
    """Whether any word/*.xml part holds an element of ECMA-376 17.13.5 (tracked changes)"""
    z = read_zip(path)
    for n, v in z.items():
        if n.startswith("word/") and n.endswith(".xml"):
            try:
                for e in ET.fromstring(v).iter():
                    if e.tag.startswith(W) and e.tag[len(W):] in REVISIONS:
                        return True
            except ET.ParseError:
                pass
    return False


# Property elements under these parents, and which attributes they carry
PROP_PARENTS = {"pPr", "tblPr", "trPr", "tcPr", "sectPr", "tblPrEx"}


def prop_counts(path):
    c = collections.Counter()
    z = read_zip(path)
    for n, v in z.items():
        if n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS):
            try:
                root = ET.fromstring(v)
            except ET.ParseError:
                continue
            for par in root.iter():
                if par.tag.startswith(W) and par.tag[len(W):] in PROP_PARENTS:
                    p = par.tag[len(W):]
                    for ch in par:
                        t = ch.tag.split("}")[-1]
                        c[f"{p}/{t}"] += 1
                        for a in ch.attrib:
                            c[f"{p}/{t}@{a.split('}')[-1]}"] += 1
    return c


def prop_losses(out, report, top=40):
    """Every property element (and attribute) under pPr, tblPr, trPr, tcPr, sectPr that the saved file
    has fewer of than the original: {name: [before, after, files with a loss]}"""
    tot = collections.defaultdict(lambda: [0, 0, 0])
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        a, b = prop_counts(os.path.join(d, "orig.docx")), prop_counts(os.path.join(d, "saved.docx"))
        for k in set(a) | set(b):
            t = tot[k]
            t[0] += a[k]
            t[1] += b[k]
            t[2] += b[k] < a[k]
    lost = {k: v for k, v in tot.items() if v[2]}
    return dict(sorted(lost.items(), key=lambda kv: kv[1][1] - kv[1][0])[:top])


# Elements compared by tag and attributes, not by number alone (2026-10-21): an element counts as lost
# when the saved file has fewer of that exact tag with exactly those attributes (a boolean
# `w:val` is normalised: none, 1, true and on are on; 0, false and off are off)
VALUE_TAGS = {
    "tblPr": ["tblW", "tblInd", "tblCaption", "tblDescription", "bidiVisual"],
    "trPr": ["gridBefore", "gridAfter", "wBefore", "wAfter", "cantSplit"],
    "tcPr": ["textDirection", "hideMark", "noWrap", "tcFitText"],
    "pPr": ["keepNext", "keepLines", "widowControl", "snapToGrid", "autoSpaceDE", "autoSpaceDN", "kinsoku",
            "wordWrap", "overflowPunct", "topLinePunct", "bidi", "jc", "pageBreakBefore",
            "contextualSpacing"],
    "numPr": ["ilvl", "numId"],
    "pBdr": ["top", "left", "bottom", "right", "between", "bar"],
    "tcBorders": ["top", "left", "bottom", "right", "start", "end", "tl2br", "tr2bl"],
    "rPr": ["rtl", "fitText", "eastAsianLayout"],
}
BOOL_TAGS = {"hideMark", "cantSplit", "noWrap", "tcFitText", "bidiVisual", "keepNext", "keepLines", "widowControl",
             "snapToGrid", "autoSpaceDE", "autoSpaceDN", "kinsoku", "wordWrap", "overflowPunct", "topLinePunct",
             "bidi", "pageBreakBefore", "contextualSpacing", "rtl"}


def value_counts(path):
    c = collections.Counter()
    z = read_zip(path)
    for n, v in z.items():
        if n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS):
            try:
                root = ET.fromstring(v)
            except ET.ParseError:
                continue
            for par in root.iter():
                if not par.tag.startswith(W):
                    continue
                p = par.tag[len(W):]
                if p not in VALUE_TAGS:
                    continue
                for ch in par:
                    t = ch.tag.split("}")[-1]
                    if t not in VALUE_TAGS[p]:
                        continue
                    at = {}
                    for k, val in ch.attrib.items():
                        k = k.split("}")[-1]
                        if k in ("rsidR", "rsidRPr", "rsidP", "rsidRDefault", "rsidTr", "rsidDel", "id") and t != "fitText" and t != "eastAsianLayout":
                            continue
                        at[k] = val
                    if t in BOOL_TAGS:
                        val = at.pop("val", "1")
                        at["val"] = "0" if val in ("0", "false", "off") else "1"
                    if "color" in at:
                        at["color"] = at["color"].upper()
                    c[(p, t, tuple(sorted(at.items())))] += 1
    return c


def value_losses(out, report):
    """{tag: [elements in the originals, elements missing in the saved files, files with a loss]} — an element is
    missing when the saved file has fewer elements with the same parent, tag and attributes"""
    tot = collections.defaultdict(lambda: [0, 0, 0])
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        a, b = value_counts(os.path.join(d, "orig.docx")), value_counts(os.path.join(d, "saved.docx"))
        miss = collections.Counter()
        for k, n in a.items():
            tot[k[0] + "/" + k[1]][0] += n
            if b[k] < n:
                miss[k[0] + "/" + k[1]] += n - b[k]
        for t, n in miss.items():
            tot[t][1] += n
            tot[t][2] += 1
    return {t: v for t, v in sorted(tot.items())}


# w:ind and w:spacing are compared paragraph by paragraph and attribute by attribute, not as whole elements
# (2026-12-19): a saved file may write the same indent with other attributes (`w:start` for `w:left`, the
# default `w:lineRule="auto"`, an empty element dropped), and that is not a change. What is reported is
# an attribute of the original that the saved paragraph lacks or has with another value (a change Word
# would show), and, apart, an attribute the saved paragraph states that the original did not (the value
# is the one the model resolved; it differs from what the style gives only when the paragraph moved)
IND_ALIAS = {"start": "left", "end": "right", "startChars": "leftChars", "endChars": "rightChars"}


def para_values(path):
    """{part: [(ind attributes, spacing attributes) of each paragraph in document order]}"""
    out = {}
    for n, v in read_zip(path).items():
        if n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS):
            try:
                root = ET.fromstring(v)
            except ET.ParseError:
                continue
            rows = []
            for p in root.iter(W + "p"):
                ppr = p.find(W + "pPr")
                ind, sp = None, None
                if ppr is not None:
                    e = ppr.find(W + "ind")
                    if e is not None:
                        ind = {}
                        for k, val in e.attrib.items():
                            k = k.split("}")[-1]
                            ind[IND_ALIAS.get(k, k)] = val
                    e = ppr.find(W + "spacing")
                    if e is not None:
                        sp = {k.split("}")[-1]: val for k, val in e.attrib.items()}
                        if "line" in sp:
                            sp.setdefault("lineRule", "auto")
                rows.append((ind, sp))
            out[n] = rows
    return out


def ind_spacing_changes(orig, saved):
    """{"ind": [paragraphs compared, changed, added], "spacing": [...]} for one file, where changed
    counts the paragraphs with an attribute lost or with another value, added those that gained one"""
    a, b = para_values(orig), para_values(saved)
    res = {"ind": [0, 0, 0], "spacing": [0, 0, 0]}
    for n, ra in a.items():
        rb = b.get(n)
        if rb is None or len(rb) != len(ra):
            continue
        for (ia, sa), (ib, sb) in zip(ra, rb):
            for key, x, y in (("ind", ia, ib), ("spacing", sa, sb)):
                if x is None and y is None:
                    continue
                r = res[key]
                r[0] += 1
                x, y = x or {}, y or {}
                if any(y.get(k) != v for k, v in x.items()):
                    r[1] += 1
                elif any(k not in x for k in y):
                    r[2] += 1
    return res


def ind_spacing_report(out, report):
    tot = {"ind": [0, 0, 0, 0], "spacing": [0, 0, 0, 0]}
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        r = ind_spacing_changes(os.path.join(d, "orig.docx"), os.path.join(d, "saved.docx"))
        for k, (n, c, ad) in r.items():
            tot[k][0] += n
            tot[k][1] += c
            tot[k][2] += ad
            tot[k][3] += c > 0
    return tot


def bookmark_cover(path):
    """For every bookmark of word/*.xml: name -> the text between its start and its end (a newline
    at the end of each paragraph, a tab for w:tab), and the order the marks stand in ("S:name",
    "E:name"). Also the internal links: (anchor, tooltip, history, docLocation, tgtFrame) of every
    w:hyperlink that has w:anchor, as a Counter.

    Bookmarks are compared by the text they cover (ECMA-376 17.13.6), which says more than counting
    the elements: a range that was widened to a whole paragraph is found."""
    z = read_zip(path)
    cover, order, links = {}, [], collections.Counter()
    for n in sorted(z):
        if not (n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS) and "/_rels" not in n):
            continue
        open_, stack, marks = [], [], []
        try:
            for ev, e in ET.iterparse(__import__("io").BytesIO(z[n]), events=("start", "end")):
                t = e.tag
                if ev == "start":
                    if t == W + "bookmarkStart":
                        name = e.get(W + "name")
                        marks.append(("S", e.get(W + "id"), name))
                        open_.append((e.get(W + "id"), name, []))
                    elif t == W + "bookmarkEnd":
                        i = next((k for k, o in enumerate(open_) if o[0] == e.get(W + "id")), None)
                        marks.append(("E", e.get(W + "id"), open_[i][1] if i is not None else None))
                        if i is not None:
                            _, name, buf = open_.pop(i)
                            cover[(n, name)] = "".join(buf)
                    elif t == W + "tab" and stack and stack[-1] == W + "r":
                        # a tab character; w:tab in w:tabs is a tab stop
                        for o in open_:
                            o[2].append("\t")
                    elif t == W + "hyperlink" and e.get(W + "anchor") is not None:
                        links[tuple(e.get(W + k) for k in ("anchor", "tooltip", "history", "docLocation", "tgtFrame"))] += 1
                else:
                    if t == W + "t" and e.text:
                        for o in open_:
                            o[2].append(e.text)
                    elif t == W + "p":
                        for o in open_:
                            o[2].append("\n")
                    e.clear() if t in (W + "t",) else None
                if ev == "start":
                    stack.append(t)
                else:
                    stack.pop()
        except ET.ParseError:
            pass
        # Only the bookmarks that have both marks count (a start with no end is not valid, 17.13.6.2)
        ok = {m[1] for m in marks if m[0] == "E" and m[2] is not None}
        order += [(n, f"{k}:{name}") for k, i, name in marks if i in ok]
    return cover, order, links


def bookmark_report(out, report):
    """Bookmarks and internal links before and after saving, by the text each bookmark covers.
    Returns a dict of counts and the files that differ"""
    r = dict(files=0, marks=0, lost=0, changed=0, order_files=0, links=0, links_lost=0, files_bad=set(),
             links_files=0, bad=[])
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        c0, o0, l0 = bookmark_cover(os.path.join(d, "orig.docx"))
        c1, o1, l1 = bookmark_cover(os.path.join(d, "saved.docx"))
        if c0:
            r["files"] += 1
        r["marks"] += len(c0)
        lost = [k for k in c0 if k not in c1]
        # The check types one character ("字") at the start of the body. When that lands inside a
        # bookmark's range it is rightly inside (text typed strictly inside a bookmark stays inside)
        chg = [k for k in c0 if k in c1 and c0[k] != c1[k] and c1[k].replace("字", "", 1) != c0[k]]
        r["lost"] += len(lost)
        r["changed"] += len(chg)
        if lost or chg:
            r["files_bad"].add(x["dir"])
            r["bad"].append((x["dir"], [(k[1], "lost") for k in lost][:3] + [(k[1], c0[k][:30], c1[k][:30]) for k in chg][:3]))
        if o0 != o1:
            r["order_files"] += 1
            r["files_bad"].add(x["dir"])
        n0, n1 = sum(l0.values()), sum(l1.values())
        r["links"] += n0
        r["links_files"] += n0 > 0
        miss = sum((l0 - l1).values())
        r["links_lost"] += miss
        if miss:
            r["files_bad"].add(x["dir"])
    return r


def field_list(path):
    """Every field of word/*.xml in the order it begins: (part, form, instruction, result text, dirty,
    locked, nested). A complex field is w:fldChar begin .. separate .. end with its w:instrText runs
    (ECMA-376 17.16.18), a simple one is w:fldSimple (17.16.19). The instruction is taken with its
    white space collapsed; the result is the text of the w:t between separate and end, nested
    fields' results included."""
    z = read_zip(path)
    out = []
    for n in sorted(z):
        if not (n.startswith("word/") and n.endswith(".xml") and any(k in n for k in KINDS) and "/_rels" not in n):
            continue
        stack = []   # open complex fields: dict(i=index in out, sep=bool)
        simple = []  # open simple fields: index in out
        try:
            for ev, e in ET.iterparse(__import__("io").BytesIO(z[n]), events=("start", "end")):
                t = e.tag
                if ev == "start":
                    if t == W + "fldChar":
                        kind = e.get(W + "fldCharType")
                        dirty = e.get(W + "dirty") in ("1", "true", "on")
                        lock = e.get(W + "fldLock") in ("1", "true", "on")
                        if kind == "begin":
                            out.append(dict(part=n, form="complex", instr="", result="", dirty=dirty, locked=lock,
                                            nested=len(stack) + len(simple), sep=False))
                            stack.append(len(out) - 1)
                        elif kind == "separate" and stack:
                            out[stack[-1]]["sep"] = True
                        elif kind == "end" and stack:
                            stack.pop()
                    elif t == W + "fldSimple":
                        out.append(dict(part=n, form="simple", instr=" ".join((e.get(W + "instr") or "").split()),
                                        result="", dirty=e.get(W + "dirty") in ("1", "true", "on"),
                                        locked=e.get(W + "fldLock") in ("1", "true", "on"),
                                        nested=len(stack) + len(simple), sep=True))
                        simple.append(len(out) - 1)
                else:
                    if t == W + "instrText" and stack and not out[stack[-1]]["sep"]:
                        out[stack[-1]]["instr"] += e.text or ""
                    elif t == W + "t" and e.text:
                        for i in stack:
                            if out[i]["sep"]:
                                out[i]["result"] += e.text
                        for i in simple:
                            out[i]["result"] += e.text
                    elif t == W + "fldSimple" and simple:
                        simple.pop()
        except ET.ParseError:
            pass
    for f in out:
        f["instr"] = " ".join(f["instr"].split())
    return out


def field_report(out, report):
    """Fields before and after saving: how many, which are lost (compared by instruction and form), which
    changed form, which lost their result text, and the flags. Returns a dict of counts"""
    r = dict(files=0, fields=0, lost=0, files_lost=set(), form=0, result=0, flags=0, kinds=collections.Counter(),
             kinds_lost=collections.Counter(), after=0, nested=0, bad=[])
    for x in report:
        if "error" in x or x.get("refused"):
            continue
        d = os.path.join(out, x["dir"])
        a, b = field_list(os.path.join(d, "orig.docx")), field_list(os.path.join(d, "saved.docx"))
        if a:
            r["files"] += 1
        r["fields"] += len(a)
        r["after"] += len(b)
        r["nested"] += sum(f["nested"] > 0 for f in a)
        kind = lambda f: (f["instr"].split() or ["?"])[0].upper()
        for f in a:
            r["kinds"][kind(f)] += 1
        cb = collections.Counter((f["instr"], f["form"]) for f in b)
        cb_any = collections.Counter(f["instr"] for f in b)
        used = collections.Counter()
        for f in a:
            key = (f["instr"], f["form"])
            if cb[key] - used[key] > 0:
                used[key] += 1
            elif cb_any[f["instr"]] > 0:
                r["form"] += 1
                r["files_lost"].add(x["dir"])
                r["bad"].append((x["dir"], "form", f["instr"][:40]))
            else:
                r["lost"] += 1
                r["kinds_lost"][kind(f)] += 1
                r["files_lost"].add(x["dir"])
                r["bad"].append((x["dir"], "lost", f["instr"][:40]))
        # The result texts as multisets (the typed character is not in a field result)
        ra = collections.Counter(f["result"] for f in a if f["result"])
        rb = collections.Counter(f["result"] for f in b if f["result"])
        miss = sum((ra - rb).values())
        if miss:
            r["result"] += miss
            r["files_lost"].add(x["dir"])
            r["bad"].append((x["dir"], "result", list((ra - rb))[:2]))
        fa = collections.Counter((f["dirty"], f["locked"]) for f in a)
        fb = collections.Counter((f["dirty"], f["locked"]) for f in b)
        if fa != fb:
            r["flags"] += 1
            r["files_lost"].add(x["dir"])
    return r


def integrity(path):
    """Problems that would make Word refuse the file: a part that is not XML, a relationship id used
    in a part but missing from its .rels, a relationship to a part that is not in the zip, a part
    with no content type."""
    z = read_zip(path)
    bad = []
    rid = re.compile(r'r:(?:id|embed|link|pict)="([^"]+)"')
    for n, v in z.items():
        if is_xml(n):
            try:
                ET.fromstring(v)
            except ET.ParseError as e:
                bad.append(f"not XML: {n}: {e}")
    for n, v in z.items():
        if n.startswith("word/") and n.endswith(".xml") and "/_rels/" not in n:
            rels = z.get(os.path.dirname(n) + "/_rels/" + os.path.basename(n) + ".rels", b"").decode("utf8", "replace")
            ids = set(re.findall(r'Id="([^"]+)"', rels))
            for m in set(rid.findall(v.decode("utf8", "replace"))):
                if m not in ids:
                    bad.append(f"{n}: {m} is not in its rels")
        if n.endswith(".rels"):
            base = os.path.dirname(os.path.dirname(n))
            for m in re.finditer(r'<Relationship [^>]*>', v.decode("utf8", "replace")):
                tag = m.group(0)
                if 'TargetMode="External"' in tag:
                    continue
                t = re.search(r'Target="([^"]+)"', tag).group(1)
                full = t.lstrip("/") if t.startswith("/") else os.path.normpath(os.path.join(base, t))
                if full not in z:
                    bad.append(f"{n}: target {t} is not in the zip")
    ct = z.get("[Content_Types].xml", b"").decode("utf8", "replace")
    # The attributes come in any order and with any spacing
    defaults = set(re.findall(r'<Default\b[^>]*?\bExtension="([^"]+)"', ct))
    overrides = set(re.findall(r'<Override\b[^>]*?\bPartName="/([^"]+)"', ct))
    for n in z:
        if n != "[Content_Types].xml" and n not in overrides and n.rsplit(".", 1)[-1].lower() not in {d.lower() for d in defaults}:
            bad.append(f"no content type: {n}")
    return bad


def soffice_pdf(docx, outdir, profile):
    os.makedirs(outdir, exist_ok=True)
    subprocess.run(["soffice", f"-env:UserInstallation=file://{profile}", "--headless", "--convert-to", "pdf",
                    "--outdir", outdir, docx], capture_output=True, timeout=180)
    p = os.path.join(outdir, os.path.splitext(os.path.basename(docx))[0] + ".pdf")
    return p if os.path.exists(p) else None


def pages(pdf):
    try:
        out = subprocess.run(["pdfinfo", pdf], capture_output=True, text=True).stdout
        return int(re.search(r"Pages:\s+(\d+)", out).group(1))
    except Exception:
        return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("list")
    ap.add_argument("out")
    ap.add_argument("--run", action="store_true")
    ap.add_argument("--pdf", action="store_true")
    ap.add_argument("--json")
    args = ap.parse_args()
    out = os.path.abspath(args.out)
    if args.run:
        # Build with the real HOME (rustup needs it), run with a scratch HOME
        # so the test does not write the owner's recent-files list
        built = subprocess.run(["cargo", "test", "-p", "writer", "--no-run", "--message-format", "json"],
                               capture_output=True, text=True, check=True).stdout
        exes = [json.loads(l).get("executable") for l in built.splitlines() if l.startswith("{")]
        exes = [e for e in exes if e and os.path.basename(e).startswith("writer-")]
        home = os.path.join(out, "home")
        os.makedirs(home, exist_ok=True)
        env = dict(os.environ, HOME=home, OW_SAVE_CHECK_LIST=os.path.abspath(args.list), OW_SAVE_CHECK_OUT=out)
        for exe in exes:
            listing = subprocess.run([exe, "--list"], capture_output=True, text=True).stdout
            if "docx_save_check" in listing:
                subprocess.run([exe, "docx_save_check", "--ignored"], env=env, cwd="writer", check=True)
    report = []
    for d in sorted(os.listdir(out)):
        dd = os.path.join(out, d)
        if not re.fullmatch(r"\d{3,}", d) or not os.path.exists(os.path.join(dd, "saved.docx")):
            continue
        src = open(os.path.join(dd, "src.txt")).read()
        status = open(os.path.join(dd, "status.txt")).read()
        try:
            r = compare(os.path.join(dd, "orig.docx"), os.path.join(dd, "saved.docx"))
        except Exception as e:  # a broken zip
            r = {"error": repr(e)}
        r.update(dir=d, src=src, status=status)
        # A document with tracked changes is refused: the test records the error and the
        # saved file stays the copy of the original
        r["tracked"] = has_tracked_changes(os.path.join(dd, "orig.docx"))
        r["refused"] = "save: Err" in status and ("変更履歴" in status or "tracked changes" in status)
        if "error" not in r:
            r["integrity_before"] = integrity(os.path.join(dd, "orig.docx"))
            r["integrity_after"] = integrity(os.path.join(dd, "saved.docx"))
        if args.pdf and "error" not in r:
            prof = os.path.join(out, "lo-profile")
            pa = soffice_pdf(os.path.join(dd, "orig.docx"), os.path.join(dd, "pdf-orig"), prof)
            pb = soffice_pdf(os.path.join(dd, "saved.docx"), os.path.join(dd, "pdf-saved"), prof)
            r["lo"] = {"orig_pages": pages(pa) if pa else None, "saved_pages": pages(pb) if pb else None}
        report.append(r)
    if args.json:
        json.dump(report, open(args.json, "w"), ensure_ascii=False, indent=1)
    print("with tracked changes:", sum(x["tracked"] for x in report), " saved:",
          sum(x["tracked"] and "save: Ok" in x["status"] for x in report), " refused (not saved):",
          sum(x["refused"] for x in report))
    rr = revision_report(out, report)
    print(f"tracked changes: {rr['elements']} elements in {rr['files']} files; files whose elements are all "
          f"in the saved file with the same author, date and old properties: {rr['same']}; "
          f"kinds {dict(rr['kinds'])}")
    for d_, part, lost, gained in rr["bad"][:20]:
        print("   revision differs:", d_, part, "lost", lost, "gained", gained)
    if rr["deleted_text_lost"]:
        print("   deleted text differs in", rr["deleted_text_lost"])
    report_all = report
    report = [x for x in report if not x["refused"]]
    ok = [x for x in report if "text_ok" in x]
    print("opened and saved:", sum("save: Ok" in x["status"] for x in report))
    print("text equal to the original plus the typed character:", sum(x["text_ok"] for x in ok))
    print("parts removed in", sum(bool(x["removed"]) for x in ok), "files, added in", sum(bool(x["added"]) for x in ok))
    new = [x for x in ok if set(x["integrity_after"]) - set(x["integrity_before"])]
    print("files whose saved zip has problems the original did not:", len(new))
    for x in new[:10]:
        print("  ", x["dir"], sorted(set(x["integrity_after"]) - set(x["integrity_before"]))[:3])
    for f, g in feature_summary(out, report).items():
        print(f"{f:26} files {g['files']:3}  lost in {g['lost']:3}  gained in {g['gained']:3}  total {g['before']} -> {g['after']}  worst {g['worst']}")
    for k, (files, n) in sorted(pen_losses(out, report).items()):
        print(f"{k:34} files {files:3}  count {n}")
    lost = prop_losses(out, report)
    for k, (a, b, files) in lost.items():
        print(f"prop {k:40} {a:7} -> {b:7}  lost in {files} files")
    cat = loss_union(out, report)
    for name, dirs in sorted(cat.items(), key=lambda kv: -len(kv[1])):
        print(f"lost: {name:22} in {len(dirs)} files")
    pen = pen_losses(out, report)
    for t, (n, miss, files) in value_losses(out, report).items():
        print(f"value {t:28} {n:7} in the originals, {miss:6} not found as such in the saved files, in {files} files")
    for k, (n, c, ad, files) in ind_spacing_report(out, report).items():
        print(f"paragraph {k:8} {n:7} in the originals, {c:6} with an attribute lost or changed (in {files} files), "
              f"{ad:6} with an attribute added")
    print("files with at least one of the lost items above:", len(set().union(*cat.values())) if cat else 0)
    b = bookmark_report(out, report)
    print(f"bookmarks: {b['marks']} in {b['files']} files; lost {b['lost']}, covering other text {b['changed']}; "
          f"files whose marks changed their order {b['order_files']}")
    print(f"internal links (w:hyperlink w:anchor): {b['links']} in {b['links_files']} files; "
          f"not found as such after saving {b['links_lost']}")
    print("files with a bookmark or an internal link that differs:", len(b["files_bad"]))
    for d_, what in b["bad"][:20]:
        print("   ", d_, what)
    f = field_report(out, report)
    print(f"fields: {f['fields']} in {f['files']} files (nested {f['nested']}), after saving {f['after']}; "
          f"lost {f['lost']}, written in another form {f['form']}, result text missing {f['result']}, "
          f"files whose dirty/fldLock flags differ {f['flags']}")
    print("  kinds before:", dict(f["kinds"].most_common()), " lost:", dict(f["kinds_lost"]))
    print("files with a field that differs:", len(f["files_lost"]))
    for d_, what, i in f["bad"][:20]:
        print("   ", d_, what, i)
    print(len(report), "files compared,", len(report_all), "files in all")


if __name__ == "__main__":
    sys.exit(main())
