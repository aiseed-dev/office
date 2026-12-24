"""The name before 0.21 of ``officework.app.sheet`` (the workbook that is open in the app).

It stays so that written macros go on running: both names are the same module.
"""

import sys

from .app import sheet

sys.modules[__name__] = sheet
