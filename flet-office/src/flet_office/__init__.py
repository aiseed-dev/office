"""Documents and spreadsheets as Flet controls.

    import flet as ft
    from flet_office import Doc, Sheet, Form

The controls are the ones of `officework.flet`; this package gives them under
the name `flet_office`. In Flet's own window (`ft.run`) the engine (officework)
lays the pages out as they print and the controls draw them with Flet's own
Canvas, Stack and Container. In the aiseed office window (`officework.flet.run`)
the same controls are the window's editable grid and document.
"""

from officework.flet import Doc, Form, Sheet

__version__ = "0.3.0a2"
__all__ = ["Doc", "Sheet", "Form", "__version__"]
