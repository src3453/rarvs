# RARVS (Roughly Accurate Retro Video Simulator)

[日本語](README.md) | English

A tool that simulates magnetic tape (VHS) recording and playback to degrade video.
It is a rewrite of the old Python version (`obsolete/vhs_next.py`) in Rust + Tauri.

Projects such as NTSC-CRT mainly handle NTSC encoding/decoding and CRT display.
This project focuses on physically modeling the **magnetic tape recording and playback path** that sits between them.

## Layout

```
crates/rarvs-core          Shared DSP, SIMD, deterministic RNG, image buffers
crates/rarvs-magnetic-core Magnetic media models (tanh / Jiles–Atherton)
crates/rarvs-fm-core       FM recording, channel, demodulation, head loss (tape and disc)
crates/rarvs-tape          Dropouts, compensation, tracking, deck transport
crates/rarvs-composite     NTSC/PAL composite encoding, reception, GPU (parent of ntsc / pal)
crates/rarvs-signalfile    Detecting and decoding captured signal files (composite / RF / TBC)
crates/rarvs-osd           OSD (text, dot art, meters), independent of the video system
crates/rarvs-ntsc          NTSC/PAL tape path and pipeline (the composite itself lives in rarvs-composite)
crates/rarvs-pal           PAL GPU shader helpers (CPU color processing lives in rarvs-composite)
crates/rarvs-fx            RF / TBC / capture / deinterlacing / audio effects
crates/rarvs-cc            EIA/CEA-608 caption encoding, reception and display
crates/rarvs-jtes          JTES teletext data, codes and waveforms
crates/rarvs-tubecam       Camera-tube camera CPU/GPU paths
crates/rarvs-dv            DV / Digital8 25 Mbps recording and playback model
crates/rarvs-betacam       Betacam / Betacam SP (separate luma and chroma tracks, CTDM)
crates/rarvs-typec         1-inch VTR (Type C, direct composite FM recording)
crates/rarvs-mpeg1         MPEG-1 video encoder and decoder (used by Video CD / DVD-Video)
crates/rarvs-mpeg2         MPEG-2 video encoder and decoder (used by DVD-Video)
crates/rarvs-dvdvideo      DVD-Video recording/playback and player connections
crates/rarvs-vcd           Video CD 2.0 (MPEG-1 System, CD-ROM XA sectors, disc errors)
crates/rarvs-ld            LaserDisc (CAV/CLV, video FM, VBI, disc defects)
crates/rarvs-ced           RCA SelectaVision CED (groove and stylus, capacitive pickup, player)
crates/rarvs-muse          MUSE CPU/GPU paths (ITU-R BO.786, Slang → wgpu)
crates/rarvs-wvhs          W-VHS HD mode (depends on rarvs-core / magnetic-core / tape)
crates/rarvs-hdr           HDR video (PQ / HLG) to scene-linear conversion
crates/rarvs-livein        Window, NDI and Spout capture, and NDI / Spout sending
crates/rarvs-decksound     VHS deck mechanism sounds
crates/rarvs-ffi           C ABI for render hosts
crates/rarvs-ofx           OpenFX plug-in
crates/rarvs-mobile        Signal processing for the mobile app (JNI)
src-tauri                  Tauri backend (input, processing thread, recording; package name rarvs-gui)
src                        Svelte frontend (preview and parameter UI)
integrations               Blender add-on, Unity URP/HDRP package, OpenFX bundling
mobile                     Android camera app
revhs                      reVHS, a VCR simulator
recamcorder                reCamcorder, which makes a game look filmed with a camcorder
site                       Project page (GitHub Pages)
obsolete/vhs_next.py       Old implementation (for reference)
```

See [docs/crate-architecture.md](docs/crate-architecture.md) for how the crates are split and depend on each other.

### Related apps

Three apps use the same signal processing. Their READMEs are in Japanese.

| | Contents |
| --- | --- |
| [reVHS](revhs/README.md) | A VCR simulator: pick a tape from the shelf in a room, put it in the deck and watch it on a CRT |
| [reCamcorder](recamcorder/README.md) | Makes a game look filmed with a camcorder. A Garry's Mod add-on, plus a C ABI for other games |
| [rarvs camera](mobile/README.md) | An Android app that applies the VHS effect to the camera and to videos on the device |

### Signal flow

