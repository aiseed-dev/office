# Pictures of a .sheet.adoc: the files named in `[.images]` are read on opening, keep their
# names on saving and are never written over. Run by tests/python_smoke.rs.
import io
import os
import sys
import tempfile
import zipfile

from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


# Made-up pictures: only the first bytes tell the format
PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c02"
    "0000000b4944415478da6364f80f00010501012718e3660000000049454e44ae426082"
)
JPG = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xd9"
GIF = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;"
SVG = b'<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>'
EMF = b"\x01\x00\x00\x00" + b"\x00" * 36 + b" EMF" + b"\x00" * 44
WMF = bytes.fromhex("d7cdc69a") + b"\x00" * 30

PICTURES = {
    "images/写真 1.jpg": JPG,
    "images/logo.png": PNG,
    "images/a.gif": GIF,
    "pic/d_r__aw_.svg": SVG,
    "images/e.emf": EMF,
    "images/w.wmf": WMF,
}


def adoc(rows):
    lines = "".join(f"\n|{f} |{at} |0 |0 |20 |10" for f, at in rows)
    return (
        ".表\n|===\n|名前\n\n|りんご\n|===\n\n[.images]\n.表\n|===\n"
        "|file |at |dx |dy |width |height\n" + lines + "\n|===\n"
    )


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(data)


def read(path):
    with open(path, "rb") as f:
        return f.read()


def tree(folder):
    """Every file below the folder with its bytes and time of writing."""
    out = {}
    for root, _, files in os.walk(folder):
        for n in files:
            p = os.path.join(root, n)
            out[os.path.relpath(p, folder)] = (read(p), os.stat(p).st_mtime_ns)
    return out


def media(path_or_book):
    with zipfile.ZipFile(path_or_book) as z:
        return [z.read(n) for n in z.namelist() if n.startswith("xl/media/")]


def folder_with(tmp, name, rows, pictures):
    d = os.path.join(tmp, name)
    for f, data in pictures.items():
        write(os.path.join(d, f), data)
    write(os.path.join(d, "b.sheet.adoc"), adoc(rows).encode())
    return d


