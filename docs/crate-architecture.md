# RARVS crate architecture

## Goals

- Keep crate names product- and format-oriented under the `rarvs-*` prefix.
- Keep a format's CPU reference path, GPU path, shader sources, and GPU parity checks together.
- Keep the GUI as an orchestrator. Signal and media crates must not depend on Tauri or UI types.
- Share physical tape and magnetic-media models without making W-VHS depend on VHS-specific implementation details.
- Keep the composite signal and its codec in one base crate that the format-specific crates build on.

## Target crates

| Crate | Responsibility | Status |
| --- | --- | --- |
| `rarvs-core` | Shared filters, SIMD, deterministic RNG, setup, raster/timing primitives, and shared image frame types | Implemented in `crates/rarvs-core`; timing and raster stay here as low-level shared primitives |
| `rarvs-composite` | Base composite signal crate: `Field`/`YiqFrame`, timing re-exports, encoder/receiver, component output, OSD insertion into the signal, VBI, raw output, and the composite GPU host/shaders | Implemented in `crates/rarvs-composite`; parent of `rarvs-ntsc` and `rarvs-pal` |
| `rarvs-osd` | On-screen display: fonts, markup, scene elements, pages with their director (optional Lua, feature `script`), and settings. Draws on a `Screen` (size, pixel aspect, rate), so it knows no video system | Implemented in `crates/rarvs-osd`; depends on `rarvs-core` and `rarvs-jtes`. `rarvs-composite` inserts the drawn overlay into the composite signal |
| `rarvs-ntsc` | NTSC/VHS product pipeline: tape model, parameter aggregation, input adjustment, and orchestration | Implemented in `crates/rarvs-ntsc`; depends on `rarvs-composite` |
| `rarvs-pal` | PAL GPU shader module (`shaders/pal.slang`) and PAL-facing re-exports | Implemented in `crates/rarvs-pal`; depends on `rarvs-composite`. PAL CPU color math lives in the parent because the shared encoder/receiver calls it |
| `rarvs-tubecam` | Tube-camera CPU model and matching GPU implementation | Implemented in `crates/rarvs-tubecam` |
| `rarvs-dv` | DV/Digital8 frame codec model | Implemented in `crates/rarvs-dv`; the `rarvs-ntsc` pipeline calls it |
| `rarvs-betacam` | Betacam/Betacam SP: separate luma and chroma tracks, CTDM (time-compressed R-Y/B-Y), envelope-domain FM, built-in TBC and DOC | Implemented in `crates/rarvs-betacam`; depends on core and tape. The `rarvs-ntsc` pipeline calls it. See [betacam.md](betacam.md) |
| `rarvs-typec` | 1-inch Type C: direct composite FM, TBC with velocity compensation, phase-matched DOC, the unrecorded lines of the vertical interval | Implemented in `crates/rarvs-typec`; depends on core, composite and tape (shares `rarvs_fm_core::envelope` with Betacam). The `rarvs-ntsc` pipeline calls it. See [type-c.md](type-c.md) |
| `rarvs-mpeg2` | MPEG-2 (ISO/IEC 13818-2) I/P/B video encoder and decoder with frame/field motion compensation | Implemented in `crates/rarvs-mpeg2`; shared by DVD-Video |
| `rarvs-mpeg1` | MPEG-1 (ISO/IEC 11172-2) I/P/B video encoder and decoder with half-pel frame motion compensation | Implemented in `crates/rarvs-mpeg1`; shared by Video CD and DVD-Video MPEG-1 |
| `rarvs-dvdvideo` | DVD-Video MPEG-2/MPEG-1 encoder/decoder, disc error model, and player output connection | Implemented in `crates/rarvs-dvdvideo`; depends on `rarvs-mpeg2`/`rarvs-mpeg1` and `rarvs-composite` for the composite/S-Video/component path. Optional GPU path (`gpu` feature) covers RGB→YUV, player output, and MPEG-2 motion search |
| `rarvs-vcd` | Video CD 2.0: MPEG-1 system stream muxing, CD-ROM XA Form 2 sectors, disc errors, and player output | Implemented in `crates/rarvs-vcd`; depends on `rarvs-mpeg1` and `rarvs-core`. Audio is pass-through (no MPEG audio encoder) |
| `rarvs-ld` | LaserDisc/LaserVision: CAV/CLV mechanics, video FM, 24/40-bit VBI, disc defects, DOC/TBE/TBC | Implemented in `crates/rarvs-ld`; depends on `rarvs-composite`, `rarvs-fm-core`, and `rarvs-fx` for the shared FM channel and TBC |
| `rarvs-ced` | RCA SelectaVision CED: buried-subcarrier mastering, DAXI codes, groove defects, stylus contact dynamics, capacitive FM pickup, arm stretcher, defect substitution and comb/colour conversion | Implemented in `crates/rarvs-ced`; depends on `rarvs-core` and `rarvs-composite`. The app and `recam-core` call it directly. See [ced.md](ced.md) |
| `rarvs-fx` | Optional RF, TBC, capture, deinterlace, and audio effects | Implemented in `crates/rarvs-fx`; depends on `rarvs-composite` for `Field` |
| `rarvs-magnetic-core` | Magnetic material transfer models, including tanh and Jiles–Atherton models | Implemented in `crates/rarvs-magnetic-core` |
| `rarvs-fm-core` | FM recording, playback channel, demodulators, and head loss: RF waveform (`FmChannel`), complex envelope (Betacam, Type C, LaserDisc), and the CED modulator/discriminator | Implemented in `crates/rarvs-fm-core`; depends on core and magnetic-core |
| `rarvs-tape` | Format-neutral deck transport, tracking, media defects, and dropout compensation | Implemented in `crates/rarvs-tape`; depends on core and fm-core |
| `rarvs-wvhs` | W-VHS HD TCI format, two-track encoder/decoder, CAL/TBC and W-VHS-specific tape configuration | Current `crates/rarvs-wvhs`; depends on core, fm-core, and magnetic-core directly |
| `rarvs-cc` | EIA/CEA-608 caption encoding, receive state, and rendering data | Implemented in `crates/rarvs-cc`; VBI slicing lives in `rarvs-composite` |
| `rarvs-jtes` | JTES data, coding, waveform, program, and receiver | Current `crates/rarvs-jtes`; VBI integration lives in `rarvs-composite` |
| `rarvs-teletuner` | JTES tuner simulator: page selection, screen, and MUSCOT sound on an emulated YM2413 (ymfm) | Implemented in `crates/rarvs-teletuner`; depends on `rarvs-jtes` and `rarvs-composite`. The window and audio output are behind the `app` feature. See [jtes-tuner-simulator.md](jtes-tuner-simulator.md) |
| `rarvs-muse` | MUSE CPU reference and GPU implementation in one crate | Current `crates/rarvs-muse` |
| `rarvs-signalfile` | Reads captured signal files (composite, tape/LaserDisc RF, ld-decode/vhs-decode TBC): format detection, FM demodulation, sync recovery, and resampling to 4fsc `Field`s | Implemented in `crates/rarvs-signalfile`; depends on core, composite, and `rarvs-ld` (standard disc carriers), not on a tape pipeline. FLAC is unpacked by an external ffmpeg that the caller supplies |
| `rarvs-ffi` | C ABI for render hosts | Current `crates/rarvs-ffi` |
| `rarvs-livein` | Live input and sharing: window capture (WGC), app audio loopback, NDI, Spout2, and the window list | Implemented in `crates/rarvs-livein`; has no dependency on the signal crates; used by `rarvs-gui` and `revhs` |
| `recam-core`, `recam-ffi`, `recam-gmod` | reCamcorder: camcorder simulation for games, its C ABI, and the Garry's Mod module | In `recamcorder/`, a derived project; depends on `rarvs-ntsc`, the disc crates, `rarvs-fx`, and `rarvs-ffi`. Nothing in `crates/` depends on it. See [its README](../recamcorder/README.md) |
| `rarvs-gui` | Tauri application, source management, preview, recording, and orchestration of the signal crates | Current `src-tauri` package |
| `rarvs-web` | Browser build of the app: runs the same routes in WebAssembly on the CPU, behind the same command names as `rarvs-gui`. Inputs are test patterns, a camera and video files; the browser does all video and audio decoding and encoding | Implemented in `crates/rarvs-web`; compiles the route modules of `src-tauri/src` directly, so those modules must not use Tauri, files or threads. The UI side is `src/web` |