```
RGB image ─ input ───▶ picture adjustment → camera-tube camera                 *optional
          ─ encoder ─▶ composite signal (4fsc, 910 samples/line for NTSC, IRE)
          ─ rf ──────▶ broadcast reception (RF before recording)              *optional
          ─ tape ────▶ record/playback path → media defects → transport (time-base error)  *repeated for each dub
          ─ tbc ─────▶ TBC (detects sync and corrects the time base)           *optional
          ─ rf ──────▶ RF connection (snow, ghosts, beat interference)         *optional
                       (rf.placement: after_tape / before_tape / both)
          ─ cable ───▶ AV cable noise (analog connections)                     *optional
          ─ decoder ─▶ receiver (horizontal AFC, Y/C separation, burst synchronous detection) ─▶ RGBA
          ─ capture ─▶ ADC → chroma subsampling → compression (MPEG-2 / MJPEG / H.264 / VP9 / AV1 style)  *optional ─▶ RGBA

Audio (on export / video file playback) ─ audio ─▶ tape audio track → player / capture device ─▶ AAC
```

- The VHS/NTSC path processes one input frame as one field (59.94 Hz for NTSC, 50 Hz for PAL) and outputs 754×480 for NTSC or 922×576 for PAL (displayed at 4:3). MUSE/W-VHS use 1122×1032 at 16:9; DV is processed per frame.
- All signals are handled as one-dimensional composite signals. Dot crawl and cross-color are not per-pixel effects; they emerge from the decoder's Y/C separation.
- Time-base error shifts the whole line, including sync and burst. Correction is left to the receiver's AFC and burst phase lock, so slow variations are absorbed and fast ones remain.

### OSD (on-screen display)

Combines text, level meter and dot-art elements (`crates/rarvs-osd/src/scene.rs`). "Edit OSD…" in the app edits them on top of the live picture.

- Elements can be split into pages that switch with play, stop, rewind and so on, with recording, with the time in the video, or by hand. Lua covers switching that the conditions cannot express.
  Pages also make name supers, crawls, clocks and subtitles, and "Programs" has samples ([details, in Japanese](docs/osd-pages.md))
- Each element chooses where it is added: before tape (recorded, so it degrades with the tape) / after tape (deck output) / before capture / last (not degraded)
- Tape remaining and battery are simulated. Level meters follow the processed audio, or a simulation when the input has no sound
- Corner smoothing: SAA5050, EPX (Scale2x / 3x), MMPX, OmniScale. Licenses of the ported code are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)
- It also appears on the MUSE / W-VHS / DVD-Video / LaserDisc / CED / Video CD routes. "Before tape" is burned into the picture before encoding, and the others are overlaid on the decoded picture. The timecode display (`timecode`) is only for the NTSC / PAL tape route

### Tape model (`crates/rarvs-fm-core/`, `crates/rarvs-tape/` and `crates/rarvs-ntsc/src/tape/`)

| Path | Current model |
| --- | --- |
| Luma (FM) | Y/C separation → bandwidth limit → emphasis → white clip → FM recording (magnetic media: see below) → playback bandwidth/noise → demodulation ([selectable method](docs/fm-demodulators.md) in the model that computes the FM signal; in Japanese) → de-emphasis → playback peaking → parametric EQ (4 bands) |
| Chroma (color-under) | Processed equivalently as a complex envelope: narrowbanding → magnetic saturation → AM/phase noise → Y/C delay |
| Magnetic media | tanh / linear / Jiles–Atherton (hysteresis). Jiles–Atherton has coefficients for each tape type; the FM luma RF is initialized per line and computed at 4×, 8× or 16× (table lookup or RK4), while chroma and linear audio use precomputed curves |
| Media | Dropouts (with/without DOC), scratches (short streaks that stay at the same height), creases (streaming band noise), head clogs (brief snow) |
| Transport | Jitter, wow/flutter, skew, head switching, tracking error (noise bar), vertical jitter |

### Playback and viewing-environment model

This stage goes beyond NTSC fidelity to model what it actually looks and sounds like when played back and captured.

