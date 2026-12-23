# 素材の出典

どちらも CC0 1.0。Freesound から 2026-12-23 に取得した。

| 出典 | 作者 | 元のファイル |
|---|---|---|
| [VCR Panasonic DMR-EZ37VK foley](https://freesound.org/people/tullisdr/sounds/676888/) | tullisdr | `676888__tullisdr__vcr-panasonic-dmr-ez37vk-foley.wav` |
| [S-VHS VTR tape insert & eject](https://freesound.org/people/LukaCafuka/sounds/845461/) | LukaCafuka | `845461__lukacafuka__s-vhs-vtr-tape-insert-eject.wav` |

| ファイル | 出典 | 区間 [秒] | 音量 |
|---|---|---|---|
| `drum.wav` | 845461 | 6.90〜14.10 | 実効値 −26 dBFS |
| `play.wav` | 676888 | 56.00〜77.50 | 実効値 −26 dBFS |
| `search.wav` | 676888 | 118.50〜132.80 | 実効値 −26 dBFS |
| `cassette_insert.wav` | 845461 | 0.00〜0.47、0.62〜1.70 | 共通 |
| `tape_load.wav` | 845461 | 2.88〜3.64、5.52〜6.32 | 共通 |
| `tape_unload.wav` | 845461 | 15.18〜15.70、16.42〜16.96 | 共通 |
| `cassette_eject.wav` | 845461 | 21.36〜22.52、23.48〜23.86 | 共通 |
| `mode_clunk_1.wav` | 845461 | 14.24〜14.60 | 共通 |
| `mode_clunk_2.wav` | 845461 | 6.07〜6.45 | 共通 |
| `mode_clunk_3.wav` | 845461 | 15.20〜15.50 | 共通 |

共通の加工: モノラル化、48 kHz への変換、60 Hz の高域通過 (2 次、往復)、音量の調整、16 bit 化。
単発は 60 ms 重ねてつなぎ、−45 dBFS を超える分を 2.5:1 に圧縮してから、共通の音量 (最大のピークが −3 dBFS) を掛けた。
頭 3 ms と終わり 80 ms はフェードした。雑音除去はしていない。