`rarvs-composite` owns the composite signal representation and its codec. `rarvs-ntsc` is the VHS/NTSC product pipeline built on it, and `rarvs-pal` owns the PAL GPU shader module. The PAL timing table and PAL CPU color math are shared codec code and therefore live in `rarvs-core`/`rarvs-composite`, not in the PAL product crate.

## Dependency direction

```text
rarvs-core
  ├── rarvs-magnetic-core
  ├── rarvs-cc ── rarvs-osd
  ├── rarvs-jtes
  ├── rarvs-dv
  ├── rarvs-betacam ── rarvs-tape
  ├── rarvs-mpeg2
  │     └── rarvs-mpeg1
  ├── rarvs-dvdvideo ── rarvs-composite, rarvs-mpeg2, rarvs-mpeg1
  ├── rarvs-vcd ── rarvs-mpeg1 (and rarvs-mpeg2 for shared types)
  ├── rarvs-tubecam
  ├── rarvs-osd ── rarvs-jtes
  ├── rarvs-composite ── rarvs-cc
  │        └──────────── rarvs-jtes, rarvs-osd
  │     ├── rarvs-ntsc ── rarvs-tape ── rarvs-fm-core ── rarvs-magnetic-core
  │     ├── rarvs-pal
  │     ├── rarvs-teletuner ── rarvs-jtes
  │     ├── rarvs-signalfile
  │     ├── rarvs-typec ── rarvs-tape
  │     └── rarvs-fx ── rarvs-tape ── rarvs-fm-core ── rarvs-magnetic-core
  ├── rarvs-muse
  └── rarvs-ntsc (also: rarvs-composite, rarvs-fx, rarvs-dv, rarvs-betacam, rarvs-typec, rarvs-tubecam)

rarvs-wvhs ── rarvs-fm-core ── rarvs-magnetic-core
     └────── rarvs-core

rarvs-gui ── rarvs-composite, rarvs-ntsc, rarvs-fx, rarvs-dvdvideo, rarvs-vcd,
             rarvs-muse, rarvs-wvhs, rarvs-pal, rarvs-livein, rarvs-osd,
             rarvs-signalfile

rarvs-web ── rarvs-ntsc, the disc crates, rarvs-muse, rarvs-wvhs, rarvs-osd

revhs ── rarvs-livein (also: rarvs-ntsc, rarvs-tape, rarvs-fx, rarvs-decksound)
```

