# Third-party notices

RARVS と reVHS のコードは [MIT ライセンス](LICENSE)です。ここには、取り込んだ (書き直して移植した) コードと、別の条件で配られている素材の著作権表示とライセンスをまとめています。reVHS に入っている音楽 (CC BY 4.0) の表示は [revhs/host/assets/music/SOURCES.md](revhs/host/assets/music/SOURCES.md) に、テレビのスピーカーの応答 (CC BY 4.0) の表示は [revhs/web/src/assets/SOURCES.md](revhs/web/src/assets/SOURCES.md) にあります。

## OmniScale (SameBoy)

- 出典: https://github.com/LIJI32/SameBoy (`Shaders/OmniScale.fsh`)
- 使用箇所: `crates/rarvs-osd/src/omniscale.rs`

Copyright (c) 2015-2026 Lior Halphon

## MMPX

- 出典: https://casual-effects.com/research/McGuire2021PixelArt/
- 使用箇所: `crates/rarvs-osd/src/mmpx.rs`

Copyright 2020 Morgan McGuire & Mara Gagiu

## Lua

- 出典: https://www.lua.org/ (Lua 5.4。`mlua` の `vendored` で組み込む)
- 使用箇所: `crates/rarvs-osd/src/script.rs` (OSD のスクリプト)

Copyright (c) 1994-2025 Lua.org, PUC-Rio.

## crt-beans

- 出典: https://github.com/libretro/slang-shaders (`crt/shaders/crt-beans`)
- 使用箇所: `revhs/web/src/crt.ts` (reVHS のテレビの管面)

Copyright (c) 2024 Andrew Duffey

## lcd3x

- 出典: https://github.com/libretro/slang-shaders (`handheld/shaders/lcd3x.slang`)
- 使用箇所: `revhs/web/src/lcd.ts` (reVHS の液晶テレビ)

Author: Gigaherz
License: Public domain

## Mediabunny

- 出典: https://github.com/Vanilagy/mediabunny (npm の `mediabunny`。改変なし)
- 使用箇所: `src/web/export.worker.ts` (Web 版の動画の書き出し)
- ライセンス: [Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/)。ソースコードは出典から入手できる

Copyright (c) 2026-present, Vanilagy and contributors

## GT7 Tone Mapping

- 出典: https://blog.selfshadow.com/publications/s2025-shading-course/ (`gt7_tone_mapping.cpp`)
- 使用箇所: `revhs/web/src/tone.ts` (reVHS のトーンマッピング)

Copyright (c) 2025 Polyphony Digital Inc.

## Conner's Impulse Response Library

- 出典: https://github.com/itsmusician/IR-Library (`Old Home Living Room.wav`)
- 使用箇所: `revhs/web/src/assets/room-ir.wav` (reVHS の部屋の響き)

Copyright (c) 2022 Conner

## Oscilloscope

- 出典: https://github.com/kritzikratzi/Oscilloscope (`bin/data/shaders/osci.frag`、`src/OsciMesh.cpp`)
- 使用箇所: `src/lib/crtBeam.ts` (オシロスコープのビーム)

Copyright (c) 2017 hansi raber

## woscope

- 出典: https://github.com/m1el/woscope
- 使用箇所: `src/lib/crtBeam.ts` (オシロスコープのビーム)

Copyright (c) 2015 Igor Null <m1el.2027@gmail.com>, Chad von Nau <chad@vonnau.com>

## three.js

- 出典: https://github.com/mrdoob/three.js
- 使用箇所: reVHS の画面

Copyright © 2010-2026 three.js authors

## MIT (Expat) License

ここまでのどれにも、次の条件が適用されます。

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## ymfm、ymfm-sys (BSD 3-Clause License)

- 出典: https://github.com/aaronsgiles/ymfm、https://crates.io/crates/ymfm-sys
- 使用箇所: `crates/rarvs-teletuner` (文字放送の付加音を鳴らす YM2413)。変更なし

Copyright (c) 2021, Aaron Giles (ymfm)
Copyright (c) 2026, h1romas4 (ymfm-sys)
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## MIT 以外のライセンスのもの

次のものには、RARVS の MIT ライセンスは適用されません。それぞれの条件に従ってください。

