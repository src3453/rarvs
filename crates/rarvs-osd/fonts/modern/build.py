# /// script
# requires-python = ">=3.10"
# dependencies = ["fonttools==4.60.1"]
# ///
"""Liberation Mono と Noto Sans JP から rarvs_osd_modern_{regular,bold}.ttf (半角:全角 = 3:5) と
rarvs_osd_modern_half_{regular,bold}.ttf (1:2) を作る。

    uv run build.py <LiberationMono-Regular.ttf> <LiberationMono-Bold.ttf> <NotoSansJP の可変フォント>

- 1 em = 1000。全角はどちらの版も Noto Sans JP のままの 1000
- 3:5 版の半角は、Liberation Mono のままの 600
- 1:2 版の半角は 500。Liberation Mono を横 5/6、縦 0.9 に縮める。罫線は上下がつながるように、縦を縮めない
- 欧文 (U+2000 より前) と罫線は Liberation Mono、ほかの字は Noto Sans JP から取り、なければもう一方で補う
- Liberation Mono の `0` は、中央の点を外す
- `≒` はどちらにもないので、Noto Sans JP の `＝` と `・` を組み合わせて作る
- 半角カナは Noto Sans JP の字を、半角の送りの中央に置く
- 収録する字は `characters` のとおり。ヒントと OpenType の機能は入れない (fontdue は使わない)
"""

import sys
from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

EM = 1000
ASCENT, DESCENT = 900, 220
# 名前と半角の送り
FAMILIES = {"RARVS OSD Modern": 600, "RARVS OSD Modern Half": 500}
COPYRIGHT = (
    "Digitized data copyright (c) 2010 Google Corporation with Reserved Font Arimo, Tinos and Cousine. "
    "Copyright (c) 2012 Red Hat, Inc. with Reserved Font Name Liberation. "
    "(c) 2014-2021 Adobe (http://www.adobe.com/), with Reserved Font Name 'Source'."
)
LICENSE = "This Font Software is licensed under the SIL Open Font License, Version 1.1."


def characters() -> set[int]:
    """CP932 (JIS 第一・第二水準と NEC・IBM の拡張)、常用漢字のうち CP932 にない字、欧文と記号"""
    chars = set()
    leads = [*range(0x81, 0xA0), *range(0xE0, 0xFD)]
    for code in [bytes([b]) for b in range(0x20, 0xE0)] + [bytes([a, b]) for a in leads for b in range(0x40, 0xFD)]:
        try:
            text = code.decode("cp932")
        except UnicodeDecodeError:
            continue
        chars.update(map(ord, text))
    chars.update(map(ord, "𠮟塡剝頰"))
    # CP932 と JIS で Unicode への当て方が違う字
    chars.update(map(ord, "〜−‖—¢£¬¦"))
    chars.update(range(0x20, 0x7F))
    chars.update(range(0xA0, 0x180))
    chars.update(range(0x370, 0x460))
    chars.update(range(0x2010, 0x2028))
    chars.update(range(0x2190, 0x219A))
    chars.update(range(0x2500, 0x2600))
    chars.update(range(0x2660, 0x2670))
    chars.update(map(ord, "€™℠®©⅛⅜⅝⅞▶◀⏩⏪⏸⏹⏺"))
    # 私用領域 (外字) は RARVS OSD のアイコンが使う
    return {c for c in chars if c >= 0x20 and not 0x7F <= c < 0xA0 and not 0xE000 <= c < 0xF900}


def from_liberation(c: int) -> bool:
    return c < 0x2000 or 0x2500 <= c < 0x25A0


def without_dot(zero):
    """`0` の 3 本の輪郭 (外側、内側、点) から、いちばん小さい点を除く"""
    contours, start = [], 0
    for end in zero.endPtsOfContours:
        contours.append(range(start, end + 1))
        start = end + 1
    assert len(contours) == 3, "0 の輪郭が 3 本ではない"

    def height(contour):
        ys = [zero.coordinates[i][1] for i in contour]
        return max(ys) - min(ys)

    dot = min(contours, key=height)
    keep = [i for c in contours if c is not dot for i in c]
    zero.coordinates = type(zero.coordinates)([zero.coordinates[i] for i in keep])
    zero.flags = type(zero.flags)("B", [zero.flags[i] for i in keep])
    ends = [len(c) for c in contours if c is not dot]
    zero.endPtsOfContours = [ends[0] - 1, ends[0] + ends[1] - 1]
    zero.numberOfContours = 2
    return zero


