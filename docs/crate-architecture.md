# RARVS crate architecture

## Goals

- Keep crate names product- and format-oriented under the `rarvs-*` prefix.
- Keep a format's CPU reference path, GPU path, shader sources, and GPU parity checks together.
- Keep the GUI as an orchestrator. Signal and media crates must not depend on Tauri or UI types.
- Share physical tape and magnetic-media models without making W-VHS depend on VHS-specific implementation details.

## Target crates

| Crate | Responsibility | Status |
| --- | --- | --- |
| `rarvs-core` | Shared filters, SIMD, deterministic RNG, setup and signal-level primitives | Implemented in `crates/rarvs-core`; shared image frame types and the composite `Field` buffer live here |
| `rarvs-ntsc` | NTSC composite encoder/receiver and pipeline | Current `crates/rarvs-ntsc`; it still contains PAL branches and the composite codec entry points |
| `rarvs-pal` | PAL-specific composite behavior and PAL GPU kernels | Implemented in `crates/rarvs-pal`: PAL color math, burst, ident, and the shader helpers (`shaders/pal.slang`). The PAL timing table remains in `rarvs-core`/`timing.slang`, and the composite entry points stay in `rarvs-ntsc` and import the PAL module |
| `rarvs-tubecam` | Tube-camera CPU model and matching GPU implementation | Implemented in `crates/rarvs-tubecam`; shared video frame types moved to `rarvs-core` |
| `rarvs-dv` | DV/Digital8 frame codec model | Implemented in `crates/rarvs-dv`; the `rarvs-ntsc` pipeline calls it |
| `rarvs-fx` | Optional RF, TBC, capture, deinterlace, and audio effects | Implemented in `crates/rarvs-fx`; display/OSD effects remain in `rarvs-ntsc` |
| `rarvs-magnetic-core` | Magnetic material transfer models, including tanh and Jiles–Atherton models | Implemented in `crates/rarvs-magnetic-core` |
| `rarvs-tape` | Format-neutral FM recording/channel, head-spacing loss, and dropout primitives | Implemented in `crates/rarvs-tape` |
| `rarvs-wvhs` | W-VHS HD TCI format, two-track encoder/decoder, CAL/TBC and W-VHS-specific tape configuration | Current `crates/rarvs-wvhs`; depends on core, tape, and magnetic-core directly |
| `rarvs-cc` | EIA/CEA-608 caption encoding, receive state, and rendering data | Implemented in `crates/rarvs-cc`; VBI slicing stays in `rarvs-ntsc` |
| `rarvs-jtes` | JTES data, coding, waveform, program, and receiver | Current `crates/rarvs-jtes` |
| `rarvs-muse` | MUSE CPU reference and GPU implementation in one crate | Current `crates/rarvs-muse` |
| `rarvs-ffi` | C ABI for render hosts | Current `crates/rarvs-ffi` |
| `rarvs-gui` | Tauri application, source management, preview, recording, and orchestration of the signal crates | Current `src-tauri` package |

`rarvs-core` owns shared filters, SIMD, RNG, setup, signal-level primitives, the shared image frame types, and the composite `Field` buffer. DV, captions, the camera model, and the RF/TBC/capture/deinterlace/audio effects are extracted. The composite codec, the PAL branches, and the display/OSD effects still live in `rarvs-ntsc`; those are the remaining prerequisites for clean independent crates.

## Dependency direction

```text
rarvs-core
  ├── rarvs-magnetic-core
  ├── rarvs-cc
  ├── rarvs-jtes
  ├── rarvs-dv
  ├── rarvs-tubecam
  ├── rarvs-ntsc ── rarvs-tape ── rarvs-magnetic-core
  │      └──────── rarvs-pal
  ├── rarvs-pal  ── rarvs-tape ── rarvs-magnetic-core
  ├── rarvs-muse
  └── rarvs-fx  ── rarvs-tape ── rarvs-magnetic-core

rarvs-wvhs ── rarvs-tape ── rarvs-magnetic-core
     └────── rarvs-core

rarvs-gui ── rarvs-ntsc, rarvs-pal, rarvs-tubecam, rarvs-dv,
             rarvs-fx, rarvs-wvhs, rarvs-cc, rarvs-jtes, rarvs-muse
```