| Stage | Model |
| --- | --- |
| RF connection (`rf.rs`) | Kept as composite: tuner-bandwidth white noise (also on sync), reflection ghosts, beat interference, 920 kHz beat with the sound carrier |
| AV cable (`rarvs-composite/src/cable.rs`) | Added per wire of the composite / S-Video / component cable: white noise, mains hum from a ground loop (common to all wires, except C on S-Video), interference and impulse noise. The receiver connection (`output.connection`) can also be chosen without a tape |
| Capture (`capture/`) | BT.601 conversion and level mismatches (raised/crushed black), ADC bits, 4:2:0 / 4:1:1 / 4:2:2 subsampling (color bleed on interlaced material), compression (MPEG-2: 8×8 DCT + quantization matrices; Motion JPEG: every picture on its own; H.264 / VP9 / AV1: variable blocks, directional prediction, quarter-pixel motion, 4- to 64-point transforms and in-loop filters; no bitstream is produced), motion-compensated P frames (closed loop), GOP, rate control driven by bit estimation (noise consumes bits and quality breathes), dropped frames |
| Audio (`audio.rs`) | Linear: stereo (separate left/right tracks), band-limited, head bump, magnetic saturation, warmth saturation (even and odd harmonics), wow/flutter (modulated delay line), hiss with selectable white/pink/brown spectrum whose level slowly drifts, inter-track crosstalk, dropouts. Hi-Fi FM: pre-emphasis → 2:1 compander (compress) → deviation-limit soft clip → **actual 1.3/1.7 MHz (NTSC) and 1.4/1.8 MHz (PAL) FM carriers** → carrier loss / RF noise → **I/Q mixing and phase-difference demodulation** (RF noise level adjustable) → compander (expand) → de-emphasis. 59.94 Hz head-switch buzz (worse with tracking error). Peripherals: mains hum, AGC pumping, ADC sample rate/bits, AAC bitrate. **Defects shared with the video** (`video_sync`): video and audio sit on the same tape, so the video's tracking error, creases, dropouts, wow and head switching hit the audio at the same moments (`rarvs-tape/src/defects.rs`; Hi-Fi loses carrier as the noise bar passes, linear goes dull on creases and dropouts; head clogging and tracking only affect the rotating heads, so not the linear track) |

The receiver's sync separator integrates and then slices like a real set, so horizontal sync is maintained even with some snow.

### DV (MiniDV / Digital8)

Selecting DV / Digital8 as the tape format uses a simplified DV recording/playback model in `crates/rarvs-dv` instead of the analog tape path.
It handles YCbCr sampling assuming 25 Mbps, DCT and quantization, a fixed bit budget per segment, data errors, ECC and concealment.
Segments with errors are actually packed with the standard's variable-length codes, corrupted and decoded again. It does not generate a DV file stream, and 2-4-8 DCT and block classification are approximations.
Disabling the composite path gives digital output; enabling it passes through the deck's analog output path.

### Betacam / Betacam SP

A broadcast system that FM-records luma and color difference on two separate tracks. `crates/rarvs-betacam` computes the 2:1 time compression and
time-division multiplexing of R-Y / B-Y (CTDM), per-track FM, dropouts and timing errors, the built-in TBC, and the expansion on playback.
Defaults are fitted to the frequency response and S/N in EBU I18-1992. Sources and assumptions are in [docs/betacam.md](docs/betacam.md) (Japanese).

### U-matic / 1-inch (Type C)

U-matic (standard and SP) is the professional 3/4-inch format. It is color-under like VHS, so it uses the same tape model with its own carriers,
head speed and noise ([docs/umatic.md](docs/umatic.md), Japanese). 1-inch Type C is the broadcast editing format: `crates/rarvs-typec` FM-records the composite
signal, subcarrier included, and computes the TBC with velocity compensation, dropout compensation that keeps the subcarrier phase, and the lines of the
vertical interval the video head cannot record ([docs/type-c.md](docs/type-c.md), Japanese).

### DVD-Video

`crates/rarvs-dvdvideo` treats DVD-Video as an **actual MPEG-2 elementary stream**.
It includes I/P/B frames, 4:2:0, 720×480 / 720×576, quantization matrices, motion compensation, GOP and rate control;
the emitted `.m2v` can be decoded directly by ffmpeg. Disc scratches and read errors are applied to the bitstream,
and the decoder resynchronizes slices and conceals per macroblock.

The video codec can also be MPEG-1 (352×240 / 352×288).