def approximately_equal(kanji: "Source"):
    """`＝` の左上と右下に、`・` の点を置く"""
    bars, _ = kanji.draw(kanji.cmap[ord("＝")], None)
    dot, _ = kanji.draw(kanji.cmap[ord("・")], None)
    for g in (bars, dot):
        g.recalcBounds(None)
    pen = TTGlyphPen(None)
    bars.draw(pen, None)
    gap, middle = 60, (bars.yMin + bars.yMax) / 2
    offset = (bars.yMax - bars.yMin) / 2 + gap + (dot.yMax - dot.yMin) / 2
    cx, cy = (dot.xMin + dot.xMax) / 2, (dot.yMin + dot.yMax) / 2
    for x, y in ((bars.xMin + 130, middle + offset), (bars.xMax - 130, middle - offset)):
        dot.draw(TransformPen(pen, (1, 0, 0, 1, x - cx, y - cy)), None)
    return pen.glyph(), EM


class Source:
    def __init__(self, font: TTFont):
        self.cmap, self.glyphs, self.hmtx = font.getBestCmap(), font.getGlyphSet(), font["hmtx"]
        self.scale = EM / font["head"].unitsPerEm

    def draw(self, name: str, width: int | None, sx: float = 1, sy: float = 1):
        """字形と送り。`sx`、`sy` 倍に縮め、`width` を渡すと、その送りの中央に置く"""
        advance = round(self.hmtx[name][0] * self.scale * sx)
        shift = 0 if width is None else (width - advance) / 2
        record, pen = DecomposingRecordingPen(self.glyphs), TTGlyphPen(None)
        self.glyphs[name].draw(record)
        record.replay(TransformPen(pen, (self.scale * sx, 0, 0, self.scale * sy, shift, 0)))
        return pen.glyph(), advance if width is None else width


def build(latin: Source, kanji: Source, family: str, half_width: int, style: str, weight: int, out: Path):
    sx = half_width / 600
    sy = 1 if half_width == 600 else 0.9
    notdef, advance = latin.draw(".notdef", half_width, sx, sy)
    glyphs, metrics, cmap, missing, made = {".notdef": notdef}, {".notdef": advance}, {}, [], {}
    for c in sorted(characters()):
        first, second = (latin, kanji) if from_liberation(c) else (kanji, latin)
        source = first if c in first.cmap else second
        if c == ord("≒"):
            glyphs["u2252"], metrics["u2252"] = approximately_equal(kanji)
            cmap[c] = "u2252"
            continue
        if c not in source.cmap:
            missing.append(chr(c))
            continue
        half = source is latin or 0xFF61 <= c <= 0xFF9F
        key = (id(source), source.cmap[c], half)
        if key not in made:
            made[key] = name = f"u{c:04X}"
            squeeze = (sx, 1 if 0x2500 <= c < 0x25A0 else sy) if source is latin else (1, 1)
            glyphs[name], metrics[name] = source.draw(source.cmap[c], half_width if half else None, *squeeze)
            if c == ord("0"):
                without_dot(glyphs[name])
        cmap[c] = made[key]
    fb = FontBuilder(EM, isTTF=True)
    fb.setupGlyphOrder(list(glyphs))
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    table = fb.font["glyf"]
    fb.setupHorizontalMetrics({n: (w, getattr(table[n], "xMin", 0)) for n, w in metrics.items()})
    fb.setupHorizontalHeader(ascent=ASCENT, descent=-DESCENT)
    fb.setupNameTable({
        "copyright": COPYRIGHT, "familyName": family, "styleName": style, "uniqueFontIdentifier": f"1.0;{family} {style}",
        "fullName": f"{family} {style}", "version": "Version 1.000", "psName": f"{family.replace(' ', '')}-{style}",
        "description": "Composed of Liberation Mono 2.1.5 and Noto Sans JP 2.004 for RARVS.",
        "licenseDescription": LICENSE, "licenseInfoURL": "https://openfontlicense.org",
    }, mac=False)
    bold = weight >= 700
    fb.setupOS2(version=4, sTypoAscender=ASCENT, sTypoDescender=-DESCENT, sTypoLineGap=0, usWinAscent=ASCENT, usWinDescent=DESCENT,
                usWeightClass=weight, fsSelection=0x80 | (0x20 if bold else 0x40), sCapHeight=round(659 * sy), sxHeight=round(528 * sy), fsType=0)
    fb.font["head"].macStyle = int(bold)
    # 作るたびに中身が変わらないように、日時は固定する
    fb.font["head"].created = fb.font["head"].modified = 3_850_000_000
    fb.font.recalcTimestamp = False
    fb.setupPost(keepGlyphNames=False)
    fb.save(out)
    print(f"{out.name}: {len(cmap)} 字、{out.stat().st_size:,} バイト。元の字体にない字: {''.join(missing) or 'なし'}")


def main():
    regular, bold, noto = sys.argv[1:]
    here = Path(__file__).parent
    for style, weight, path in (("Regular", 400, regular), ("Bold", 700, bold)):
        kanji = instantiateVariableFont(TTFont(noto), {"wght": weight})
        latin, kanji = Source(TTFont(path)), Source(kanji)
        for family, half_width in FAMILIES.items():
            name = f"{family} {style}".lower().replace(" ", "_")
            build(latin, kanji, family, half_width, style, weight, here / f"{name}.ttf")


main()
