# U マチック / U マチック SP

低域変換方式なので専用のモデルは持たず、VHS やベータと同じテープモデル (`rarvs-ntsc` の `tape`) を下の値で使う。
値の元は `src/lib/params.ts` の `formatSpecs`。

## 値と出典

| 項目 | 標準 (Lo-band) | SP | 出典 |
| --- | --- | --- | --- |
| Y の搬送波 (NTSC) | 3.8–5.4 MHz | 5.4–7.0 MHz | [1] [2]。SP は白の 7.0 MHz だけが文献の値で、下端は偏移 1.6 MHz から決めた |
| Y の搬送波 (PAL) | 3.8–5.4 MHz (仮定) | 5.6–7.2 MHz | [2] |
| 低域変換周波数 (NTSC) | 688.374 kHz | 688 kHz (仮定) | [1] |
| 低域変換周波数 (PAL) | 685.991 kHz | 983.803 kHz | [3] [2] |
| 書き込み速度 | 10.26 m/s (NTSC)、8.54 m/s (PAL) | 同じ | [2] |
| テープ速度 | 95.3 mm/s | 同じ | [3] |
| 水平解像度 | 250 本 | 300–330 本 | [4] [5] |
| S/N | 46 dB 以上 | 46 dB 以上 (カラー) | [4] [5] |

出典どうしの食い違い:

- SP の NTSC の搬送波を 5.0–6.6 MHz とする資料もある [6]
- SP の PAL の低域変換周波数は、[2] の中に 924 kHz とする箇所と、Hi-band (983.803 kHz) のままとする箇所がある。後者を使った

出典

1. SMPTE RP 87-1999 <https://pub.smpte.org/doc/rp87/19991105-pub/rp0087-1999_stable2004.pdf> (検索結果の抜粋で確認)
2. Wikipedia, U-matic <https://en.wikipedia.org/wiki/U-matic>
3. PALsite, U-matic format <https://umatic.palsite.com/format.html> (愛好家のサイト)
4. PALsite, BVU-950 <https://umatic.palsite.com/bvu950spec.shtml>
5. VO-9850 の仕様の転載 <https://sonyumatic.blogspot.com/2012/02/sony-u-matic-vo-9850-specifications.html>
6. Sencore Tech Tip 189 <https://xdevs.com/doc/Sencore/Sencore_Tech_Tips/TT189p%20-%20Comparison%20Of%20VCR%20Formats.pdf>

## 仮定した値

- 帯域 3.1 / 4.1 MHz は解像度を 80 本/MHz で割った値。伝送路の帯域 8 / 11 MHz と RF ノイズは S/N から逆算した
- 色の雑音 (AM 0.4 IRE、位相 1°) とドロップアウトの頻度は、家庭用より少ないとして決めた
- SP は RF の飽和レベルを 3 に緩めてある。既定の 1.5 では、飽和で出る高調波が計算の標本化で折り返し、雑音を 0 にしても S/N が 37 dB で頭打ちになる

測定 (NTSC、灰色、受像機の出力): 標準 46.1 dB、SP 45.0 dB (`crates/rarvs-ntsc/tests/umatic_typec.rs`)。

細かい縦縞 (2.5 MHz 前後、大振幅) には弱い横筋が出る。S-VHS の設定でも同じで、共通の FM モデルの復調の性質。雑音の少ない SP では目立ちやすい。

## 省いたもの

- Hi-band (BVU) は独立した項目にしていない。搬送波 4.8–6.4 MHz、低域変換 984 kHz を手で入れれば近くなる
- Y と低域変換クロマをそのまま渡すダビング端子 (Y/688)。ダビングはコンポジットで重ねる
