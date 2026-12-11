# Render-host integration

The first host bridge is a small C ABI in `rarvs-ffi`. It accepts a scene-linear
`float32 RGBA` frame, keeps a `rarvs_ntsc::Pipeline` alive between frames, and
returns a float buffer with the same dimensions. This is suitable for a
Blender Python add-on using `ctypes`, and avoids converting the render result
to an 8-bit file before it enters the VHS simulation.

## Build

```powershell
cargo build -p rarvs-ffi --release
```

On Windows the library is `target/release/rarvs_ffi.dll`. Other platforms produce
the matching shared-library extension for that platform.

## Frame contract

- Input is tightly packed RGBA `float32`, with scene-linear Rec.709/sRGB
  primaries and alpha in 0..1. `alpha_mode=0` means straight alpha;
  `alpha_mode=1` means premultiplied.
- Pass one frame at a time in increasing render order. The processor keeps tape,
  decoder, and field-clock state between calls. Create a fresh processor when a
  render sequence or simulation state should reset.
- The rational frame rate at construction determines how many NTSC/PAL fields
  advance for each host frame. For example, 24 fps against NTSC alternates
  between two and three fields per rendered frame.
- Output is float32 RGBA with the input dimensions and alpha. RGB is converted
  back to scene-linear values after the existing decoder output. The current
  decoder still resolves to 8-bit video internally, so float buffers preserve
  the host interface and HDR input path, but do not add precision to decoded
  VHS output.
- The core samples at its NTSC/PAL image size and the bridge resizes the decoded
  image back to the host frame dimensions.

The exported functions and status values are declared in
`crates/rarvs-ffi/src/lib.rs`. `vhs_processor_new` accepts the same JSON `Params`
shape used by the desktop app, and `vhs_processor_new_knobs` accepts the
simple host knobs (`knobs::Knobs`). `vhs_processor_process_rgba_f32` returns 0 on
success and a negative status on invalid arguments or buffer sizes. Input and
output must be separate buffers.

## Blender add-on

`integrations/blender/rarvs` is a Blender extension (Windows, Blender 4.5+;
tested on 5.3.1).

```powershell
powershell -ExecutionPolicy Bypass -File integrations\blender\bundle.ps1
```

This builds `rarvs-ffi` and writes `target/blender/rarvs-0.2.0.zip`, with the
native library inside. In Blender, use **Edit → Preferences → Get Extensions →
Install from Disk** and pick the zip.

Settings are under **Render Properties → RARVS VHS**: TV standard, tape format,
Wear / Noise / Shake / Colour fade, seed, an optional Params JSON file (its
values override the other settings) and the output folder.

- Tick the panel header to write a VHS version of every rendered frame (F12 or
  animation) as a 16-bit RGBA PNG, `vhs_####.png`. The last one is also shown as
  the image `VHS Pass`. The normal render output is written unchanged.
- **Process Image Sequence** runs already rendered frames through the tape, so
  settings can be tried without rendering again.

The tape receives the picture after the view transform (what the display
shows). The tape state carries over between consecutive frames and restarts
after a jump. It processes rendered files only: it is not a live compositor or
sequencer effect. `Render Result` pixels are not readable from Python, so each
frame goes through a temporary PNG.

## OpenFX

`crates/rarvs-ofx` is an OpenFX image-effect filter built on the same
`rarvs-ffi` processor. It exposes the VHS tape path as a `Source` → `Output`
filter with TV standard, tape format, the four simple-mode damage macros, a
seed, an input-transfer switch, and an advanced `Params` JSON override. The
plug-in keeps one processor per instance, advertises sequential rendering,
restarts the tape on seeks or skipped ranges, and caches repeated renders of the
same frame.

The plug-in requests 32-bit float RGBA and treats the host image as
display-referred by default; set **Input transfer** to `Linear` for
scene-linear hosts such as Natron or Blender. Output size and alpha match the
source. Audio, and the MUSE / W-VHS / DVD / LD / VCD paths driven by the desktop
engine, are not part of the OFX filter.

Build the bundle with `integrations/openfx/bundle.ps1` (Windows) or
`integrations/openfx/bundle.sh`, then copy `RARVS.ofx.bundle` into the host's
OFX plug-in directory. See [the OpenFX guide](../integrations/openfx/README.md)
for parameters, the advanced JSON form, and the in-process test host.

## Unity URP / HDRP

The Unity package is in `integrations/unity`. It provides a shared C ABI wrapper
and adapters for URP Renderer Features and HDRP Custom Pass Volumes. The
realtime path uses `CommandBuffer.RequestAsyncReadback` and processes frames on
a worker thread, so processed frames appear after GPU readback and CPU
processing latency. See [the Unity integration guide](../integrations/unity/README.md)
for installation and current limitations.

The URP sample uses `RecordRenderGraph` and defaults to before post-processing
to match the scene-linear input contract. The output is centered and cropped to
4:3 with black side bars on a 16:9 camera target. The HDRP sample uses
`CustomPass.Execute`; place it before post-processing in a Custom Pass Volume
for the same color-space reason. Unity documents the [URP render-pass extension
point](https://docs.unity3d.com/ja/6000.0/Manual/urp/renderer-features/write-a-scriptable-render-pass.html),
[HDRP C# Custom Passes](https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@17.0/manual/Custom-Pass-Scripting.html),
and [asynchronous GPU readback](https://docs.unity3d.com/cn/6000.0/ScriptReference/Rendering.AsyncGPUReadback.html).

## GPU port (Slang, PoC)

`crates/rarvs-ntsc` ports the clean composite encode → decode path to Slang. It
generates WGSL for wgpu and HLSL for Unity / Unreal from one source. Its tests
compare the GPU output against `rarvs-ntsc` (0.5 LSB maximum difference). The
Unity package can use these kernels through the **Gpu Composite** backend. The
crate README lists what is ported, the performance status, and how to
regenerate the shaders.
