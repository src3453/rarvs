# MUSE GPU path

The CPU reference implementation and the Slang/wgpu implementation are part of the `rarvs-muse` package. GPU modules are available as `rarvs_muse::gpu` and their main types are re-exported from the crate root.

## Layout

- `src/gpu/`: wgpu host, encoder, decoder, and chain.
- `shaders/`: Slang shader sources.
- `generated/`: committed WGSL and HLSL outputs, so normal builds do not need `slangc`.
- `tests/gpu_compare.rs`: CPU/GPU comparisons.
- `examples/gpu_bench.rs`: GPU timing example.

The GPU path uses CPU-generated constant tables where applicable. Image and signal outputs are compared against the CPU implementation; transmission noise is compared statistically because the GPU uses a counter-based hash.

## Regenerate shaders

```powershell
$env:SLANGC = "C:\path\to\slang\bin\slangc.exe"   # or put slangc on PATH
.\crates\rarvs-muse\scripts\build-shaders.ps1
```

## Run GPU tools

```powershell
cargo run -p rarvs-muse --example gpu_bench --release
cargo test -p rarvs-muse --test gpu_compare --release
```

GPU comparison is skipped when no adapter is available. The GUI uses this GPU path by default when an adapter can be created, then falls back to the CPU implementation.
