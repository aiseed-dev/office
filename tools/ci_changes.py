#!/usr/bin/env python3
"""Which jobs of tests.yml the changed files need.

    python3 tools/ci_changes.py <base commit>    # the files changed from the base to HEAD
    python3 tools/ci_changes.py --all            # every job
    python3 tools/ci_changes.py --self-test

Prints `job=true` or `job=false` for each job, and writes the same lines to $GITHUB_OUTPUT.

The base is the last commit whose tests all passed, not the commit before: a run that was
cancelled or that failed leaves its files untested, and they count again in the next run.
A file that no rule names, and a base that git does not know, give every job.
"""
import os
import subprocess
import sys

JOBS = ("core", "core_other", "screens", "flet_office", "officepress")
ALL = set(JOBS)

# The crates of the engine: the app, officework for Python, flet-office and aiseed press are built on them
ENGINE = ("book", "engine", "face", "fletview", "lang", "odt", "ooxml", "ops", "paper", "pivot", "pyrun",
          "pysheet", "sheet", "sidecar", "webget")
# The crates of the app. The job `screens` runs the tests of `lang` too: they read these sources
APP = ("calc", "officework", "term", "ui", "writer")

# The first rule that fits a path decides. A name that ends with "/" is a folder
RULES = [
    # These choose the jobs, so a change of them is tried on all
    ((".github/workflows/tests.yml", "tools/ci_changes.py"), ALL),
    (("tools/ci-test.sh",), {"core", "core_other", "screens"}),
    (("tools/ci-clippy.sh",), {"core"}),
    (("tools/ci-python.sh",), {"flet_office"}),
    (("tools/ci-officepress.sh",), {"officepress"}),
    # The app shows these two
    (("LICENSE", "NOTICE.md"), {"screens"}),
    (("officepress/",), {"officepress"}),
    (("flet-office/",), {"flet_office"}),
    (tuple(f"{c}/" for c in APP), {"screens"}),
    (tuple(f"{c}/" for c in ENGINE) + ("Cargo.toml", "Cargo.lock", "sample/", "templates/"), ALL),
    # The answers of Excel, for function_check
    (("test/",), {"core"}),
    # The job `app-match` checks these, and it always runs. Some tests of the engine read a few of
    # the documents as samples of long text; they see the changed text in the next run of `core`
    (("docs/", "tools/", ".github/", ".claude/", "packaging/", "examples/",
      "AGENTS.md", "CLAUDE.md", "DESIGN.adoc", "HANDOVER.adoc",
      "README.adoc", "README.ja.adoc", "RELEASE.adoc", "RELEASE.ja.adoc"), set()),
]


def jobs_of(path):
    for names, jobs in RULES:
        if any(path.startswith(n) if n.endswith("/") else path == n for n in names):
            return jobs
    return ALL


def git(*args):
    return subprocess.run(("git",) + args, capture_output=True, text=True, encoding="utf-8")


def changed(base):
    """The paths that differ between the base and HEAD, or None when git cannot tell"""
    if git("cat-file", "-e", f"{base}^{{commit}}").returncode and \
            git("fetch", "--quiet", "--depth=1", "origin", base).returncode:
        return None
    # Without renames: a moved file counts at its old place and at its new one
    r = git("diff", "--name-only", "--no-renames", "-z", base, "HEAD")
    return None if r.returncode else [p for p in r.stdout.split("\0") if p]


def self_test():
    for paths, want in [
        ([], set()),
        (["docs/ja/README.adoc", "RELEASE.adoc", "tools/link_check.py"], set()),
        (["officepress/src/officepress/site.py", "docs/ja/README.adoc"], {"officepress"}),
        (["flet-office/README.md"], {"flet_office"}),
        (["calc/src/cmds.rs"], {"screens"}),
        (["officepress/README.md", "ui/i18n/ja.json"], {"officepress", "screens"}),
        (["book/src/lib.rs"], ALL),
        (["Cargo.lock"], ALL),
        (["a new folder/x"], ALL),
        (["README.adoc.txt"], ALL),
    ]:
        got = set().union(*map(jobs_of, paths))
        assert got == want, (paths, got)
    listed = [n.rstrip("/") for names, _ in RULES for n in names]
    gone = [n for n in listed if not os.path.exists(n)]
    assert not gone, f"rules for paths that are not there: {gone}"
    members = next(l for l in open("Cargo.toml", encoding="utf-8") if l.startswith("members"))
    new = set(members.split('"')[1::2]) - set(ENGINE) - set(APP)
    assert not new, f"crates that stand in neither list: {new}"
    print("ok")


def main():
    os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
    arg = sys.argv[1].strip() if len(sys.argv) > 1 else ""
    if arg == "--self-test":
        return self_test()
    paths = changed(arg) if arg and arg != "--all" else None
    if paths is None:
        jobs = ALL
        print("every job", "(asked for)" if arg == "--all" else f"(no usable base: {arg or 'none'})")
    else:
        jobs = set().union(*map(jobs_of, paths))
        print(f"{len(paths)} files changed since {arg}")
    lines = [f"{j}={'true' if j in jobs else 'false'}" for j in JOBS]
    print("\n".join(lines))
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as f:
            f.write("\n".join(lines) + "\n")


main()