with tempfile.TemporaryDirectory() as tmp:
    rows = [(f.replace(" ", "%20"), f"B{i + 2}") for i, f in enumerate(PICTURES)]
    rows.append(("images/logo.png", "D9"))  # one picture used twice
    d = folder_with(tmp, "a", rows, PICTURES)
    src = os.path.join(d, "b.sheet.adoc")

    # opening reads the pictures
    wb = office_sheet.Book.open(src)
    check(not wb.unsupported, f"nothing to report: {wb.unsupported}")
    xlsx = os.path.join(tmp, "a.xlsx")
    wb.save(xlsx)
    got = media(xlsx)
    for f, data in PICTURES.items():
        check(data in got, f"{f} is not in the xlsx")
    check(all(got), "a part of 0 bytes")

    # saving without a change changes no byte and writes no picture again
    before = tree(d)
    wb.save(src)
    after = tree(d)
    check(before[ "b.sheet.adoc"][0] == after["b.sheet.adoc"][0], "the text changed")
    check(sorted(before) == sorted(after), f"files: {sorted(after)}")
    for k in before:
        if k != "b.sheet.adoc":
            check(before[k] == after[k], f"{k} was written again")

    # editing a cell leaves the [.images] lines as they were
    wb = office_sheet.Book.open(src)
    wb[0]["A2"] = "みかん"
    wb.save(src)
    text = read(src).decode()
    check(text == adoc(rows).replace("りんご", "みかん"), f"more than the cell changed:\n{text}")
    check(sorted(tree(d)) == sorted(before), "new files after an edit")

    # saving to another folder puts the pictures there
    e = os.path.join(tmp, "other")
    os.makedirs(e)
    wb.save(os.path.join(e, "c.sheet.adoc"))
    for f, data in PICTURES.items():
        p = os.path.join(e, f)
        check(os.path.isfile(p) and read(p) == data, f"{f} is not in the new folder")
    check(read(os.path.join(e, "c.sheet.adoc")) == read(src), "save as changed the text")

    # a file with other content is not written over: the picture takes another name
    e = os.path.join(tmp, "taken")
    write(os.path.join(e, "images/logo.png"), b"someone else's")
    wb.save(os.path.join(e, "c.sheet.adoc"))
    check(read(os.path.join(e, "images/logo.png")) == b"someone else's", "written over")
    wb = office_sheet.Book.open(os.path.join(e, "c.sheet.adoc"))
    wb.save(os.path.join(tmp, "t.xlsx"))
    check(media(os.path.join(tmp, "t.xlsx")).count(PNG) >= 1, "the renamed picture is lost")

    # new pictures get a free name
    d = folder_with(tmp, "new", [("images/表-2.png", "B2")], {"images/表-2.png": PNG})
    write(os.path.join(d, "images/表-3.png"), b"kept")
    src = os.path.join(d, "b.sheet.adoc")
    wb = office_sheet.Book.open(src)
    other = PNG + b"\x00"
    wb[0].add_image(other, "C3")
    wb.save(src)
    check(read(os.path.join(d, "images/表-2.png")) == PNG, "the old picture was written over")
    check(read(os.path.join(d, "images/表-3.png")) == b"kept", "a file of the folder was written over")
    wb = office_sheet.Book.open(src)
    wb.save(os.path.join(tmp, "n.xlsx"))
    got = media(os.path.join(tmp, "n.xlsx"))
    check(PNG in got and other in got, "one of the two pictures is lost")

    # what cannot be read keeps its path, is reported, and is not put into an xlsx
    write(os.path.join(tmp, "outside.png"), PNG)
    bad = [
        ("images/none.png", "B2"),
        ("../outside.png", "B3"),
        ("%2e%2e/outside.png", "B4"),
        (os.path.join(tmp, "outside.png"), "B5"),
        ("https://example.invalid/x.png", "B6"),
        ("data:image/png;base64,AAAA", "B7"),
        ("images/text.png", "B8"),
        ("images/link.png", "B9"),
    ]
    d = folder_with(tmp, "bad", bad, {"images/text.png": b"not a picture", "images/ok.png": PNG})
    if hasattr(os, "symlink") and sys.platform != "win32":
        os.symlink(os.path.join(tmp, "outside.png"), os.path.join(d, "images/link.png"))
    src = os.path.join(d, "b.sheet.adoc")
    wb = office_sheet.Book.open(src)
    said = "\n".join(t for t, _ in wb.unsupported)
    for f, _ in bad:
        check(f in said or f.startswith("data:") and "data:" in said, f"{f} is not reported:\n{said}")
    wb.save(os.path.join(tmp, "bad.xlsx"))
    check(media(os.path.join(tmp, "bad.xlsx")) == [], "an unread picture went into the xlsx")
    with zipfile.ZipFile(os.path.join(tmp, "bad.xlsx")) as z:
        check(not any("drawing" in n for n in z.namelist()), "an empty drawing")
    wb[0]["A2"] = "みかん"
    wb.save(src)
    check(read(src).decode() == adoc(bad).replace("りんご", "みかん"), "the paths did not stay")

    # a picture taken out of the book: its line goes, its file stays
    d = folder_with(tmp, "del", [("images/logo.png", "B2")], {"images/logo.png": PNG})
    src = os.path.join(d, "b.sheet.adoc")
    wb = office_sheet.Book.open(src)
    wb.remove(wb[0]) if len(wb.sheetnames) > 1 else None
    ws = wb.create_sheet("二")
    wb.remove(wb["表"])
    wb.save(src)
    check("[.images]" not in read(src).decode(), "the line of a deleted picture stayed")
    check(read(os.path.join(d, "images/logo.png")) == PNG, "the file of a deleted picture went")

print("test_adoc_images: ok")
