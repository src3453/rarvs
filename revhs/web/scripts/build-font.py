"""851手書き雑フォントを、画面に埋め込む大きさに絞り、字間を詰める。

    pip install fonttools brotli
    python build-font.py 851tegaki_zatsu_normal_0883.ttf ../src/assets/851tegaki-zatsu-tight.woff2

もとの字はどれも同じ幅の枠に入っているので、枠を字の実際の幅まで縮めて、続けて書いたように見せる。
"""

import sys

from fontTools import subset
from fontTools.ttLib import TTFont

# 欧文、記号、かな、漢字、全角の英数。ハングルや絵文字などは外す
RANGES = [(0x20, 0x24F), (0x370, 0x45F), (0x2000, 0x27BF), (0x3000, 0x30FF), (0x3200, 0x33FF), (0x4E00, 0x9FFF), (0xF900, 0xFAFF), (0xFF00, 0xFFEF)]
# 字の左右に残すすき間と、空白の幅の上限 (字の大きさに対する割合)
SIDE, SPACE = 0.03, 0.3


def main(source: str, out: str) -> None:
    font = TTFont(source)
    options = subset.Options(layout_features=[], hinting=False, drop_tables=["GSUB", "GPOS", "GDEF", "vhea", "vmtx", "kern", "DSIG"])
    s = subset.Subsetter(options)
    s.populate(unicodes=[c for a, b in RANGES for c in range(a, b + 1)])
    s.subset(font)

    em = font["head"].unitsPerEm
    glyphs, metrics = font["glyf"], font["hmtx"].metrics
    side = round(em * SIDE)
    for name, (advance, _) in list(metrics.items()):
        g = glyphs[name]
        if g.numberOfContours == 0:
            metrics[name] = (min(advance, round(em * SPACE)), 0)
            continue
        if g.isComposite():
            sys.exit(f"部品を組み合わせた字には対応していない: {name}")
        g.coordinates.translate((side - g.xMin, 0))
        g.recalcBounds(glyphs)
        metrics[name] = (g.xMax + side, g.xMin)
    font.flavor = "woff2"
    font.save(out)
    print(len(font.getBestCmap()), "字")


main(*sys.argv[1:])
