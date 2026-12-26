"""RARVS VHS for Blender.

Rendered frames are passed through the native tape simulation (``rarvs-ffi``).

``Render Result`` has no pixels readable from Python, and removing data-blocks
inside a render handler crashes Blender. The handlers therefore only touch
files: the frame is saved with ``save_render`` (view transform applied), read
and written with the bundled OpenImageIO, and shown in Blender afterwards.
"""

import ctypes
import json
import math
import os
import sys
import tempfile

import bpy
import numpy as np
import OpenImageIO as oiio
from bpy.app.handlers import persistent
from bpy.props import (
    BoolProperty,
    EnumProperty,
    FloatProperty,
    IntProperty,
    PointerProperty,
    StringProperty,
)

_PREVIEW_NAME = "VHS Pass"
_LIBRARY_NAMES = {"win32": "rarvs_ffi.dll", "darwin": "librarvs_ffi.dylib"}
_IMAGE_SUFFIXES = (".png", ".jpg", ".jpeg", ".tif", ".tiff", ".exr", ".bmp", ".tga")

# State of the render in progress; None outside of renders.
_run = None


def _library_path():
    addon = bpy.context.preferences.addons.get(__package__)
    if addon and addon.preferences.library_path:
        return bpy.path.abspath(addon.preferences.library_path)
    name = _LIBRARY_NAMES.get(sys.platform, "librarvs_ffi.so")
    return os.path.join(os.path.dirname(__file__), "bin", name)


def _load_library():
    path = _library_path()
    if not os.path.isfile(path):
        raise RuntimeError(f"Native library not found: {path}")
    library = ctypes.CDLL(path)
    size_t, u32, pointer = ctypes.c_size_t, ctypes.c_uint32, ctypes.c_void_p
    library.vhs_processor_new_knobs.argtypes = [ctypes.c_char_p, size_t, u32, u32, pointer, size_t]
    library.vhs_processor_new_knobs.restype = pointer
    library.vhs_processor_free.argtypes = [pointer]
    library.vhs_processor_free.restype = None
    library.vhs_processor_last_error.argtypes = [pointer, pointer, size_t]
    library.vhs_processor_last_error.restype = size_t
    library.vhs_processor_process_rgba_f32.argtypes = [
        pointer, pointer, size_t, pointer, size_t, size_t, size_t, u32,
    ]
    library.vhs_processor_process_rgba_f32.restype = ctypes.c_int32
    return library


def _knobs(settings):
    overrides = ""
    if settings.params_path:
        with open(bpy.path.abspath(settings.params_path), encoding="utf-8-sig") as file:
            overrides = file.read()
    return json.dumps({
        "standard_index": int(settings.standard),
        "format_index": int(settings.tape_format),
        "wear": settings.wear,
        "noise": settings.noise,
        "shake": settings.shake,
        "fade": settings.fade,
        "seed": settings.seed,
        "overrides": overrides,
    }).encode("utf-8")


class _Processor:
    """One tape: state carries over from frame to frame."""

    def __init__(self, scene):
        self.library = _load_library()
        knobs = _knobs(scene.rarvs)
        fps_num = int(scene.render.fps) * 1000
        fps_den = max(1, int(round(scene.render.fps_base * 1000)))
        divisor = math.gcd(fps_num, fps_den)
        error = ctypes.create_string_buffer(1024)
        self.handle = self.library.vhs_processor_new_knobs(
            knobs, len(knobs), fps_num // divisor, fps_den // divisor, error, len(error)
        )
        if not self.handle:
            raise RuntimeError(error.value.decode("utf-8", errors="replace"))

    def process_file(self, source, destination):
        """Run one display-referred image file through the tape into a PNG."""
        pixels = _read_rgba(source)
        height, width = pixels.shape[:2]
        # The native side expects scene-linear light with a 2.2 transfer.
        linear = pixels.copy()
        linear[..., :3] = np.maximum(linear[..., :3], 0.0) ** 2.2
        output = np.empty_like(linear)
        status = self.library.vhs_processor_process_rgba_f32(
            self.handle,
            linear.ctypes.data, linear.size,
            output.ctypes.data, output.size,
            width, height,
            0,  # straight alpha, as stored in image files
        )
        if status != 0:
            error = ctypes.create_string_buffer(1024)
            self.library.vhs_processor_last_error(self.handle, error, len(error))
            raise RuntimeError(error.value.decode("utf-8", errors="replace") or f"status {status}")
        output[..., :3] = np.maximum(output[..., :3], 0.0) ** (1.0 / 2.2)
        _write_png(destination, output)

    def close(self):
        if self.handle:
            self.library.vhs_processor_free(self.handle)
            self.handle = None


