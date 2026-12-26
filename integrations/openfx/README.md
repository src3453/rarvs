# RARVS for OpenFX

`crates/rarvs-ofx` is an OpenFX image-effect plug-in. It exposes the VHS tape
simulation as a **filter**: the `Source` clip goes through the tape path and
is written to `Output`. It works in OpenFX hosts such as DaVinci Resolve, Natron, and other
OFX 1.x hosts.

This is the same signal path as the desktop app and the Blender add-on, but the
clip-in / clip-out model is per frame and the host owns the image buffers.

## Build the bundle

Windows (verified):

```powershell
powershell -ExecutionPolicy Bypass -File integrations\openfx\bundle.ps1
```

Linux / macOS:

```sh
sh integrations/openfx/bundle.sh
```

The result is `target/ofx/RARVS.ofx.bundle`:

```text
RARVS.ofx.bundle/
  Contents/
    Win64/            (Linux-x86-64 or MacOS on other platforms)
      RARVS.ofx       (the Rust cdylib)
    Resources/
```

## Install

Close the host, then copy the **whole** `.ofx.bundle` directory (not only its
contents) into the host's OFX folder:

| Platform | Directory |
| --- | --- |
| Windows | `C:\Program Files\Common Files\OFX\Plugins` (administrator) |
| macOS | `/Library/OFX/Plugins` |
| Linux | `/usr/OFX/Plugins` |

Restart DaVinci Resolve. The effect appears as **RARVS VHS** under the
**RARVS** group in the Open FX filter list.

### Updating an older install

Resolve keys its plug-in cache by the bundle path and binary timestamp, and it
silently unloads a second plug-in with the same identifier. When replacing a
development build, overwrite the installed DLL itself and restart Resolve:

```powershell
# Administrator PowerShell, with Resolve closed
Copy-Item -Force "target\ofx\RARVS.ofx.bundle\Contents\Win64\RARVS.ofx" `
  "C:\Program Files\Common Files\OFX\Plugins\RARVS.ofx.bundle\Contents\Win64\RARVS.ofx"
