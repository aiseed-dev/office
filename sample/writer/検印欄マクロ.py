# 文書のマクロの見本 — 文書の末尾に検印欄(承認・確認・担当)を足します。
#
# 使い方: 文書のフォルダーの macros/ に置き、pyproject.toml の officework.plugins に
# 書きます(templates/ が同じ形の見本)。フォルダーを信用してから、表示タブ > マクロの
# ダイアログで実行します。Ctrl+Z の 1 回で戻ります。保存は利用者がします。
#
# 単体でも試せます: python sample/writer/検印欄マクロ.py 文書.docx

検印欄 = """|===
|承認 |確認 |担当

|　 |　 |　
|===
"""


def 検印欄を足す(d):
    d.insert_blocks(d.block_count, 検印欄)


def main():
    """マクロとして: 開いている文書に足す"""
    from officework.app import doc
    検印欄を足す(doc.Doc.attach())
    print("検印欄を末尾に足しました(Ctrl+Z で戻せます)")


if __name__ == "__main__":
    import sys
    from pathlib import Path

    from officework import doc

    if len(sys.argv) < 2:
        main()
    else:
        元 = Path(sys.argv[1])
        d = doc.Doc.open(str(元))
        検印欄を足す(d)
        先 = 元.with_name(元.stem + "_検印欄つき.docx")
        d.save(str(先))
        print(f"{先} に書きました")
