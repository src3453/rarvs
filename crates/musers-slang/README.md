# musers-slang

The MUSE (Hi-Vision) chain of [`musers`](../musers): encoder → transmission → decoder, written in
[Slang](https://shader-slang.org/) and compiled to WGSL (wgpu) and HLSL (Unity, Unreal). The Tauri app (VHS Next)
uses it for the MUSE preview and export. If no GPU is available, the app falls back to the CPU version.

`musers` is the reference. Every kernel ports one stage of `musers::encoder` / `musers::decoder` and keeps the
CPU's summation order. The differences are f32 rounding (the CPU uses f64 in a few places), the SAD reduction order
in the motion-vector search, and the transmission noise (a counter-based hash, so it matches the CPU only
statistically). Like `musers`, this crate does not depend on `vhs-core`.

## Layout

- `shaders/musecommon.slang`: constants, sampling lattice, control word bits, colour and emphasis curves, Lanczos
- `shaders/muse.slang`: decoder kernels (`GpuMuseDecoder`)
- `shaders/museenc.slang`: encoder and transmission kernels (`GpuMuseEncoder`)
- `generated/`: slangc output, committed so that builds do not need slangc (`*.wgsl` with every entry point,
  `hlsl/<kernel>.hlsl` with one entry point per file)
- `src/`: wgpu host. `GpuMuseChain` records encoder and decoder in one submit, and the encoder writes straight into
  the decoder's input buffer. The output is an `rgba8unorm` texture (1122 × 1032).

The host uploads constant tables that the CPU computes, so both sides use identical values: the quincunx
interpolation kernel (`musers::interp::quincunx_kernel`), the chroma low-pass taps, and the LU factorisation of the
linear emphasis band matrix (eliminated in f64 in the same order as `emphasize_section`).

## Regenerate shaders

```powershell
$env:SLANGC = "C:\path\to\slang\bin\slangc.exe"   # or put slangc on PATH
.\crates\musers-slang\scripts\build-shaders.ps1
```

Developed with slangc 2026.23.

## Verification

```powershell
cargo test -p musers-slang --release
```

`tests/compare.rs` runs the CPU and GPU versions side by side and compares them frame by frame. The tests are
skipped if there is no GPU adapter. On an RX 7600 (Vulkan), with these inputs:

- partial pan, whole-frame pan with non-zero global vectors (h = 3, v = 2), noise, scene change
- all three decoder modes, emphasis on and off, a 1920 × 1080 input downscaled on the GPU

the results were:

- decoder: control words and phase inference identical; decoded image max 0.01 LSB (8-bit)
- encoder: signal max 0.0003 code values (0.015 with the 1920 × 1080 downscale); motion vectors identical
- transmission noise: mean and standard deviation as requested

## Performance

`cargo run -p musers-slang --example bench --release` on an RX 7600 (Vulkan):

| | ms / frame |
|---|---|
| decoder, GPU timeline (all kernels) | 2.1 |
| decoder, upload + GPU | 2.8 |
| decoder + RGBA8 readback | 6.1 |
| app path (1920 × 1080 RGB8 in → encode → decode → RGBA8 out) | 13–14 |
| same path on the CPU (`musers`, 16 threads, release) | 97 |

The most expensive kernels are the quincunx fills (`museStillYFill` 0.59 ms, `museFillY32` 0.41 ms). They read a
144-tap kernel from a storage buffer per pixel, and a groupshared tile would speed them up.
