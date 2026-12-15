"""`openpyxl.formatting.rule`: the rule classes and the helper functions that
build them. The names, the arguments and the attributes are openpyxl's; the
engine reads them when the rule is added with `ws.conditional_formatting.add`."""
from ..styles.differential import DifferentialStyle

_TYPES = (
    "expression", "cellIs", "colorScale", "dataBar", "iconSet", "top10",
    "uniqueValues", "duplicateValues", "containsText", "notContainsText",
    "beginsWith", "endsWith", "containsBlanks", "notContainsBlanks",
    "containsErrors", "notContainsErrors", "timePeriod", "aboveAverage",
)
_CFVO_TYPES = ("num", "percent", "max", "min", "formula", "percentile")


class FormatObject:
    """One point of a colour scale, a data bar or an icon set (`cfvo`)."""

    def __init__(self, type, val=None, gte=None, extLst=None):  # noqa: A002
        if type not in _CFVO_TYPES:
            raise ValueError(f"the type of a point is one of {_CFVO_TYPES}, not {type!r}")
        self.type = type
        self.val = val
        self.gte = gte

    def __repr__(self):
        return f"<FormatObject {self.type} {self.val}>"


class ColorScale:
    def __init__(self, cfvo=None, color=None):
        self.cfvo = list(cfvo or [])
        self.color = list(color or [])


class DataBar:
    def __init__(self, minLength=None, maxLength=None, showValue=None, cfvo=None,
                 color=None):
        self.minLength = minLength
        self.maxLength = maxLength
        self.showValue = showValue
        self.cfvo = list(cfvo or [])
        self.color = color


class IconSet:
    def __init__(self, iconSet=None, showValue=None, percent=None, reverse=None,
                 cfvo=None):
        self.iconSet = iconSet
        self.showValue = showValue
        self.percent = percent
        self.reverse = reverse
        self.cfvo = list(cfvo or [])


class Rule:
    """One conditional formatting rule (`cfRule`)."""

    def __init__(self, type, dxfId=None, priority=0, stopIfTrue=None,  # noqa: A002
                 aboveAverage=None, percent=None, bottom=None, operator=None,
                 text=None, timePeriod=None, rank=None, stdDev=None,
                 equalAverage=None, formula=(), colorScale=None, dataBar=None,
                 iconSet=None, extLst=None, dxf=None):
        if type not in _TYPES:
            raise ValueError(f"the type of a rule is one of {_TYPES}, not {type!r}")
        self.type = type
        self.dxfId = dxfId
        self.priority = priority
        self.stopIfTrue = stopIfTrue
        self.aboveAverage = aboveAverage
        self.percent = percent
        self.bottom = bottom
        self.operator = operator
        self.text = text
        self.timePeriod = timePeriod
        self.rank = rank
        self.stdDev = stdDev
        self.equalAverage = equalAverage
        self.formula = formula
        self.colorScale = colorScale
        self.dataBar = dataBar
        self.iconSet = iconSet
        self.dxf = dxf

    def __repr__(self):
        return f"<Rule {self.type} {self.operator or ''}>"


def ColorScaleRule(start_type=None, start_value=None, start_color=None,  # noqa: N802
                   mid_type=None, mid_value=None, mid_color=None,
                   end_type=None, end_value=None, end_color=None):
    formats = []
    if start_type is not None:
        formats.append(FormatObject(type=start_type, val=start_value))
    if mid_type is not None:
        formats.append(FormatObject(type=mid_type, val=mid_value))
    if end_type is not None:
        formats.append(FormatObject(type=end_type, val=end_value))
    colors = [c for c in (start_color, mid_color, end_color) if c is not None]
    return Rule(type="colorScale", colorScale=ColorScale(cfvo=formats, color=colors))


def FormulaRule(formula=None, stopIfTrue=None, font=None, border=None, fill=None):  # noqa: N802
    rule = Rule(type="expression", formula=formula, stopIfTrue=stopIfTrue)
    rule.dxf = DifferentialStyle(font=font, border=border, fill=fill)
    return rule


def CellIsRule(operator=None, formula=None, stopIfTrue=None, font=None, border=None,  # noqa: N802
               fill=None):
    expand = {">": "greaterThan", ">=": "greaterThanOrEqual", "<": "lessThan",
              "<=": "lessThanOrEqual", "=": "equal", "==": "equal", "!=": "notEqual"}
    operator = expand.get(operator, operator)
    rule = Rule(type="cellIs", operator=operator, formula=formula, stopIfTrue=stopIfTrue)
    rule.dxf = DifferentialStyle(font=font, border=border, fill=fill)
    return rule


def IconSetRule(icon_style=None, type=None, values=None, showValue=None,  # noqa: A002, N802
                percent=None, reverse=None):
    cfvo = [FormatObject(type, val) for val in values]
    icon_set = IconSet(iconSet=icon_style, cfvo=cfvo, showValue=showValue,
                       percent=percent, reverse=reverse)
    return Rule(type="iconSet", iconSet=icon_set)


def DataBarRule(start_type=None, start_value=None, end_type=None, end_value=None,  # noqa: N802
                color=None, showValue=None, minLength=None, maxLength=None):
    start = FormatObject(start_type, start_value)
    end = FormatObject(end_type, end_value)
    data_bar = DataBar(cfvo=[start, end], color=color, showValue=showValue,
                       minLength=minLength, maxLength=maxLength)
    return Rule(type="dataBar", dataBar=data_bar)