def _read_rgba(path):
    image = oiio.ImageInput.open(path)
    if image is None:
        raise RuntimeError(f"Cannot read {path}: {oiio.geterror()}")
    try:
        pixels = image.read_image("float")
        is_exr = image.format_name() == "openexr"
    finally:
        image.close()
    if pixels is None:
        raise RuntimeError(f"Cannot read {path}")
    channels = pixels.shape[2]
    rgba = np.ones(pixels.shape[:2] + (4,), dtype=np.float32)
    rgba[..., :3] = pixels[..., :3] if channels >= 3 else pixels[..., :1]
    if channels in (2, 4):
        rgba[..., 3] = pixels[..., channels - 1]
    if is_exr:  # EXR is scene-linear; the other formats are display-encoded.
        rgba[..., :3] = np.maximum(rgba[..., :3], 0.0) ** (1.0 / 2.2)
    return rgba


def _write_png(path, rgba):
    height, width = rgba.shape[:2]
    image = oiio.ImageOutput.create(path)
    if image is None or not image.open(path, oiio.ImageSpec(width, height, 4, "uint16")):
        raise RuntimeError(f"Cannot write {path}: {oiio.geterror()}")
    try:
        # RGB is straight (not premultiplied); tell OIIO not to convert it.
        if not image.write_image(np.ascontiguousarray(np.clip(rgba, 0.0, 1.0))):
            raise RuntimeError(f"Cannot write {path}: {image.geterror()}")
    finally:
        image.close()


def _save_render_png(scene, path):
    """Save Render Result as the display would show it, then restore settings."""
    settings = scene.render.image_settings
    names = ["file_format", "color_mode", "color_depth", "compression"]
    if hasattr(settings, "media_type"):  # Blender 5.0+: set before file_format.
        names.insert(0, "media_type")
    previous = {name: getattr(settings, name) for name in names}
    try:
        if "media_type" in previous:
            settings.media_type = "IMAGE"
        settings.file_format = "PNG"
        settings.color_mode = "RGBA"
        settings.color_depth = "16"
        settings.compression = 0
        bpy.data.images["Render Result"].save_render(path, scene=scene)
    finally:
        for name, value in previous.items():
            try:
                setattr(settings, name, value)
            except (TypeError, ValueError):
                pass  # e.g. a depth the restored format does not offer


def _show_preview(path):
    """Load or refresh the preview image. Never removes data-blocks."""
    image = bpy.data.images.get(_PREVIEW_NAME)
    if image is None:
        image = bpy.data.images.load(path)
        image.name = _PREVIEW_NAME
    else:
        image.filepath = path
        image.reload()
    for window in bpy.context.window_manager.windows:
        for area in window.screen.areas:
            area.tag_redraw()


def _set_status(scene, message):
    scene.rarvs.status = message
    print(f"RARVS: {message}")


def _output_directory(scene):
    path = scene.rarvs.output_dir
    if not path or (path.startswith("//") and not bpy.data.filepath):  # unsaved file
        path = os.path.join(tempfile.gettempdir(), "rarvs")
    path = bpy.path.abspath(path)
    os.makedirs(path, exist_ok=True)
    return path


def _close_run():
    global _run
    if _run is not None:
        _run["processor"].close()
        _run = None


@persistent
def _render_init(scene, *_args):
    global _run
    _close_run()
    if not scene.rarvs.enabled:
        return
    try:
        _run = {"processor": _Processor(scene), "frame": None, "output": None, "count": 0}
    except Exception as error:
        _set_status(scene, str(error))


