# 消費税の計算。pyproject.toml の officework.funcs に登録してあるので、
# このフォルダーを信用すると、式から呼べます。
#   =税込(1000)          → 1100
#   =税込(A1, 8)         → 軽減税率で
#   =税抜(1100)          → 1000(逆算)
#   =税額(1000)          → 100
#   =合計(A1:A10)        → 範囲をまとめて(表のまま渡せます)
# 標準ライブラリだけで動きます。セルから呼ぶ関数は、ネットに出られません。


def 税込(金額, 率=10):
    """税を足して円に丸める(既定は 10%)"""
    return round(float(金額) * (1 + float(率) / 100))


def 税抜(税込金額, 率=10):
    """税込みから税抜きを逆算する"""
    return round(float(税込金額) / (1 + float(率) / 100))


def 税額(金額, 率=10):
    """税のぶんだけ"""
    return 税込(金額, 率) - round(float(金額))


def 合計(*値):
    """数を足す。範囲(A1:A10)もそのまま渡せます。

    範囲は表(行の並び)で届くので、平らにしてから足します。
    数でないもの(見出しの文字など)は飛ばします。
    """
    def 平ら(x):
        if isinstance(x, (list, tuple)):
            for y in x:
                yield from 平ら(y)
        else:
            yield x

    合 = 0.0
    for v in 平ら(値):
        try:
            合 += float(v)
        except (TypeError, ValueError):
            continue  # 文字は飛ばす(見出しの入った範囲でも落ちない)
    return 合
