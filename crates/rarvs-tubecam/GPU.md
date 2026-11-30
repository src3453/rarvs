# Tube-camera GPU path (`rarvs-tubecam`)

This GPU implementation lives beside the CPU model in `rarvs-tubecam` and consumes caller-owned wgpu device and queue handles. The camera takes an RGBA float input. If the
input is scene-linear, light above white is passed through unclipped, so a
highlight at 8× white leaves a longer comet tail than one at 1×. Otherwise the
input is treated as display values and linearised with a 2.2 gamma. The output
is an `rgba32f` texture at active-video size. Pass it to
a composite renderer input texture to run the composite path on it.

| Kernel | Runs | Port of |
|---|---|---|
| `camOptics` | per input | resize (same triangle filter), exposure, prism crosstalk |
| `camRowSum`, `camMean` | per input | flare mean, summed in the CPU's order |
| `camBlurH`, `camBlurV` | per input | registration shift, flare, Gaussian blur |
| `camTarget` | per field, 1 thread per pixel | charge, photoconductive and capacitive lag, beam limit, ACT, burn-in, hysteresis, preamp |
| `camProcess` | per field, this field's lines | aperture, preamp noise, knee, clip, gamma |

The host uploads the per-tube spread and the sensitivity/dark maps, including
blemishes, from `rarvs_tubecam::camera::TubeMaps`, so they match the CPU exactly.
Preamp noise comes from a hash keyed by (seed, field, line, tube, pixel), so it
matches the CPU only statistically. `the crate GPU parity test`
checks the following on an RX 7600 (Vulkan):

- HDR float input at native size and at 1920×1080, NTSC and PAL, with a moving
  6× white highlight over 12 fields: max 0.07 LSB
- the over-white comet tail
- noise mean and standard deviation
- camera → composite against the CPU: max 0.5 LSB

The Unity `.compute` files remain in the Unity package; the C# camera path still does not dispatch these kernels.

The tape, RF, TBC, 3D comb, playback NR, deinterlacer, capture/DV and
OSD stages are not ported. Signal-degradation parameters (jitter, noise,
attenuation) are ignored. Noise will need a counter-based RNG keyed by
(field, line, sample) instead of `rarvs-ntsc`'s sequential streams, so later
stages will match the CPU only statistically.


## Shader source and generation

`shaders/camera.slang` and `shaders/resample.slang` are the source files. Run `scripts/build-shaders.ps1` with `slangc` installed to regenerate `generated/camera.wgsl`, the per-kernel HLSL, and Unity `.compute` kernels. Generated files are committed so consumers do not need `slangc` to compile the Rust crate.
