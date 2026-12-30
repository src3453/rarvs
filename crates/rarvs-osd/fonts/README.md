# RARVS OSD (rarvs_osd)

RARVS と reVHS の画面の文字とアイコンに使う、高さ 16 ドットのフォント。

| ファイル | 中身 |
| --- | --- |
| `rarvs_osd.txt` | 原本。1 字は高さ 16 ドットで、上の 14 行がベースラインより上。幅は字ごとに 1〜64 ドットで、字間を含む。RARVS 本体は、これを直接読んで描く |
| `rarvs_osd.ttf` | 原本から書き出したもの。reVHS の Web 画面が使う |
| `editor/` | エディタ |

## 字とアイコンを描く

```
node crates/rarvs-osd/fonts/editor/serve.mjs
```

<http://localhost:7395> を開く。保存すると、原本と TTF の両方を書き換える。画面には、次のビルドから出る。

- **字**: 左上の欄に入れて「追加」を押す。jiskan16 にある字 (かな、JIS 第一・第二水準の漢字、記号) は、その字形が下書きに入る。
- **アイコン**: 名前を付けて足す。RARVS のマークアップでは `{icon:名前}` と書く。色と縁取りは文字と同じように付く。
- **幅**: 半角の字は 12 ドット、漢字は 16 ドットから始まる。どの字も変えられる。
- **選択**: 囲んだところをドラッグで動かせる。コピーした絵は、ほかの字に重ねて貼り付けられる。
- **高さ**: 英数字と ASCII の記号は、いちばん上の 1 行を空けて描く。大文字は 2〜15 行目を使う。
- 黄色い線は、今ある字から割り出した高さと左右の幅。
- **映像での見え方**: 大きさ、縁取り、影は RARVS の描画と同じ。画質の「コンポジット」と「VHS」は、
  帯域と輪郭補正だけをまねた目安で、ノイズや揺れは入らない。

1 ドットの高さは、大きさ 2 で 1.5 ライン。横の画が 1 ドットだと、インターレースでちらつきやすい。2 ドット以上にするとよい。

RARVS のメニューは、1 字 12 ドットの等幅として並べている。そこで使う字 (英数字、半角カナ、罫線、`万円千土年日月木水火金`) の幅は変えない。
角の補間 (SAA5050 など) は、このフォントにはかけない。

原本をテキストエディタで直したときは、`serve.mjs --build` で TTF を作り直す。食い違うと、
`exported_ttf_matches_the_source` のテストが失敗する。

## 字形の出典

- 英数字: このフォントのために描いた。下書きは RARVS の 5×7 ドットの字 (`crates/rarvs-core/src/font.rs`) を 2 倍にしたもの。
  `E F H I K L Q T Z f j x y` は下書きのまま。
- 漢字: jiskan16 (JIS X 9051-1984 由来) の下書きを描き直した。条件は [rarvs-jtes の説明](../../rarvs-jtes/fonts/README.md)。
- 記号、矢印、アイコン: このフォントのために作った。
- 半角カナ: まだない。濁点、半濁点、句読点、かぎ括弧だけがある。

以前使っていた VCR-JP のデータは入っていない。ブロック記号や `E` `H` などの単純な字は、同じ大きさの格子に描くので形が一致する。

# RARVS OSD Modern (modern/)

欧文の Liberation Mono と和文の Noto Sans JP を合成した、なめらかな等幅の書体。OSD、字幕 (EIA-608)、文字放送 (JTES) で選べる。

| 名前 | 半角:全角 | 欧文 |
| --- | --- | --- |
| `rarvs_osd_modern_regular`、`rarvs_osd_modern_bold` | 3:5 | Liberation Mono のままの形 |
| `rarvs_osd_modern_half_regular`、`rarvs_osd_modern_half_bold` | 1:2 | 横 5/6、縦 0.9 に縮めた形 |