The player output is selected with `DvdOutput`. `Direct` (HDMI) takes decoded YCbCr through the DAC and chroma upsampling
and returns it as-is. `Composite` / `SVideo` / `Component` pass the player's RGB output through `rarvs-composite`'s
composite encoding and receiver, so dot crawl, cross-color and Y/C separation differences appear directly.
The connection path keeps per-field state (horizontal AFC, burst PLL, Y/C separation).
Enabling "DVD-Video" in the GUI routes the currently open input (test pattern, image, video) through this path,
and the player output can be composite / S-Video / component / direct. Recording and export use the same path.
Rate control can use a fixed Q instead of a target bitrate. This is a non-standard mode that specifies the quantizer
directly and applies to both MPEG-1 and MPEG-2.
The disc aspect can be 4:3 or 16:9 (anamorphic). To reproduce letterboxing of a 16:9 disc on a 4:3 TV,
set the output's Final screen aspect to 4:3 and Conversion to Keep aspect.
It encodes an I/P/B video ES including B frames and field motion compensation, with code-order reordering. VOB/IFO navigation and audio are not implemented (video ES and connection path only).
Per-field processing time depends heavily on CPU parallelism. With 16 threads, Direct is about 5 ms / Composite about 9 ms;
with one thread it takes 20–30 ms. There is also a path that does heavy per-pixel work (RGB→YUV, player output, P-frame motion search)
on the GPU, switched with `dvd.gpu`. B-frame and field-prediction searches lose out to readback,
so they are left to CPU row parallelism. GPU results are read back to the CPU, so on a strong CPU the GPU version is slightly slower,
but on few-thread systems it is 2–3× faster (RX 7600 + 1 thread: Direct 19.5 → 6.3 ms, Composite 28.4 → 16.1 ms).
Motion search is already row-parallelized. Rate control is single-pass: a bit overshoot is fed into the next
anchor's q instead of re-encoding the picture (which made frame time jump by content). Parallelizing the
whole macroblock analysis remains future work.

### LaserDisc (LD)

`crates/rarvs-ld` runs LaserDisc (LaserVision) from CAV/CLV disc mechanics to the receiver. It covers continuous playback of the program area:
rotation, radius and linear velocity select the read position; NTSC 8.1 MHz / PAL 7.1 MHz video FM, pre-emphasis, 24-bit biphase codes,
and the NTSC 40-bit FM code plus white flag are generated as real waveforms. Disc rot, dust and scratches are generated at fixed disc
coordinates; chord length and linear velocity determine dropout duration, which then passes through DOC, TBE and TBC to the receiver.
Audio (AFM/CX/EFM) is not generated, and the audio mode only appears in the status code. Values follow IEC 60857:1986 + Amd 2,
IEC 60856:1986 + Amd 2 and Kanamaru, "Laser Disc Standards" (J. ITE 45-12); no GPL ld-decode / videosynth code is used.
Enabling "LaserDisc (LD)" in the GUI routes the currently open input through this path.

### CED (SelectaVision)

`crates/rarvs-ced` is a physical model of RCA SelectaVision, the capacitance video disc read by a stylus riding in a groove.
It plays from the outside in at 450 rpm (375 rpm for PAL), eight fields per revolution, and computes the 1.53 MHz buried subcarrier,
the 4.3–6.3 MHz FM carrier, the 85 nm relief, stylus contact and bounce, high-frequency loss set by gap and wavelength, the arm stretcher,
substitution with the previous line, the comb filter and the color conversion. Dust and scratches sit at fixed places on the disc,
so a defect that spans several grooves returns every four frames. Groove skips are detected and corrected from the DAXI field numbers. Audio is not generated.
Sources, assumed values and measurements are in [docs/ced.md](docs/ced.md) (Japanese).

### Video CD

`crates/rarvs-vcd` treats Video CD 2.0 as an actual MPEG-1 stream (352×240 / 352×288, 1,152 kbps by default).
It is multiplexed into MPEG-1 System packs, placed in CD-ROM XA sectors, damaged by scratches and read errors, and decoded.
Enable it with "Video CD (VCD 2.0)" in the GUI. Disc audio is not encoded.

### Camera-tube camera, captions, teletext

The input camera can apply models for camera-tube lag, burn-in, flare and so on. VBI supports EIA-608 closed captions, PAL WST / NTSC NABTS teletext, and Japan's JTES transmission/reception model.
Captions and teletext are affected by the analog path's bandwidth and noise, so they may become unreadable after passing through tape.

### Vertical sync and receiver oscillators

`Field` holds the whole raster: active video plus equalizing pulses, serrated vertical sync and VBI.
In "signal impairments", vertical sync attenuation and noise apply to the broad pulses themselves. When the receiver's vertical sync separator
(an integrator) misses sync, the vertical oscillator free-runs and the picture rolls. Frequency offset, drift, wow, flutter and jitter
can be set separately for the receiver's color subcarrier, horizontal and vertical oscillators.

### Screen aspect (4:3 / 16:9)

