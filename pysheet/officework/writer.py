"""The name before 0.21 of ``officework.app.doc`` (the document that is open in the app).

It stays so that written macros go on running: both names are the same module.
"""

import sys

from .app import doc

sys.modules[__name__] = doc