- 収録する字は、CP932 の字 (JIS 第一・第二水準、NEC・IBM の拡張)、CP932 にない常用漢字、欧文、ギリシャ文字、キリル文字、記号、罫線。
- `0` は、Liberation Mono の字から中央の点を外してある。
- アイコンと、ここにない記号は RARVS OSD の字で描く。
- OSD では、半角の送りが RARVS OSD の英数字と同じになる大きさで描く。
- 作り直すには [`modern/build.py`](modern/build.py) を使う。引数は、Liberation Mono の Regular と Bold、Noto Sans JP の可変フォント。

出典はどちらも SIL Open Font License 1.1 で、合成した書体も同じライセンス ([`modern/OFL.txt`](modern/OFL.txt))。

| 元の字体 | 版 | SHA-256 |
| --- | --- | --- |
| [Liberation Mono](https://github.com/liberationfonts/liberation-fonts) Regular | 2.1.5 | `f2b83c763e8afd21709333370bed4774337fae82267937e2b5aea7e2fbd922c1` |
| Liberation Mono Bold | 2.1.5 | `bd62a0672d0b9b6710b01df434c80ad54fa5f0835207eb7b17b7a761463067bb` |
| [Noto Sans JP](https://fonts.google.com/noto/specimen/Noto+Sans+JP) (Windows 11 付属の `NotoSansJP-VF.ttf`) | 2.04 | `5113756f8a3b5d01b2211025e267c50121e3b36f465b7bbaf3cdaf4c3430bfd0` |

# jiskan24.bin、8x16rk.bin、12x24rk.bin

OSD の書体 `jiskan16` と `jiskan24` で使う、漢字 ROM の字形。`jiskan16` の全角は [rarvs-jtes の jiskan16.bin](../../rarvs-jtes/fonts/README.md) を使う。
どちらの書体でも、ここにない字 (`▶`、`\`、アイコンなど) は RARVS OSD の字で描く。

出典は GNU intlfonts 1.4.2 (`https://ftp.gnu.org/gnu/intlfonts/intlfonts-1.4.2.tar.gz`) の `Japanese.X/` にある同じ名前の BDF。字形は変えていない。

| ファイル | 中身 | 形式 |
| --- | --- | --- |
| `jiskan24.bin` | JIS X 0208-1983 の 24 × 24 ドット字形 | 区 1〜94 × 点 1〜94 の順に 1 字 72 バイト (24 行 × 3 バイト) |
| `8x16rk.bin` | JIS X 0201 の英数字と半角カナ、8 × 16 ドット。`jiskan16` の半角 | 0x20〜0xDF の順に 1 字 16 バイト (16 行 × 1 バイト) |
| `12x24rk.bin` | 同じく 12 × 24 ドット。`jiskan24` の半角 | 0x20〜0xDF の順に 1 字 48 バイト (24 行 × 2 バイト。右の 4 ビットは空き) |

各行は上位ビットが左。字形のない位置は 0。どれも下の 2 行がベースラインより下。

- jiskan24: JIS X 9052-1983「ドットプリンタ用 24 ドット字形」由来。`COPYRIGHT "from JIS X 9052-1983, by permission to use"`。
  intlfonts の README では "JISX 9051-1984 permits free use"
- 8x16rk、12x24rk:

```
Copyright 1989 by Sony Corp.

Permission to use, copy, modify, and distribute this software and
its documentation for any purpose and without fee is hereby granted,
provided that the above copyright notices appear in all copies and
that both those copyright notices and this permission notice appear
in supporting documentation, and that the name of Sony Corp.
not be used in advertising or publicity pertaining to distribution
of the software without specific, written prior permission.  Sony
Corp. makes no representations about the suitability of this
software for any purpose.  It is provided "as is" without express or
implied warranty.

SONY DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE, INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS, IN NO EVENT SHALL SONY BE LIABLE FOR ANY
SPECIAL, INDIRECT OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER
RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF
CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN
CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```
