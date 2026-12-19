"""One page of a draw list as Flet canvas shapes and clip containers.

Nothing here needs a Flet page. Every position, size and font comes from the
list (docs/design/drawlist.ja.adoc).

What Flet's canvas cannot draw: the even-odd fill of a path and the clip of a
path are drawn as a plain fill without the clip, and a horizontal scale of a
text changes the character positions but not the shapes of the characters.
"""

import base64
import math

import flet as ft
import flet.canvas as cv


def _color(c, alpha=1.0):
    return c if alpha >= 1 else ft.Colors.with_opacity(alpha, c)


def _stroke(width, z):
    """The width of a line on the screen. A line is never thinner than one
    pixel: forms rule their boxes with lines of 0.12 point, which the print
    shows and which a screen would draw as a pale trace."""
    return max(width * z, 1.0)


def _elements(d, z):
    P = cv.Path
    out = []
    for seg in d:
        op = seg[0]
        if op == "M":
            out.append(P.MoveTo(seg[1] * z, seg[2] * z))
        elif op == "L":
            out.append(P.LineTo(seg[1] * z, seg[2] * z))
        elif op == "C":
            out.append(P.CubicTo(*[v * z for v in seg[1:]]))
        elif op == "Z":
            out.append(P.Close())
    return out


def _item(it, family_of, z, ox=0.0, oy=0.0):
    """The canvas shapes of one item of the list at zoom `z`.

    A text is shifted by (-ox, -oy) points, the corner of its clip box.
    """
    out = []
    t = it["type"]
    a = it.get("alpha", 1)
    if t == "fill":
        x, y, w, h = it["rect"]
        out.append(cv.Rect(x * z, y * z, w * z, h * z,
                           paint=ft.Paint(color=_color(it["color"], a), style=ft.PaintingStyle.FILL)))
    elif t == "line":
        dash = [v * z for v in it.get("dash", [])] or None
        out.append(cv.Line(it["from"][0] * z, it["from"][1] * z, it["to"][0] * z, it["to"][1] * z,
                           paint=ft.Paint(color=_color(it["color"], a), stroke_width=_stroke(it["width"], z),
                                          style=ft.PaintingStyle.STROKE, stroke_dash_pattern=dash)))
    elif t == "path":
        if it.get("fill"):
            out.append(cv.Path(_elements(it["d"], z),
                               paint=ft.Paint(color=_color(it["fill"], a), style=ft.PaintingStyle.FILL)))
        if it.get("stroke"):
            dash = [v * z for v in it.get("dash", [])] or None
            out.append(cv.Path(_elements(it["d"], z),
                               paint=ft.Paint(color=_color(it["stroke"], a), stroke_width=_stroke(it["width"], z),
                                              style=ft.PaintingStyle.STROKE, stroke_dash_pattern=dash)))
    elif t == "image":
        x, y, w, h = it["rect"]
        data = base64.b64decode(it["base64"])
        if it.get("clip"):
            cut = _cut(data, (x, y, w, h), it["clip"])
            if cut is None:
                return out
            data, (x, y, w, h) = cut
        out.append(cv.Image(src=data, x=x * z, y=y * z, width=w * z, height=h * z))
    elif t == "text":
        style = ft.TextStyle(size=it["size"] * z, font_family=family_of.get(it["font"]),
                             color=it["color"],
                             weight=ft.FontWeight.BOLD if it.get("bold") else None,
                             italic=bool(it.get("italic")),
                             letter_spacing=(it["letter_spacing"] * z
                                             if "letter_spacing" in it and "xs" not in it else None))
        # The canvas places text by its top, and the list gives that top.
        # The list turns left in degrees; the canvas turns right in radians.
        xs = it.get("xs")
        if xs is None:
            out.append(cv.Text((it["x"] - ox) * z, (it["top"] - oy) * z, it["text"], style=style,
                               rotate=-math.radians(it.get("rotation", 0))))
            return out
        # One text per character at its offset along the baseline. The offset
        # already holds letter spacing and horizontal scale.
        th = math.radians(it.get("rotation", 0))
        sin, cos = math.sin(th), math.cos(th)
        asc = it["baseline"] - it["top"]
        for ch, o in zip(it["text"], xs):
            if ch.isspace():
                continue
            bx, by = it["x"] + o * cos, it["baseline"] - o * sin
            out.append(cv.Text((bx - asc * sin - ox) * z, (by - asc * cos - oy) * z, ch, style=style,
                               rotate=-th))
    return out


def layers(page_list, family_of, z=1.0):
    """One page as `(bottom, clipped, top)`.

    `bottom` holds canvas shapes for everything except the clipped texts.
    `clipped` holds one Container per text that has `clip`, positioned in the
    page's Stack. `top` holds canvas shapes for the lines after the last text,
    which the list draws over the text.
    """
    items = page_list["items"]
    last_text = max((i for i, it in enumerate(items) if it["type"] == "text"), default=-1)
    bottom, clipped, top = [], [], []
    for i, it in enumerate(items):
        if it["type"] == "text" and it.get("clip"):
            cx, cy, cw, ch = it["clip"]
            clipped.append(ft.Container(
                left=cx * z, top=cy * z, width=cw * z, height=ch * z,
                clip_behavior=ft.ClipBehavior.HARD_EDGE,
                content=cv.Canvas(shapes=_item(it, family_of, z, cx, cy), width=cw * z, height=ch * z)))
        elif it["type"] == "line" and i > last_text:
            top.extend(_item(it, family_of, z))
        else:
            bottom.extend(_item(it, family_of, z))
    return bottom, clipped, top


def _cut(data, rect, clip):
    """The part of a stretched picture inside its clip box.

    Returns PNG bytes and the box they go in (points), or None when nothing is
    inside. The canvas image cannot clip, so the picture is cut with Pillow.
    Without Pillow it is drawn whole.
    """
    x, y, w, h = rect
    cx, cy, cw, ch = clip
    left, top, right, bottom = max(x, cx), max(y, cy), min(x + w, cx + cw), min(y + h, cy + ch)
    if right <= left or bottom <= top:
        return None
    try:
        import io
        from PIL import Image
    except ImportError:
        return data, rect
    pic = Image.open(io.BytesIO(data))
    sx, sy = pic.width / w, pic.height / h
    part = pic.crop((round((left - x) * sx), round((top - y) * sy),
                     round((right - x) * sx), round((bottom - y) * sy)))
    buf = io.BytesIO()
    part.save(buf, "PNG")
    return buf.getvalue(), (left, top, right - left, bottom - top)


def field_at(page_list, x, y):
    """The field whose rectangle holds the point (points), or None."""
    for f in page_list.get("fields", []):
        fx, fy, fw, fh = f["rect"]
        if fx <= x <= fx + fw and fy <= y <= fy + fh:
            return f
    return None
