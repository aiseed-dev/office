"""aiseed press: a website with writers, built from a folder of .md, .adoc and .html pages.

    from officepress import site
    site.build("~/site")

Run `python -m officepress --help` for the commands, or `python -m officepress app`
for the site management app.
"""

__version__ = "0.1.0a3"


def __getattr__(name):
    """`officepress.import_wxr` and `officepress.ImportReport` (loaded when first used)."""
    if name in ("import_wxr", "ImportReport"):
        from . import _wpimport
        return getattr(_wpimport, name)
    if name in ("list_designs", "use_design", "check_design", "preview_design", "DesignError", "DesignReport",
                "site_designs", "switch_design", "SiteDesign"):
        from . import _design
        return getattr(_design, name)
    if name in ("read_menu", "write_menu", "delete_menu", "menu_choices"):
        from . import _menus
        return getattr(_menus, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