@persistent
def _render_post(scene, *_args):
    if _run is None:
        return
    try:
        frame = scene.frame_current
        # A gap or a jump is a different piece of tape.
        if _run["frame"] is not None and frame != _run["frame"] + scene.frame_step:
            _run["processor"].close()
            _run["processor"] = _Processor(scene)
        destination = os.path.join(_output_directory(scene), f"vhs_{frame:04d}.png")
        with tempfile.TemporaryDirectory(prefix="rarvs_") as folder:
            source = os.path.join(folder, "frame.png")
            _save_render_png(scene, source)
            _run["processor"].process_file(source, destination)
        _run.update(frame=frame, output=destination, count=_run["count"] + 1)
        _set_status(scene, f"Frame {frame} -> {destination}")
    except Exception as error:
        _set_status(scene, str(error))
        _close_run()


@persistent
def _render_finished(scene, *_args):
    output = _run["output"] if _run else None
    _close_run()
    if not output:
        return
    if bpy.app.background:
        _show_preview(output)
    else:  # Image data must be changed from the main thread.
        bpy.app.timers.register(lambda: _show_preview(output), first_interval=0.1)


class RARVS_Settings(bpy.types.PropertyGroup):
    enabled: BoolProperty(
        name="Apply to renders",
        description="Also write a VHS version of every rendered frame as PNG",
        default=False,
        # Keep the UI from editing the scene while the render handlers run.
        update=lambda self, context: setattr(context.scene.render, "use_lock_interface", True)
        if self.enabled else None,
    )
    standard: EnumProperty(name="TV standard", items=(("0", "NTSC", ""), ("1", "PAL", "")))
    tape_format: EnumProperty(
        name="Tape format",
        items=tuple(
            (str(index), name, "")
            for index, name in enumerate(
                ("VHS", "S-VHS", "Beta", "Super Beta", "Video8", "Hi8", "DV", "Digital8",
                 "Betacam", "Betacam SP", "U-matic", "U-matic SP", "1-inch Type C",
                 "Hi8 XR", "VHS-C", "S-VHS-C")
            )
        ),
    )
    wear: FloatProperty(name="Wear", min=0.0, max=100.0, subtype="PERCENTAGE")
    noise: FloatProperty(name="Noise", min=0.0, max=100.0, subtype="PERCENTAGE")
    shake: FloatProperty(name="Shake / tracking", min=0.0, max=100.0, subtype="PERCENTAGE")
    fade: FloatProperty(name="Colour fade", min=0.0, max=100.0, subtype="PERCENTAGE")
    seed: IntProperty(name="Seed", min=0)
    params_path: StringProperty(
        name="Params JSON",
        description="Optional RARVS parameter JSON; its values override the settings above",
        subtype="FILE_PATH",
    )
    output_dir: StringProperty(name="Output", subtype="DIR_PATH", default="//vhs_pass/")
    input_dir: StringProperty(
        name="Frames",
        description="Folder with already rendered frames, processed in file-name order",
        subtype="DIR_PATH",
    )
    status: StringProperty(name="Status")


class RARVS_Preferences(bpy.types.AddonPreferences):
    bl_idname = __package__

    library_path: StringProperty(
        name="Native library",
        description="Override the bundled rarvs_ffi library; blank uses the bundled one",
        subtype="FILE_PATH",
    )

    def draw(self, _context):
        self.layout.prop(self, "library_path")


