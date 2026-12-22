# VCR playback luma EQ

`tape.luma_eq` is a 4-band parametric EQ applied to the recovered luma after de-emphasis and `tape.sharpness_db`. Each band is a peaking, low-shelf or high-shelf biquad. It is off by default, and off means the output is unchanged. The scalar, SIMD, FM-model and GPU paths all apply it.

## What the circuits do

The Philips TDA9725 (VHS Y/C processor, 1996 datasheet) has two places that shape playback luma: an external series LCR "peaking" network at the main de-emphasis output (pin 9), and a PICTURE control stage after the noise canceller. Typical picture-control response, relative to 100 kHz (page 18):

| Setting | 0.5 MHz | 2 MHz |
| --- | --- | --- |
| Sharp | +0.5 dB | +4.7 dB |
| Centre | not listed | 0 dB |
| Soft | -1.3 dB | -5.8 dB |

The datasheet does not give the component values of the peaking network.

## The "輪郭強調の強いデッキ" preset

One peaking band: 1.5 MHz, +4 dB, Q 0.7. It was chosen from six candidates by dubbing the same picture repeatedly in the simulator and comparing band energy with a video of a real VHS deck re-recording its own output (generations 2, 3, 4, 6, 8 and 10; 0.1-2 MHz).

| Setting | RMS difference from the real tape |
| --- | --- |
| Default (EQ off) | 10.5 dB |
| Preset | 1.3 dB |

Limits: this is one deck and one video. Generation numbers were inferred from steps in the picture. The video had also been captured and compressed. The darkening and colour loss seen in later generations is not reproduced.

## References

- Philips Semiconductors, *TDA9725 Y/C automatic adjustment processor (VHS standard)*, 14 October 1996, pages 3, 18 and 20.
- Japhy Riddle, [multi-generation VHS dubbing video](https://www.youtube.com/watch?v=nqy_hYDI0As).
- JVC, [HR-S5000U service manual and schematics](https://archive.org/details/hr-s5000u-service-manual).
