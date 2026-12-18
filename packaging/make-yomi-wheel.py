#!/usr/bin/env python3
"""Make the PyPI wheel `officework-yomi` (py3-none-any) without pip or build.

    make-yomi-wheel.py <officework-yomi.bin> <licence text> <version> <out dir>

The wheel holds the data file, the licence text and `officework_yomi/__init__.py`
with `path()`, which `officework.yomi` calls to find the file.
"""
import base64
import hashlib
import sys
import zipfile
from pathlib import Path

INIT = '''"""The reading dictionary for officework (made from the Mozc open source dictionary).

``officework.yomi`` finds the file by itself; ``path()`` is what it asks.
The licence texts are in ``LICENSE-mozc-dictionary.txt`` next to the file.
"""
from pathlib import Path

FILE_NAME = "officework-yomi.bin"


def path():
    """The path of the dictionary file."""
    return Path(__file__).with_name(FILE_NAME)
'''

METADATA = """Metadata-Version: 2.1
Name: officework-yomi
Version: {version}
Summary: Reading dictionary (furigana) for officework, made from the Mozc open source dictionary
Home-page: https://github.com/aiseed-dev/office
Author: aiseed-dev
License: BSD-3-Clause (Mozc), IPAdic and Okinawa dictionary licences; see LICENSE-mozc-dictionary.txt
Classifier: Programming Language :: Python :: 3
Classifier: Natural Language :: Japanese
Requires-Python: >=3.8
Description-Content-Type: text/plain

The reading dictionary of officework (``officework.yomi``) and of aiseed office.
It holds one data file made from the Mozc open source dictionary
(google/mozc, src/data/dictionary_oss) and its licence texts. Install it next to
officework; ``officework.yomi("日本語を読む")`` then returns ``にほんごをよむ``.
"""

WHEEL = """Wheel-Version: 1.0
Generator: aiseed-office make-yomi-wheel.py
Root-Is-Purelib: true
Tag: py3-none-any
"""


def record_line(name: str, data: bytes) -> str:
    h = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b"=").decode()
    return f"{name},sha256={h},{len(data)}"


def main() -> None:
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    data_file, licence_file, version, out_dir = sys.argv[1:]
    dist = f"officework_yomi-{version}"
    files = {
        "officework_yomi/__init__.py": INIT.encode(),
        "officework_yomi/officework-yomi.bin": Path(data_file).read_bytes(),
        "officework_yomi/LICENSE-mozc-dictionary.txt": Path(licence_file).read_bytes(),
        f"{dist}.dist-info/METADATA": METADATA.format(version=version).encode(),
        f"{dist}.dist-info/WHEEL": WHEEL.encode(),
        f"{dist}.dist-info/licenses/LICENSE-mozc-dictionary.txt": Path(licence_file).read_bytes(),
    }
    record = [record_line(n, d) for n, d in files.items()]
    record.append(f"{dist}.dist-info/RECORD,,")
    files[f"{dist}.dist-info/RECORD"] = ("\n".join(record) + "\n").encode()
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    wheel = out / f"{dist}-py3-none-any.whl"
    with zipfile.ZipFile(wheel, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in files.items():
            info = zipfile.ZipInfo(name, date_time=(2026, 12, 15, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            z.writestr(info, data)
    print(wheel)


if __name__ == "__main__":
    main()