```

If the old entry still appears, rename
`%APPDATA%\Blackmagic Design\DaVinci Resolve\Support\OFXPluginCacheV2.xml`
while Resolve is closed and start it again to force a rescan.

For a test without administrator rights, the OFX packaging spec also defines
`OFX_PLUGIN_PATH`, a path list of directories that contain `.ofx.bundle`
folders. Point it at `target\ofx` before starting the host:

```powershell
$env:OFX_PLUGIN_PATH = (Resolve-Path "target\ofx").Path
```

Resolve's documentation only lists the shared folder above, so use the shared
folder for a permanent installation.

## Parameters

| Parameter | Meaning |
| --- | --- |
| TV standard | NTSC (525/59.94) or PAL (625/50). Changes the simulation clock and the tape FM defaults. |
| Tape format | VHS, S-VHS, Beta, Super Beta, Video8, Hi8, DV, Digital8, Betacam, Betacam SP, U-matic, U-matic SP, 1-inch Type C, Hi8 XR, VHS-C, S-VHS-C. Sets the FM carriers, colour-under frequency, head speed, tape media and default output connection from the same table as the app. |
| Wear | Lowers luma/chroma bandwidth, adds dropouts, creases and head clogging. |
| Noise | Adds tape noise, FM noise, chroma phase noise and sync noise. |
| Shake / tracking | Adds time-base jitter, wow, vertical jitter, head-switch offset, skew and tracking error (noise bar). |
| Colour fade | Reduces chroma gain, colour-under level, saturation and magnetic saturation. |
| Seed | RNG seed for the dropouts/noise. The same seed gives the same pattern. |
| Input transfer | `Video (sRGB)` treats the host image as display-referred; `Linear` expects scene-linear float. |
| Params JSON overrides | Optional object merged over the built parameters. Empty means no overrides. |

The default for **Input transfer** is `Video (sRGB)`, which matches the
display-referred timeline of a default DaVinci Resolve project. If the project
works in linear (ACES or a linear working space), set the parameter to
`Linear`; the plug-in then skips two full-frame `pow` passes. Natron and
Blender feed scene-linear images, so use `Linear` there too. If the result
looks washed out or over-dark, the setting is on the wrong side.

### Advanced JSON

`Params JSON overrides` accepts the same `Params` JSON as the desktop app and
the Blender add-on. It is merged recursively over the parameters built from the
knobs, so a short object is enough:

```json
{
  "input": { "enabled": true, "sharpness": 1.6, "blur_px": 0.8 },
  "tbc": { "enabled": true },
  "output": { "deinterlace": "yadif" }
}
```

Invalid JSON, or JSON that does not match the `Params` schema, is ignored: the
plug-in keeps the last good parameters and posts an error message. That keeps a
typo from blacking out the timeline.

Fields for the alternative playback paths (`muse`, `wvhs`, `dvd`, `ld`, `vcd`)
and the GUI-only stages (`crt`, `image`, `source`) are accepted by the JSON but
**do not run** in the OFX plug-in; those paths are driven by the desktop engine,
not by `rarvs-ntsc::Pipeline`.

## Frame state, seeking and colour

- The tape is stateful. Requesting frames in increasing time order evolves the
  tape; a backwards jump or a skipped range restarts the simulation at that
  frame. The plug-in advertises OFX **sequential render** so Resolve renders
  playbacks in order.
- Rendering the same frame twice returns the cached result, so interactive
  re-renders do not advance the tape a second time.
- The output keeps the input size and alpha. RGB is the only processed signal;
  audio is not part of an OFX image filter.
- The plug-in asks the host for 32-bit float RGBA in and out. A host that
  ignores the clip preferences and supplies 8-bit images gets an error message
  instead of a wrong result.

## Performance

The simulation always runs at the fixed 754x480 (NTSC) or 768x576 (PAL) grid.
The plug-in now resizes the host frame **before** the display/linear transfer
and again after it, so the gamma conversion and the tape model both run on the
small grid; the resizes and transfers use all cores. The FFI also has a
1:1-grid path with a 256-entry transfer table.

A full 1920x1080 render through the in-process OpenFX host measures **26 ms
(38 fps)** on a 16-thread release build, down from 154 ms (6.5 fps) before the
change. The bench example separates the compute path:

```powershell
cargo run -p rarvs-ofx --release --example bench
```

| Host frame | Plug-in compute | Full render |
| --- | --- | --- |
| 1920x1080 | 23 ms (44 fps) | 26 ms (38 fps) |
| 960x540 | 19 ms (53 fps) | — |
| 720x480 | 20 ms (50 fps) | — |
| 480x270 | 17 ms (58 fps) | — |

The fixed tape simulation is ~15-17 ms; the host size only adds the resizes
and the row copies. Practical settings:

1. **Nothing special is needed for 1080p editing** on a machine like the one
   above. If the host still stutters, enable **Render Cache / Smart Cache** for
   the clip or node; the first pass runs at the rate above and playback reads
   the cache. *Render in Place* bakes the effect for delivery.
2. **An SD timeline or proxy mode still helps by ~30%** (26 ms → ~18 ms) and
   cuts the host's read/write. For a 1080p delivery, applying RARVS in a
   720x480 / 720x576 timeline and scaling the result is also the physically
   correct order: VHS is an SD signal.
3. **Match the transfer to the timeline.** Resolve hands OFX filters frames in
   the timeline colour space. Keep `Video (sRGB)` for the default
   display-referred timeline; use `Linear` in a linear project to skip the two
   core-resolution `pow` passes (a few ms).
4. **One RARVS node per clip.** Each instance owns a tape simulator; stacking
   two instances roughly doubles the cost.

The JSON overrides barely change these numbers: `luma_model`,
`output.connection` and the other model switches measured within 1 ms at these
sizes. The plug-in already runs the tape path with the default stages.

## Tests

```powershell
cargo test -p rarvs-ofx
```

The tests include an in-process OpenFX host (`crates/rarvs-ofx/src/testhost.rs`)
that calls the exported `OfxGetNumberOfPlugins` / `OfxGetPlugin` / `OfxSetHost`
entry points, runs `describe`, `describeInContext`, `createInstance`,
`getClipPreferences`, and `render`, then compares the output against
`rarvs_ffi::Processor` directly. The same test checks that a repeated render of
one frame is served from the cache and that the next frame continues the tape.

The Windows bundle is also smoke-checked by loading the `.ofx` file with
`NativeLibrary.Load` and resolving the three exported symbols.
