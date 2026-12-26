# VCR playback noise reduction

Code: `crates/rarvs-composite/src/nr.rs`. The controls are in **再生 NR (高級 VCR)**. Both strengths default to zero, which leaves the picture untouched.

## What the sources say

### YNR (analog, 1H)

- **JVC VTG82063, Fig. 3-4-9** gives the playback circuit. The input feeds a loop (adder, 1H delay, gain *k*) whose output is scaled by *1 − k*. That low-pass is subtracted from the input, and the residual goes through a gain *g* and a limiter before being subtracted from the input. The loop runs on the input, not on the limited output. The guide gives no value for *k*, *g* or the limiter.
- **Panasonic AN3501NFBP**: the YNR limiter output is 110 mVp-p for a 100 mVp-p input and falls to 25–40 mVp-p for 300–800 mVp-p. The video output is 2.1 Vp-p at 100% white.
- **Sanyo LA7386**: S/N improvement of at least 2.5 dB in LP/EP and 1.5 dB in SP, for noise at −30 dB. "Noncorrelation detection level" is 22 IRE (typ.).

### 3D-DNR (digital, one frame)

- **NEC µPD64083**, chapter 7 and register 06h: current field minus the noise-reduced field one frame earlier → nonlinear filter → subtracted from the current field, for Y and C separately. The filter has slope *k* = 6/8 or 7/8, a limit of 0–3 LSB, and returns to zero at 6 or 8 LSB with slope −1 (LSB at 8 bits). The standard setting is 6/8, 1 LSB, 6 LSB. 140 IRE is 820 of 1024 codes with the pedestal at 256, so 1 LSB at 8 bits is 0.68 IRE. NR stops for signals with non-standard vertical or frame sync.
- **Toshiba TC9098F** (*Toshiba Review*, 1995; used in the A-BV3): 8-bit converters, a 2 Mbit frame memory for Y and R−Y/B−Y, motion detection from both Y and C. The Y noise is taken from a low-passed Y and subtracted from the full-band Y. Measured improvement: luma about 1 dB (SP) and 2 dB (EP) at the best input S/N, more for noisier input; chroma about 2–3 dB (SP) and 4 dB (EP).

### Corrections to earlier notes

- The 6-bit, 10.7 MHz digitizer in VTG82063 section 3.6 belongs to the still / multi-screen field memory. It is not a noise reducer, so it no longer sets the default bit depth.
- The notes on JVC's HR-S9500 (Hadamard transform, dynamic vector correction) could not be checked again: the linked transcription was not accessible. Nothing in the model depends on them.

## Model

| Part | Value | Basis |
| --- | --- | --- |
| YNR topology | Fig. 3-4-9 | JVC |
| YNR *k* | 0.5 | assumption, fits the LA7386 figures |
| YNR *g* | strength 0–1 | 0.35 ≈ 1.6 dB, 0.55 ≈ 2.6 dB, 1 ≈ 4.8 dB on white noise |
| YNR limiter | ±3.7 IRE | AN3501, converted with 2.1 Vp-p = 140 IRE |
| YNR off, loop restarted | line difference > 22 IRE | level from LA7386; what the chip does then is an assumption |
| DNR *k* | strength × 7/8 | µPD64083 |
| DNR zero level | motion threshold, default 5.5 IRE | 8 LSB of the µPD64083 |
| DNR limit | 3/8 of the threshold | 3 of 8 LSB |
| DNR converters | 8 bits by default, 0–10 | Toshiba 8, NEC 10; range from the NEC levels |

The YNR comes first and is not quantized, since it is analog. The colour differences already carry the receiver's saturation here, so the DNR levels for them are scaled by it.

Measured through the whole tape model (default parameters, flat grey, 60 fields, standard deviation in 8-bit output codes):

| Setting | Y | R−Y | B−Y |
| --- | --- | --- | --- |
| off | 3.97 | 5.04 | 8.92 |
| YNR 0.55 | 2.94 | 5.04 | 8.91 |
| YNR 1 | 2.29 | 5.04 | 8.91 |
| DNR 0.5 | 2.87 | 3.68 | 6.45 |
| DNR 1 | 2.30 | 3.13 | 5.55 |
| both 1 | 1.05 | 3.13 | 5.54 |

## Not modelled

- The recording side of the HQ YNR, which raises small vertical detail to make up for the playback loss. Playback YNR alone therefore softens faint vertical detail.
- Toshiba's low-pass in the luma noise path (cutoff not published), its separate motion detector, and NEC's stop on non-standard sync.
- Post-tape RF noise is added before this block, so NR reduces it too.

## References

- JVC, *Video Technical Guide VTG82063*, [Section 3 — Video Circuit](https://decode-orc.github.io/analogue-video-specifications/vhs/JVC-Video-Technical-Guide-VTG82063/section-3/), 3.4.2, 3.4.3 and 3.6.
- NEC, *µPD64083 data sheet* S15849JJ2V0DS (Japanese), [PDF](https://www.renesas.cn/zh/document/dst/upd64083), chapters 3, 7, 8 and table 15-2.
- M. Takahashi, "Three-Dimensional Digital Noise Reduction System for Home Hi-Fi VCRs", *Toshiba Review* 50(8), 1995, [PDF](https://www.global.toshiba/content/dam/toshiba/migration/corp/techReviewAssets/tech/review/1995/08/50_08pdf/f03.pdf).
- Panasonic, *AN3501NFBP data sheet*, [PDF](https://static.chipdip.ru/lib/648/DOC049648764.pdf), p. 7.
- Sanyo, *LA7386 data sheet* No. 5472, [PDF](https://www.radioland.net.ua/data/la7386.pdf), p. 4.