The composite boundary is deliberate: `rarvs-composite` has no dependency on a product pipeline. `rarvs-ntsc` and `rarvs-pal` depend on it, and `rarvs-ntsc` has no dependency on `rarvs-pal`. `rarvs-fx` uses `rarvs-composite::Field` and the shared filter/RNG primitives.

The W-VHS boundary is deliberate: `rarvs-wvhs` owns TCI, the Sub/Main two-track layout, CAL, W-VHS timing, and its format-specific controls. It uses `rarvs-fm-core` for the shared FM channel and head-loss primitives, and `rarvs-magnetic-core` for the medium's transfer behavior. It has no dependency on `rarvs-ntsc`.

## GPU placement

GPU implementations live with the product whose behavior they accelerate: composite kernels live with `rarvs-composite`, PAL shader helpers with `rarvs-pal`, tube-camera kernels with `rarvs-tubecam`, and MUSE kernels with `rarvs-muse`. The composite entry points live in `rarvs-composite` and import `rarvs-pal/shaders/pal.slang` at shader build time. GPU features are optional, and generated shader files remain alongside their source shaders.

## Migration order

1. Extract shared DSP primitives into `rarvs-core`. **Done.**
2. Extract `rarvs-magnetic-core` and FM/head primitives into `rarvs-tape`. **Done;** the FM and head primitives later moved on to `rarvs-fm-core`.
3. Move W-VHS to `rarvs-wvhs` and remove its dependency on `rarvs-ntsc`. **Done.**
4. Merge the composite GPU host and shaders into the composite crate; merge MUSE CPU/GPU into `rarvs-muse`. **Done.**
5. Extract shared image frame types and move the tube-camera CPU/GPU code and shader generation into `rarvs-tubecam`. **Done.**
6. Split PAL from the current NTSC/PAL implementation using `rarvs-composite` as the parent crate. **Done:** the composite codec, `Field`, VBI/raw output, and the GPU host live in `rarvs-composite`; `rarvs-ntsc` and `rarvs-pal` both depend on it, and `rarvs-ntsc` no longer depends on `rarvs-pal`.
7. Move DV, captions, and remaining effects to their named crates; keep GUI dependencies aligned with the new boundaries. **Done:** `rarvs-dv`, `rarvs-cc`, and `rarvs-fx` are extracted; OSD is `rarvs-osd`.

Keep changes behavior-preserving at each stage. Public JSON parameter shapes, C ABI entry points, Unity/Blender integration contracts, and generated shader names are migration constraints and should be handled explicitly rather than changed as a side effect of package renames.

## Current coupling to address

- The PAL CPU color math and the PAL timing table live in the shared codec (`rarvs-composite` / `rarvs-core`) because the parent encoder and receiver call them. `rarvs-pal` owns the GPU shader module and re-exports the CPU helpers; a PAL-only product pipeline can move into it later.
- `rarvs-ntsc` still orchestrates both standards through `Params` and `Pipeline`; the GUI does not yet choose between format-specific pipelines.
- W-VHS uses shared FM, head-loss, magnetic-transfer, filter, RNG, and SIMD code through `rarvs-core`, `rarvs-fm-core`, and `rarvs-magnetic-core`.
- Tube-camera CPU/GPU code is in `rarvs-tubecam`; the camera GPU uses caller-owned wgpu device and queue handles so it does not depend on the composite host.
- EIA-608 caption logic and JTES are separate concerns: `rarvs-cc` owns caption coding/state, and `rarvs-jtes` owns teletext coding/state; the VBI integration in `rarvs-composite` connects them to their line timings.
- LaserDisc uses `rarvs-composite` for encoding/decoding, `rarvs-fm-core` for the FM channel, and `rarvs-fx` for TBC; it does not depend on `rarvs-ntsc`.
- CED uses `rarvs-composite` only for the input picture and the receiver. Its modulator and discriminator come from `rarvs-fm-core`, but the pickup is not `FmChannel`: the loss depends on the gap at each instant (stylus bounce), and the output is the logarithm of the gap.
- MUSE CPU and GPU code form one package (`rarvs-muse`) with the GPU implementation feature-gated.
