"""Convert model/camcorder.glb into the Source model of the camcorder.

    uv run --no-project --with numpy python recamcorder/gmod/build-model.py [Garry's Mod folder]

Uses studiomdl.exe of the game. Writes addon/models/recamcorder and
addon/materials/models/recamcorder.
"""
import json
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

here = Path(__file__).parent
game = Path(sys.argv[1] if len(sys.argv) > 1 else r"C:\Program Files (x86)\Steam\steamapps\common\GarrysMod")

# The source is in centimetres. Larger than life, like the hands of the players.
# recam_hold.lua has the same numbers.
SCALE = 1.35 / 2.54
ORIGIN = np.array([0.2, 1.7, 0.0])
# Room for a hand under the strap, which starts at the side of the body.
STRAP_FROM, STRAP_WIDER = -2.72, 2.6
GLASS, LENS = 8, 9  # materials of the source

data = (here / "model/camcorder.glb").read_bytes()
size, = struct.unpack_from("<I", data, 12)
gltf, blob = json.loads(data[20:20 + size]), data[28 + size:]


def accessor(index):
    a = gltf["accessors"][index]
    view = gltf["bufferViews"][a["bufferView"]]
    kind = {5121: "u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}[a["componentType"]]
    width = {"SCALAR": 1, "VEC2": 2, "VEC3": 3}[a["type"]]
    offset = view.get("byteOffset", 0) + a.get("byteOffset", 0)
    return np.frombuffer(blob, kind, a["count"] * width, offset).reshape(-1, width)


def rotation(q):
    x, y, z, w = q
    return np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                     [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                     [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])


def source_axes(v):
    """glTF: x left, y up, z forward. Source: x forward, y left, z up."""
    return v[:, [2, 0, 1]]


def triangles():
    for node in gltf["nodes"]:
        turn = rotation(node.get("rotation", [0, 0, 0, 1]))
        scale = np.array(node.get("scale", [1, 1, 1]))
        for part in gltf["meshes"][node["mesh"]]["primitives"]:
            # The front glass would need a pass of its own; the lens behind it shines instead.
            if part["material"] == GLASS:
                continue
            at = (accessor(part["attributes"]["POSITION"]) * scale) @ turn.T + node.get("translation", [0, 0, 0])
            normal = (accessor(part["attributes"]["NORMAL"]) / scale) @ turn.T
            if node["name"] == "CamStrap":
                at[:, 0] = STRAP_FROM + (at[:, 0] - STRAP_FROM) * STRAP_WIDER
                normal[:, 0] /= STRAP_WIDER
            normal /= np.linalg.norm(normal, axis=1)[:, None] + 1e-9
            yield (part["material"], source_axes((at - ORIGIN) * SCALE), source_axes(normal),
                   accessor(part["indices"]).reshape(-1, 3))


HEAD = 'version 1\nnodes\n0 "camcorder" -1\nend\nskeleton\ntime 0\n0 0 0 0 0 0 0\nend\n'


def vertex(at, normal, uv):
    return "0 " + " ".join(f"{v:.5f}" for v in (*at, *normal, *uv)) + "\n"


def reference():
    out = [HEAD, "triangles\n"]
    for material, at, normal, faces in triangles():
        # One cell of the palette per material.
        uv = ((material % 4 + 0.5) / 4, 1 - (material // 4 + 0.5) / 4)
        for face in faces:
            out.append("camcorder_lens\n" if material == LENS else "camcorder\n")
            out += [vertex(at[i], normal[i], uv) for i in face]
    return "".join(out) + "end\n"


def boxes(*corners):
    out = [HEAD, "triangles\n"]
    for low, high in corners:
        low, high = (source_axes((np.array([c]) - ORIGIN) * SCALE)[0] for c in (low, high))
        middle = (low + high) / 2
        for axis in range(3):
            for side in (0, 1):
                a, b = (axis + 1) % 3, (axis + 2) % 3
                quad = []
                for i, j in ((0, 0), (1, 0), (1, 1), (0, 1)):
                    p = np.zeros(3)
                    p[axis], p[a], p[b] = (low, high)[side][axis], (low, high)[i][a], (low, high)[j][b]
                    quad.append(p)
                if not side:
                    quad.reverse()
                for tri in ((0, 1, 2), (0, 2, 3)):
                    out.append("camcorder\n")
                    for i in tri:
                        n = quad[i] - middle
                        out.append(vertex(quad[i], n / np.linalg.norm(n), (0, 0)))
    return "".join(out) + "end\n"


def vtf(path, pixels, flags):
    """An uncompressed BGRA8888 texture without mipmaps."""
    height, width, _ = pixels.shape
    head = struct.pack("<4s3I2HI2H4x3f4xfIBiBBH", b"VTF\0", 7, 2, 80, width, height, flags | 0x2300, 1, 0,
                       0.2, 0.2, 0.2, 1.0, 12, 1, -1, 0, 0, 1)
    path.write_bytes(head.ljust(80, b"\0") + pixels[..., [2, 1, 0, 3]].astype("u1").tobytes())


def palette():
    out = np.zeros((64, 64, 4))
    for i, material in enumerate(gltf["materials"]):
        pbr = material["pbrMetallicRoughness"]
        linear = np.array(pbr["baseColorFactor"][:3])
        srgb = np.where(linear < 0.0031308, linear * 12.92, 1.055 * linear ** (1 / 2.4) - 0.055)
        cell = out[i // 4 * 16:i // 4 * 16 + 16, i % 4 * 16:i % 4 * 16 + 16]
        cell[..., :3] = srgb * 255
        # The alpha channel is how much it shines.
        cell[..., 3] = 255 * (1 - pbr.get("roughnessFactor", 1)) ** 1.5
    return out.round()


materials = here / "addon/materials/models/recamcorder"
models = here / "addon/models/recamcorder"
materials.mkdir(parents=True, exist_ok=True)
models.mkdir(parents=True, exist_ok=True)

vtf(materials / "camcorder.vtf", palette(), 1)
vtf(materials / "flat.vtf", np.full((4, 4, 4), (128, 128, 255, 255)), 0x80)
(materials / "camcorder.vmt").write_text('''"VertexLitGeneric"
{
    $basetexture "models/recamcorder/camcorder"
    $bumpmap "models/recamcorder/flat"
    $phong 1
    $phongexponent 22
    $phongboost 1.5
    $phongfresnelranges "[0.3 0.6 1]"
    $basemapalphaphongmask 1
}
''')
(materials / "camcorder_lens.vmt").write_text('''"VertexLitGeneric"
{
    $basetexture "models/recamcorder/camcorder"
    $envmap "env_cubemap"
    $envmaptint "[0.35 0.32 0.45]"
}
''')

with tempfile.TemporaryDirectory() as folder:
    folder = Path(folder)
    # A game folder of its own, so that nothing is written into the real one.
    (folder / "gameinfo.txt").write_text(
        '"GameInfo"\n{\n game "x"\n FileSystem\n {\n  SteamAppId 4000\n  SearchPaths\n  {\n   Game |gameinfo_path|.\n  }\n }\n}\n')
    (folder / "body.smd").write_text(reference())
    (folder / "idle.smd").write_text(HEAD)
    (folder / "physics.smd").write_text(boxes(((-2.8, -1.7, -7.2), (2.8, 5.0, 6.4)), ((3.0, -1.6, 2.5), (12.4, 3.4, 4.1))))
    (folder / "camcorder.qc").write_text('''$modelname "recamcorder/camcorder.mdl"
$origin 0 0 0 -90
$body body "body.smd"
$cdmaterials "models/recamcorder/"
$surfaceprop "plastic"
$sequence idle "idle.smd"
$collisionmodel "physics.smd" { $mass 2 $concave }
''')
    run = subprocess.run([str(game / "bin/studiomdl.exe"), "-game", str(folder), "-nop4", "-nox360", str(folder / "camcorder.qc")],
                         capture_output=True, text=True, errors="replace", cwd=game / "bin", timeout=100)
    made = list((folder / "models/recamcorder").glob("camcorder.*"))
    if not any(f.suffix == ".mdl" for f in made):
        raise SystemExit(run.stdout + run.stderr)
    print("\n".join(line for line in run.stdout.splitlines() if "ERROR" in line or "WARNING" in line))
    for f in made:
        if f.suffix == ".mdl" or f.name.endswith((".vvd", ".phy", ".dx90.vtx")):
            shutil.copy(f, models / f.name)
            print(f.name, f.stat().st_size)
box = struct.unpack_from("<6f", (models / "camcorder.mdl").read_bytes(), 104)
print("hull", [round(v, 2) for v in box])
