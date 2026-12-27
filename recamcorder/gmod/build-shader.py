"""Compiles the shaders of shaders/ into the add-ons (addon/ and ssao/), in Source's .vcs format.

  python recamcorder/gmod/build-shader.py

Uses the compiler that comes with Windows. The game keeps a shader by its name
for as long as it runs; count its version up (below and in the .vmt) if the
constants or textures of the shader change.
"""
import ctypes
import lzma
import struct
import zlib
from ctypes import byref, c_char_p, c_size_t, c_void_p
from pathlib import Path

here = Path(__file__).parent
compiler = ctypes.WinDLL("d3dcompiler_47")


def content(blob):
    """ID3DBlob: GetBufferPointer and GetBufferSize follow IUnknown."""
    table = ctypes.cast(ctypes.cast(blob, ctypes.POINTER(c_void_p))[0], ctypes.POINTER(c_void_p))
    pointer = ctypes.WINFUNCTYPE(c_void_p, c_void_p)(table[3])(blob)
    size = ctypes.WINFUNCTYPE(c_size_t, c_void_p)(table[4])(blob)
    return ctypes.string_at(pointer, size)


def build(name, version, entry, profile, out=None, addon="addon"):
    source = (here / f"shaders/{name}.hlsl").read_bytes()
    code, errors = c_void_p(), c_void_p()
    result = compiler.D3DCompile(source, c_size_t(len(source)), c_char_p(name.encode()), None, None,
                                 c_char_p(entry), c_char_p(profile), 1 << 15, 0, byref(code), byref(errors))
    if errors:
        print(content(errors).decode())
    if result:
        raise SystemExit("the shader was not compiled")
    shader = content(code)

    # One combo: its number, its size and the code, in Source's LZMA wrapper.
    # The loader of the game does not take blocks that are not compressed.
    plain = struct.pack("<II", 0, len(shader)) + shader
    packed = lzma.compress(plain, lzma.FORMAT_ALONE, filters=[{"id": lzma.FILTER_LZMA1, "dict_size": 1 << 16}])
    # The 5 bytes of settings, then the size (8 bytes) that the wrapper has itself.
    block = struct.pack("<4sII", b"LZMA", len(plain), len(packed) - 13) + packed[:5] + packed[13:]
    start = 48
    end = start + 4 + len(block) + 4  # with the end mark
    header = struct.pack("<7I", 6, 1, 1, 0, 0, 2, zlib.crc32(source))
    index = struct.pack("<5I", 0, start, 0xFFFFFFFF, end, 0)
    target = here / f"{addon}/shaders/fxc/{out or name}_v{version}_{profile.decode()[:2]}30.vcs"
    target.write_bytes(header + index + struct.pack("<I", 0x40000000 | len(block)) + block + b"\xff" * 4)
    print(f"{target.name}: {len(shader)} bytes")


build("recam_focus", 5, b"main", b"ps_3_0")
build("recam_night", 1, b"main", b"ps_3_0")
build("recam_lens", 5, b"main", b"ps_3_0")
build("recam_dirt", 1, b"main", b"ps_3_0")
build("recam_flare", 2, b"main", b"ps_3_0")
build("recam_glow", 4, b"main", b"ps_3_0")
build("recam_noise", 1, b"main", b"ps_3_0")
build("recam_motion_data", 1, b"main", b"ps_3_0")
build("recam_motion", 1, b"main", b"ps_3_0")
build("recam_motion_tile", 1, b"main", b"ps_3_0")
build("recam_motion_blur", 5, b"main", b"ps_3_0")
# The game's own vertex shader is vs_2_0, which draws nothing with ps_3_0.
# All materials use this one.
build("recam_focus", 1, b"vertex", b"vs_3_0")

# The shade and the light between surfaces, an add-on of its own.
build("recam_ssao_normal", 1, b"main", b"ps_3_0", addon="ssao")
build("recam_ssao", 1, b"main", b"ps_3_0", addon="ssao")
build("recam_ssao", 1, b"light", b"ps_3_0", "recam_ssao_light", addon="ssao")
build("recam_ssao_blur", 1, b"main", b"ps_3_0", addon="ssao")
build("recam_ssao_mix", 1, b"main", b"ps_3_0", addon="ssao")
build("recam_focus", 1, b"vertex", b"vs_3_0", "recam_ssao", addon="ssao")