Every path's final picture can be converted to 4:3 or 16:9 with the output's Final screen aspect.
Stretch (anamorphic) widens a 4:3 picture like a 4:3 source on a 16:9 TV; Keep aspect preserves the shape
and fills the remainder with bars (letterbox for 16:9 on 4:3, pillarbox for 4:3 on 16:9).
Crop keeps the shape, fills the screen and discards the overflow (sides for 16:9 to 4:3, top and bottom for 4:3 to 16:9).
Bars can be any color, or the same picture enlarged and blurred, with adjustable blur, brightness, saturation, hue and color temperature.
The reverse (16:9 to 4:3) uses the same setting. For a 16:9 DVD, set the disc aspect to 16:9 so the
conversion input is 16:9. Preview, recording and export share the conversion, and export passes the
resulting aspect to ffmpeg's `aspect`.

### Deinterlacing

The output settings offer Weave, Bob, Single field (shows only the chosen even or odd field: half vertical resolution, about 30fps), Blending, Motion-adaptive Blending, Yadif (Yadifmod2) and QTGMC.
The GUI's "Output (deinterlacing)" section has method-specific controls: Weave/Bob/Blending adjust previous-field weight and adjacent-line interpolation; motion-adaptive methods adjust motion threshold, edge search and temporal blending; the QTGMC-style implementation adjusts block size, search radius, temporal blending and sharpness.
QTGMC is a **simplified, incomplete version**. It is currently a prototype combining block-level motion compensation and edge-directed interpolation;
the full QTGMC pipeline, high-precision multi-stage motion estimation, temporal denoising and source matching are not implemented.
It does not guarantee image quality or behavior equivalent to standard QTGMC.

### MUSE (HDTV)

Enabling "MUSE (HDTV)" in the GUI uses `crates/rarvs-muse`'s
MUSE encode → channel (bandwidth limit, white noise, gain error) → decode instead of the VHS / NTSC path. A Slang GPU path can be selected, falling back to the CPU path when unavailable. The input is fitted to the 1122×1032 (16:9) processing grid
and handled at 30 frames/s. The CPU path is heavy, so the preview processes on a separate thread
and drops intermediate frames. GPU path speed depends on the GPU and settings. Export processes every frame; choosing `.u16` as the export target
writes the MUSE signal in museld's `muse-16` format. CRT shaders and scopes are not used while MUSE or W-VHS is active.

### W-VHS (HDTV VTR)

Enabling "W-VHS (HDTV VTR)" in the GUI runs `crates/rarvs-wvhs`'s W-VHS HD mode (splitting HDTV
into two channels by odd/even field lines, converting to TCI signals and FM-recording on two tracks) through record → tape → playback.
It handles transport (wow, jitter, inter-track skew), per-track TBC / CAL / dropout compensation, head clogs
(if one track is unreadable, vertical resolution halves and either Pb or Pr disappears) and temporal emphasis.
The vertical-blanking DATA line (128-bit NRZ) can optionally be shown as a single row at the top of the picture.
With MUSE also enabled, the MUSE received picture is recorded on W-VHS. About 15 ms per frame on the CPU (16 threads, through the 1122×1032 RGBA output). See [docs/wvhs-implementation-plan.md](docs/wvhs-implementation-plan.md) for details.

### CRT shader

"CRT (shader)" applies a RetroArch slang shader preset (`.slangp`) to the final output.
No shaders are bundled. The preview is drawn at the screen's pixel size; recordings and exports use the height set in the same section.
It does not apply to the MUSE / W-VHS routes.

### Signal views

The panels below the preview show the signal being processed.

| Panel | Contents |
| --- | --- |
| Scopes | Waveform monitor and vectorscope |
| Oscilloscope | Composite, Y, C, Pb and Pr waveforms for a chosen line |
| Audio scope | Waveform of the processed audio |
| Raw signal | The composite signal as a black-and-white picture without decoding, including sync and blanking |
| Performance / Debug | Processing time per stage over time / logs from ffmpeg and others |

## Running

### In the browser

https://src3453.github.io/rarvs/app/ runs without installing anything. It is slow. Inputs are the test patterns, a camera and video files, and videos can be exported to MP4 with sound (supported formats depend on the browser).
Preview sound, still images and signal files, recording, fast-forward and rewind, window/NDI/Spout capture, CRT shaders and Lua scripts are not available.