| もの | 使用箇所 | ライセンス |
| --- | --- | --- |
| [FFmpeg](https://ffmpeg.org/) (`ffmpeg`、`ffprobe`) | RARVS の Windows 版と Linux 版、reVHS の Windows 版の zip に、別の実行ファイルとして同梱 | [LGPL 3.0 以降](https://www.gnu.org/licenses/lgpl-3.0.html)。[BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds) の `lgpl` 版を、変更せずに使っている。版は [`7deb6639f9`](https://github.com/FFmpeg/FFmpeg/commit/7deb6639f9) ([autobuild-2026-11-30-12-45](https://github.com/BtbN/FFmpeg-Builds/releases/tag/autobuild-2026-11-30-12-45))。ソースは FFmpeg と FFmpeg-Builds のリポジトリにある。RARVS は設定で、reVHS は環境変数 `REVHS_FFMPEG` かファイルの差し替えで、別の ffmpeg に替えられる |
| [Microsoft Edge WebView2 ランタイム](https://developer.microsoft.com/microsoft-edge/webview2/)の導入プログラム (`MicrosoftEdgeWebview2Setup.exe`) | reVHS の Windows 版の zip に、変更せずに同梱 | Microsoft のソフトウェア。Copyright (c) Microsoft Corporation |
| [librashader](https://github.com/SnowflakePowered/librashader) | RARVS の CRT シェーダー | [MPL 2.0](https://www.mozilla.org/MPL/2.0/) (MPL 2.0 と GPL 3.0 のうち MPL 2.0 を選択)。変更なし |
| [persy](https://gitlab.com/persy/persy)、[smartstring](https://github.com/bodil/smartstring)、[cssparser](https://github.com/servo/rust-cssparser)、[selectors](https://github.com/servo/stylo)、[dtoa-short](https://github.com/upsuper/dtoa-short)、[option-ext](https://github.com/soc/option-ext) | 依存ライブラリ | [MPL 2.0](https://www.mozilla.org/MPL/2.0/)。変更なし |
| [Material Icons](https://fonts.google.com/icons) (Google) | `src/lib/Icon.svelte` | [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0) |
| [DSEG](https://github.com/keshikan/DSEG) | reVHS の表示管の数字 | [SIL OFL 1.1](https://openfontlicense.org/)。Copyright (c) 2020, keshikan (https://www.keshikan.net), with Reserved Font Name "DSEG" |
| [Covered By Your Grace](https://fonts.google.com/specimen/Covered+By+Your+Grace) | reVHS の英語の手書き文字 | [SIL OFL 1.1](https://openfontlicense.org/)。Copyright (c) 2010, Kimberly Geswein (kimberlygeswein.com) |
| [851手書き雑フォント](https://pm85122.onamae.jp/851fontpage.html) (8:51:22 pm) を改造したもの | reVHS の日本語の手書き文字 | [独自の規約](https://pm85122.onamae.jp/851fontTerm.html)。改造、再配布、商用利用は自由。単品での販売は不可 |
| jiskan16 | 文字放送の漢字、OSD の書体、reVHS の壁の箱の液晶、RARVS OSD のかなと漢字のもと | [crates/rarvs-jtes/fonts/README.md](crates/rarvs-jtes/fonts/README.md) を参照 |
| jiskan24、8x16rk・12x24rk (Copyright 1989 by Sony Corp.) | OSD の書体、reVHS の壁の箱の液晶 (8x16rk) | [crates/rarvs-osd/fonts/README.md](crates/rarvs-osd/fonts/README.md) を参照 |
| RARVS OSD Modern ([Liberation Mono](https://github.com/liberationfonts/liberation-fonts) と [Noto Sans JP](https://fonts.google.com/noto/specimen/Noto+Sans+JP) を合成したもの) | OSD、字幕、文字放送の書体 | [SIL OFL 1.1](crates/rarvs-osd/fonts/modern/OFL.txt)。Copyright (c) 2010 Google Corporation with Reserved Font Arimo, Tinos and Cousine. Copyright (c) 2012 Red Hat, Inc. with Reserved Font Name Liberation. (c) 2014-2021 Adobe, with Reserved Font Name 'Source' |
| 音楽 6 曲、テレビのスピーカーの応答 | reVHS | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)。作者と変更点は冒頭の 2 つのファイルを参照 |
| 8088 MPH のタイトル画面 (Desire/CRTC/Hornet) | 紹介サイト | 権利は作者にある。RARVS の出力例としての引用 |

デッキの動作音、テレビの電源の音、テクスチャは CC0 1.0 です ([デッキの動作音](crates/rarvs-decksound/assets/SOURCES.md)、[reVHS の素材](revhs/web/src/assets/SOURCES.md))。
