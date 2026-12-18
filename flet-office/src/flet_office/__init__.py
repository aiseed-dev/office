"""Documents and spreadsheets as Flet controls.

    import flet as ft
    from flet_office import Doc, Sheet, Form

The engine (officework) lays the pages out as they print. The controls draw
those pages with Flet's own Canvas, Stack and Container.
"""

from ._view import Doc, Form, Sheet

__version__ = "0.3.0a1"
__all__ = ["Doc", "Sheet", "Form", "__version__"]