To run it locally, use `npm run wasm` and then `npm run dev:web` (http://127.0.0.1:1420/rarvs/app/).
This needs `rustup target add wasm32-unknown-unknown` and the wasm-bindgen CLI (`npm run wasm` prints how to install it).
The code is in [crates/rarvs-web](crates/rarvs-web) (engine) and [src/web](src/web) (glue to the UI). Pushing to master publishes it through [pages.yml](.github/workflows/pages.yml).

### Prebuilt app

Automated builds from master are in the [nightly release](https://github.com/src3453/rarvs/releases/tag/nightly)
(Windows installer, Linux deb, macOS dmg, and `reVHS_windows_x64.zip`, reVHS for Windows).

### From source

Requirements: Rust and Node.js. For the packages needed on Linux, see the list in [release.yml](.github/workflows/release.yml).

```powershell
npm install
npm run tauri dev
```

Use `npm run tauri build` to build the installers.

### ffmpeg

ffmpeg reads cameras and videos, and writes recordings and exports. On Windows and Linux, the build downloads an LGPL build and bundles it with the app.
It is not bundled on macOS, so install it with Homebrew or similar and put it on PATH.
To use another ffmpeg, choose it in Settings or set the `VHS_FFMPEG` environment variable (the setting takes priority).

### Input and playback

Inputs are test patterns, cameras (DirectShow on Windows, AVFoundation on macOS; OBS virtual camera works too), windows (Windows / macOS), NDI, Spout, videos and still images.
macOS (12.3 or later) needs the Camera and Screen Recording permissions under System Settings > Privacy & Security (restart the app after allowing screen recording). Windows are captured with their title bar.
The audio of the captured window's app is available only on Windows (Windows 10 2004 or later).
Camera, video and window inputs can use the "Video Input (Camera / File)" scaling: stretch, keep aspect ratio (with bars), crop to fill the screen, or original size (keep pixels). The bar color or blur is set there too, separately from the final screen bars, and also applies around still images; these bars go through the tape and receiver. Changing it reopens the open input (a video resumes from its current position).
Opening a video file runs its picture through the tape chain and its audio through the tape audio track (linear/Hi-Fi, hiss, wow/flutter, ...), played on the default output device; while recording, that audio is recorded with the picture.
Video files have a seek bar below the screen and play / pause / restart buttons (playback stops at the end). When the picture goes through a VHS tape, pause becomes a tape still and fast forward / rewind with picture are available (Shift+→ / Shift+←; [details and sources](docs/vcr-trick-play.md), in Japanese). Space also toggles play/pause, and parameter changes apply to the picture while paused.
With a VHS tape in the path, "Deck mechanism sounds" in the Search & Still settings plays the sounds of the deck itself (cassette insert, tape loading, drum, search) through the speakers. On by default, and playback waits for the loading sounds unless you turn that off in the same section; an optional low-pass filter keeps them out of the way of the video's audio, and recordings and exports leave the sounds out by default, with options to include them and to start exports from the tape insert ([design](docs/deck-sound-design.md), in Japanese).
Speaker volume is adjustable from the slider below the screen and in the window capture menu (it does not affect recorded or exported audio).
HDR (PQ / HLG) video files are read as scene-linear light without tone mapping. Light above white reaches the camera-tube camera as is; without the camera it is clipped at white.

### Recording and export

Recordings and offline exports (with audio) are saved as MP4. Video is AV1 (libsvtav1) by default, and audio is AAC.
H.264 (libx264) is not in the bundled LGPL ffmpeg, so it is available only when you choose a GPL build. If the chosen encoder is missing, the other one is used.
On the tape and broadcast path, exporting to `.s8` / `.u8` / `.s16` writes the composite signal as raw samples (for example, to feed a real TV with fl2k_file).
Fast forward, rewind and still are included in recordings but do not apply to exports.

### NDI / Spout

Send the processed picture to other apps ("Output"), or use other apps' video as the input ("NDI / Spout").

| | Peers | Audio | OS | Requires |
| --- | --- | --- | --- | --- |
| NDI | Devices and apps on the network | In (Windows only) and out | Windows / macOS / Linux | NDI runtime (included in [NDI Tools](https://ndi.video/tools/)) |
| Spout | Apps on the same PC (same GPU) | None | Windows | Nothing |

- The NDI runtime is not bundled. If it is not in the default location, set the environment variable `RARVS_NDI_LIB` to the full path of the library
- By default the output is converted to square pixels (NTSC 754×480 becomes 640×480). Turn off "Convert to square pixels" to send the processed pixels as they are; NDI then carries the aspect ratio
- If a sender disappears, the last picture stays until a sender with the same name returns
- NDI® is a registered trademark of Vizrt NDI AB

### Display modes

The right panel switches between Simple (a connection patch bay and a few knobs) and Detail (all parameters).
Simple is the default, and the chosen mode is kept for the next launch. The mode can also be given on the command line
(it then becomes the default for later launches too).

| Option | Mode at launch |
| --- | --- |
| `--simple` / `--mode=simple` / `--mode simple` | Simple |
| `--detail` / `--mode=detail` / `--mode detail` | Detail |
| None | The mode used last time |

```powershell
npm run tauri dev -- -- --detail
# With a built binary: target/debug/rarvs-gui.exe --detail
```

### Presets

"Preset…" in the right panel opens a list grouped by purpose and video format (defined in `src/lib/presets.ts`).

| Category | Contents |
| --- | --- |
| Found Footage & Horror | Missing students' Hi8, ghost video, cursed videotape, security camera, night vision and more |
| Home Camcorders | From 1980s vidicon and Beta to VHS-C, S-VHS-C, Hi8, Hi8 XR, MiniDV and Digital8 |
| Broadcast & Studio Cameras | Black-and-white live TV, 1970s studio, Saticon news camera, worn-out tubes |
| VHS & Beta Decks | SP and EP, rental tape, multi-generation dubs, degraded tape, S-VHS, PAL |
| TV Broadcasts | Indoor antenna, weak-signal recording, closed captions, teletext |
| Game Consoles & Computers | RF, composite, CGA / Apple II |
| Captures & Web Video | DVD recorder, PC capture, Motion JPEG USB capture, VP9 video site, reuploaded video |
| DV Tape / DVD, Video CD, LaserDisc & CED / Analog HDTV | Standard and degraded versions of each format |

Your own settings can be saved to and loaded from a JSON file with Save and Load.
Choosing a preset resets the settings to their defaults first. The CRT shader, OSD, and image and video input placement stay as they are.
Simple mode and the mobile app list only the presets that use the tape and broadcast path.

### Opening files

Besides "Open file…", you can drag and drop a video or image file onto the window (with several files, the first one opens).

#### Opening captured signals

"Open signal…" (or drag and drop) decodes and shows a signal captured from real equipment. A wizard sets the signal type and how to read it, with a preview before you open it. The type, TV system and sample rate are detected from the contents and can be changed by hand.

| Type | Files |
| --- | --- |
| Composite video | `.s8` / `.u8` / `.s16` / `.u16` / `.raw` / `.cvbs`, `.flac`. Raw files exported by RARVS work too |
| Head or pickup RF | The formats above plus `.lds` (packed 10-bit) and `.ldf`. VHS / S-VHS / Betamax / Video8 / Hi8 / LaserDisc |
| Decoded TBC | `.tbc` from ld-decode or vhs-decode (a separate `_chroma.tbc` is read as well) |

- Pause, seek, record and export all work. The signal can also be re-recorded to the analog tape format currently selected
- There is no audio demodulation or dropout compensation, and the nonlinear de-emphasis of S-VHS / Hi8 isn't supported
- FLAC is unpacked with ffmpeg

### Immersive mode

The toolbar's "Immersive" button or F11 hides the UI, shows only the video fullscreen, and lets you operate via the deck's on-screen menu.
The menu is superimposed on the playback output (composite / S-Video) like a VCR character generator,
so it receives RF, receiver and CRT shader degradation along with the video (and is recorded too). Text is drawn with the built-in 16-dot font
(`crates/rarvs-osd/fonts/rarvs_osd.txt`, half-width katakana capable). Glyphs and icons can be added with
[the bundled editor](crates/rarvs-osd/fonts/README.md).

| Key | Menu closed | Menu open |
| --- | --- | --- |
| Enter / M | Open menu | Confirm (M closes) |
| ↑ ↓ | Tracking | Select item |
| ← → | Rewind / fast forward (again to play) | Change value (Shift for 10×) |
| Esc / Backspace | Exit (Esc) | Back |
| Space | Play / pause | |
| S | Stop | |
| I | Show status/counter | |
| F11 | Exit | Exit |

Mouse: click toggles the menu, wheel selects. For ranged values, Enter restores the default.
Playback controls work while a video file is open, and are also in the menu under PLAYBACK.

For video files, the deck's state (play, pause, fast forward, rewind, stop) and a counter appear on screen.
They stay up during search and stop, and disappear after a few seconds for play and pause. Auto tracking is shown while it runs.
The blue stop screen and the tracking shift are set in the "Search & Still" section.
"Digital still" in the same section makes pause show a noise-free picture held in the deck's memory instead of rereading the tape.

Turn on Settings → "Show the deck OSD outside immersive mode" to overlay the deck state, counter, auto tracking and REC
outside immersive mode too (it is also recorded). The menu itself works only in immersive mode.

### Development

```powershell
cargo test -p rarvs-ntsc --release
cargo run -p rarvs-ntsc --release --example render -- --bench
cargo run -p rarvs-ntsc --release --example render -- input.png out.png [params.json] [fields] [pan_px]
# Sampled baseband composite (NTSC/PAL) → PNG
cargo run -p rarvs-ntsc --release --bin vhs-decode -- [--standard ntsc|pal] [--format s8|u8|s16le] [--upsample N | --sample-rate HZ] in.raw out.png
# Decode a signal generated by this repository's signal generators as a sanity check
cargo run -p rarvs-ntsc --release --example composite_raw -- --fields 8 --format s8 --upsample 2 --pattern sample.raw
cargo run -p rarvs-ntsc --release --bin vhs-decode -- --format s8 --upsample 2 sample.raw decoded.png
# Check deck menu overlay (OSD markup)
$env:VHS_MENU = '<pos=40,40><bg=black>ﾒﾆｭｰ MENU</bg>'; cargo run -p rarvs-ntsc --release --example render -- --pattern out.png
# Audio only: f32le / 48 kHz / stereo through stdin/stdout
ffmpeg -i in.mp4 -vn -ac 2 -ar 48000 -f f32le - | cargo run -p rarvs-ntsc --release --example audio -- [params.json] | ffmpeg -f f32le -ar 48000 -ac 2 -i - out.wav
```

`vhs-decode` takes a headerless PCM sample stream and saves a PNG decoded by the receiver. The default sample format is `s8`; the input rate is NTSC/PAL 4fsc × 2 (about 28.64 MS/s for NTSC, 35.47 MS/s for PAL). For other input rates, specify Hz with `--sample-rate`, and map minimum/maximum codes to IRE with `--ire-range LO:HI`. Align the start of the input to a field boundary and include at least two fields.

This CLI's input is **demodulated baseband composite**; it does not directly demodulate VHS FM-RF captures. FM-RF needs a separate RF front end. Resampling with `--sample-rate` uses linear interpolation, so for high-quality conversion between different rates, band-limit externally first.

`npm run check:i18n` finds missing English translations, immersive-mode OSD labels and engine error translations, as well as invalid preset values. If anything is missing, it lists the problems and exits with code 1.

### GPU paths and render-host integration

Composite encoding → receiver decoding (`crates/rarvs-composite`) and the camera-tube camera (`crates/rarvs-tubecam`) have GPU versions, and the Unity GPU Composite path processes them within the same frame. This Unity path does not handle tape, RF, TBC, 3D comb, playback NR, deinterlacing, capture or OSD.

The GPU version of the tape (`crates/rarvs-ntsc/src/tape/gpu.rs`) is used by the mobile app. It supports only the simple luma model with linear or tanh media; other settings are processed on the CPU.
The desktop app processes the tape and broadcast path on the CPU. MUSE and DVD-Video can use the GPU.

`rarvs-ffi` accepts scene-linear `float32 RGBA` and keeps tape state between frames. The Blender add-on writes VHS versions of renders and image sequences as PNG. The Unity package has an asynchronous readback path for URP / HDRP and displays frames after processing completes.
`crates/rarvs-ofx` is an OpenFX filter that exposes the same tape path to OFX hosts such as DaVinci Resolve. It exposes the TV standard, tape format, the four damage macros, a seed, and an input-transfer switch; every parameter can be overridden with the `Params` JSON field. Seeks and skipped ranges restart the tape, and repeated renders of one frame are cached. See [integrations/openfx/README.md](integrations/openfx/README.md) for the build and installation.
See [docs/render-hosts.md](docs/render-hosts.md) and [integrations/unity/README.md](integrations/unity/README.md) for setup and limitations.

## Future work

Standard-QTGMC-equivalent deinterlacing, DV bitstream compatibility, DVD-Video VOB/IFO, disc audio, and adding the FM luma model, RF and so on to the GPU paths are unimplemented or outside the simplified model. See each section and [docs](docs/) for implementation constraints.

## License

The code is under the [MIT License](LICENSE). The bundled ffmpeg, the music, some fonts and a few other items have their own terms, listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

The icon was made by [UltraRaid_](https://github.com/UltraRaid), who also provided the sound of the deck lid opening and closing in reVHS.