class RARVS_OT_process_sequence(bpy.types.Operator):
    bl_idname = "rarvs.process_sequence"
    bl_label = "Process Image Sequence"
    bl_description = "Run the images in the Frames folder through the tape (Esc cancels)"

    def _start(self, context):
        scene = context.scene
        folder = bpy.path.abspath(scene.rarvs.input_dir)
        if not scene.rarvs.input_dir or not os.path.isdir(folder):
            raise RuntimeError("Choose the folder that holds the frames")
        output = _output_directory(scene)
        if os.path.samefile(folder, output):
            raise RuntimeError("Frames and Output must be different folders")
        names = sorted(n for n in os.listdir(folder) if n.lower().endswith(_IMAGE_SUFFIXES))
        if not names:
            raise RuntimeError("No images in the Frames folder")
        self.jobs = [
            (os.path.join(folder, name), os.path.join(output, os.path.splitext(name)[0] + ".png"))
            for name in names
        ]
        self.index = 0
        self.processor = _Processor(scene)

    def _step(self, context):
        source, destination = self.jobs[self.index]
        self.processor.process_file(source, destination)
        self.index += 1
        _set_status(context.scene, f"Processed {self.index} / {len(self.jobs)}")

    def _finish(self, context, result):
        self.processor.close()
        if self.index:
            _show_preview(self.jobs[self.index - 1][1])
        if getattr(self, "timer", None):
            context.window_manager.event_timer_remove(self.timer)
            self.timer = None
        return result

    def _fail(self, context, error):
        _set_status(context.scene, str(error))
        self.report({"ERROR"}, str(error))

    def execute(self, context):
        """Blocking run, used from scripts and background mode."""
        try:
            self._start(context)
        except Exception as error:
            self._fail(context, error)
            return {"CANCELLED"}
        try:
            while self.index < len(self.jobs):
                self._step(context)
        except Exception as error:
            self._fail(context, error)
            return self._finish(context, {"CANCELLED"})
        return self._finish(context, {"FINISHED"})

    def invoke(self, context, _event):
        try:
            self._start(context)
        except Exception as error:
            self._fail(context, error)
            return {"CANCELLED"}
        self.timer = context.window_manager.event_timer_add(0.01, window=context.window)
        context.window_manager.modal_handler_add(self)
        return {"RUNNING_MODAL"}

    def modal(self, context, event):
        if event.type == "ESC":
            return self._finish(context, {"CANCELLED"})
        if event.type != "TIMER":
            return {"PASS_THROUGH"}
        try:
            self._step(context)
        except Exception as error:
            self._fail(context, error)
            return self._finish(context, {"CANCELLED"})
        for area in context.screen.areas:
            area.tag_redraw()
        if self.index >= len(self.jobs):
            return self._finish(context, {"FINISHED"})
        return {"RUNNING_MODAL"}

    def cancel(self, context):
        self._finish(context, None)


class RARVS_PT_render(bpy.types.Panel):
    bl_label = "RARVS VHS"
    bl_space_type = "PROPERTIES"
    bl_region_type = "WINDOW"
    bl_context = "render"

    def draw_header(self, context):
        self.layout.prop(context.scene.rarvs, "enabled", text="")

    def draw(self, context):
        settings = context.scene.rarvs
        layout = self.layout
        layout.use_property_split = True
        layout.use_property_decorate = False
        for name in ("standard", "tape_format"):
            layout.prop(settings, name)
        column = layout.column(align=True)
        for name in ("wear", "noise", "shake", "fade"):
            column.prop(settings, name, slider=True)
        for name in ("seed", "params_path", "output_dir"):
            layout.prop(settings, name)
        layout.separator()
        layout.prop(settings, "input_dir")
        layout.operator(RARVS_OT_process_sequence.bl_idname, icon="RENDER_ANIMATION")
        if settings.status:
            layout.label(text=settings.status, icon="INFO")


_CLASSES = (RARVS_Settings, RARVS_Preferences, RARVS_OT_process_sequence, RARVS_PT_render)
_HANDLERS = (
    ("render_init", _render_init),
    ("render_post", _render_post),
    ("render_complete", _render_finished),
    ("render_cancel", _render_finished),
)


def register():
    for cls in _CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.rarvs = PointerProperty(type=RARVS_Settings)
    for name, callback in _HANDLERS:
        getattr(bpy.app.handlers, name).append(callback)


def unregister():
    _close_run()
    for name, callback in _HANDLERS:
        handlers = getattr(bpy.app.handlers, name)
        if callback in handlers:
            handlers.remove(callback)
    del bpy.types.Scene.rarvs
    for cls in reversed(_CLASSES):
        bpy.utils.unregister_class(cls)