The W-VHS boundary is deliberate: `rarvs-wvhs` owns TCI, the Sub/Main two-track layout, CAL, W-VHS timing, and its format-specific controls. It uses `rarvs-tape` for the shared FM channel and head-loss primitives, and `rarvs-magnetic-core` for the medium's transfer behavior. It has no dependency on `rarvs-ntsc`.

During the PAL split, `rarvs-ntsc` depends on `rarvs-pal` for the PAL color math, burst, and ident. `rarvs-pal` does not depend on `rarvs-tape` yet; that edge appears when PAL gets its own tape pipeline.

`rarvs-fx` depends on `rarvs-core` (Field, filters, RNG, timing, raster, sync, DCT), `rarvs-tape` (audio head-loss primitives), and `rarvs-magnetic-core` (audio magnetic transfer). It has no dependency on `rarvs-ntsc`; the pipeline calls it in-process.

## GPU placement

GPU implementations live with the product whose behavior they accelerate: composite kernels live with `rarvs-ntsc`, PAL shader helpers with `rarvs-pal`, tube-camera kernels with `rarvs-tubecam`, and MUSE kernels with `rarvs-muse`. The composite entry points stay in `rarvs-ntsc` and import `rarvs-pal/shaders/pal.slang`. GPU features are optional, and generated shader files remain alongside their source shaders.

## Migration order

1. Extract shared DSP primitives into `rarvs-core`. **Done.**
2. Extract `rarvs-magnetic-core` and FM/head primitives into `rarvs-tape`. **Done.**
3. Move W-VHS to `rarvs-wvhs` and remove its dependency on `rarvs-ntsc`. **Done.**
4. Merge the composite GPU host and shaders into `rarvs-ntsc`; merge MUSE CPU/GPU into `rarvs-muse`. **Done.**
5. Extract shared image frame types and move the tube-camera CPU/GPU code and shader generation into `rarvs-tubecam`. **Done.**
6. Split PAL from the current NTSC/PAL implementation. **In progress:** PAL color math, burst, ident, and shader helpers live in `rarvs-pal`, used by the `rarvs-ntsc` encoder, receiver, OSD, and composite shader. The PAL timing table is still in `rarvs-core`/`timing.slang`, and the composite entry points remain in `rarvs-ntsc`.
7. Move DV, captions, and remaining effects to their named crates; keep GUI dependencies aligned with the new boundaries. **Partially done:** `rarvs-dv`, `rarvs-cc`, and `rarvs-fx` (RF, TBC, capture, deinterlace, audio) are extracted; display/OSD effects remain in `rarvs-ntsc`.

Keep changes behavior-preserving at each stage. Public JSON parameter shapes, C ABI entry points, Unity/Blender integration contracts, and generated shader names are migration constraints and should be handled explicitly rather than changed as a side effect of package renames.

## Current coupling to address

- `rarvs-ntsc` still owns the composite kernel entry points and the display/OSD effects. PAL color math and shader helpers are shared through `rarvs-pal`; the `Standard` timing table remains to be split. RF, TBC, capture, deinterlace, and audio are in `rarvs-fx`.
- W-VHS uses shared FM, head-loss, magnetic-transfer, filter, RNG, and SIMD code through `rarvs-core`, `rarvs-tape`, and `rarvs-magnetic-core`.
- Tube-camera CPU/GPU code is in `rarvs-tubecam`; the camera GPU uses caller-owned wgpu device and queue handles so it does not depend on the NTSC composite host.
- EIA-608 caption logic and JTES are separate concerns: `rarvs-cc` owns caption coding/state, and `rarvs-jtes` owns teletext coding/state. NTSC/PAL VBI code should only connect these protocols to their respective line timings.
- MUSE CPU and GPU code form one package (`rarvs-muse`) with the GPU implementation feature-gated.
