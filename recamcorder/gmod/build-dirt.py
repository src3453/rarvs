"""Builds the dirt on the lens (materials/recamcorder/dirt.vtf) from two scans.

    uv run --no-project --with numpy --with opencv-python-headless python recamcorder/gmod/build-dirt.py <folder>

<folder> holds the zip files Fingerprints002_1K-JPG.zip (https://ambientcg.com/a/Fingerprints002)
and SurfaceImperfections013_1K-JPG.zip (https://ambientcg.com/a/SurfaceImperfections013),
both from ambientCG.com under CC0 1.0. Red is grease, green is dust and scratches.
"""
import struct
import sys
import zipfile
from pathlib import Path

import cv2
import numpy as np

SIZE = 512
here = Path(__file__).parent


def scan(name):
    with zipfile.ZipFile(Path(sys.argv[1]) / f"{name}_1K-JPG.zip") as z:
        data = z.read(f"{name}_1K-JPG_Opacity.jpg")
    picture = cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_GRAYSCALE)
    return cv2.resize(picture, (SIZE, SIZE), interpolation=cv2.INTER_AREA) / 255


# Somebody has wiped the lens: grease is left in some places. Waves that fit the
# tile keep it seamless.
rng = np.random.default_rng(4)
y, x = np.mgrid[:SIZE, :SIZE] / SIZE * 2 * np.pi
left = sum(rng.uniform(0.5, 1) / np.hypot(i, j) * np.sin(i * x + j * y + rng.uniform(0, 7))
           for i in range(-3, 4) for j in range(4) if (i, j) != (0, 0) and (j > 0 or i > 0))
left = np.clip((left - np.percentile(left, 45)) / (np.percentile(left, 90) - np.percentile(left, 45)), 0, 1)
grease = np.clip(scan("Fingerprints002") / 0.65, 0, 1) * left
# The lowest values of this scan are its ground.
dust = np.clip((scan("SurfaceImperfections013") - 0.12) / 0.6, 0, 1)
picture = np.dstack([grease * 0, dust, grease, np.ones_like(dust)])  # BGRA

levels = [picture]
while levels[-1].shape[0] > 1:
    p = levels[-1]
    levels.append((p[::2, ::2] + p[1::2, ::2] + p[::2, 1::2] + p[1::2, 1::2]) / 4)
# Trilinear, no reduced quality; 8 bits of alpha. The smallest level comes first.
head = struct.pack("<4s3I2HI2H4x3f4xfIBiBBH", b"VTF\0", 7, 2, 80, SIZE, SIZE, 2 | 0x200 | 0x2000, 1, 0,
                   0.2, 0.2, 0.2, 1.0, 12, len(levels), -1, 0, 0, 1)
target = here / "addon/materials/recamcorder/dirt.vtf"
target.write_bytes(head.ljust(80, b"\0") + b"".join((p * 255).round().astype("u1").tobytes() for p in reversed(levels)))
print(f"{target.name}: {target.stat().st_size} bytes, grease {grease.mean():.3f}, dust {dust.mean():.3f}")
