#!/usr/bin/env python3
"""Delete the old builds in target/debug. cargo never does it, and the folder fills the disk.

    python3 tools/clean_target.py            # show what would go
    python3 tools/clean_target.py --delete   # delete it

A file of `deps` and `examples` carries the hash of its build in its name
(`writer-acfc72d829b44c5d`). Of the files that differ only in the hash, the newest
KEEP stay, and so does everything younger than DAYS. The folders of `incremental` follow
the same rule. cargo builds a deleted file again when it needs it.

`target/release` is not touched. Do not run it with --delete while cargo builds: the
script takes the locks of cargo first and stops when a build holds it.
"""
import argparse
import collections
import os
import re
import shutil
import sys
import time
from pathlib import Path

DEBUG = Path(__file__).resolve().parent.parent / "target" / "debug"
HASHED = re.compile(r"(.+)-([0-9a-f]{16})(\..*)?$")
SESSION = re.compile(r"(.+)-([0-9a-z]+)$")


def size_of(path):
    """Bytes on the disk. A file with another hard link gives back nothing when deleted"""
    if path.is_dir():
        return sum(size_of(Path(d) / f) for d, _, fs in os.walk(path) for f in fs)
    s = path.lstat()
    return s.st_blocks * 512 if s.st_nlink == 1 else 0


def old_ones(debug, keep, days, now):
    groups = collections.defaultdict(list)
    for sub, pattern, folders in (
        ("deps", HASHED, False),
        ("examples", HASHED, False),
        ("incremental", SESSION, True),
    ):
        if not (debug / sub).is_dir():
            continue
        for e in os.scandir(debug / sub):
            m = pattern.match(e.name)
            if not m or e.is_symlink() or e.is_dir() != folders:
                continue
            kind = (m[3] or "") if pattern is HASHED else ""
            groups[(sub, m[1], kind)].append((e.stat().st_mtime, Path(e.path)))
    for files in groups.values():
        files.sort(reverse=True)
        for mtime, path in files[keep:]:
            if now - mtime > days * 86400:
                yield path


def locks_of_cargo(debug):
    """The locks cargo holds while it builds, or None when a build is running.

    cargo 1.98 has three of them. It gives them back before it runs the tests it built, so
    a test run does not stop this script: its programs are young and stay.
    """
    try:
        import fcntl
    except ImportError:  # Windows: a file in use cannot be deleted there anyway
        return []
    held = []
    for path in debug.glob(".cargo*lock"):
        f = open(path, "a")
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            return None
        held.append(f)
    return held


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--delete", action="store_true", help="delete (without it, only show)")
    ap.add_argument("--keep", type=int, default=2, help="newest builds of each file that stay (2)")
    ap.add_argument("--days", type=float, default=1, help="younger files stay (1)")
    a = ap.parse_args()
    if a.keep < 1 or a.days < 0:
        ap.error("--keep is 1 or more, --days is 0 or more")
    if not DEBUG.is_dir():
        print("target/debug: none")
        return 0
    locks = locks_of_cargo(DEBUG) if a.delete else []
    if locks is None:
        print("cargo is building. Run this again after the build.", file=sys.stderr)
        return 1
    freed = count = 0
    for path in list(old_ones(DEBUG, a.keep, a.days, time.time())):
        n = size_of(path)
        if a.delete:
            shutil.rmtree(path) if path.is_dir() else path.unlink()
        freed += n
        count += 1
    print(f"{'deleted' if a.delete else 'can be deleted'}: {count} old builds, {freed / 1e9:.1f} GB")
    print(f"free on this disk: {shutil.disk_usage(DEBUG).free / 1e9:.0f} GB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
