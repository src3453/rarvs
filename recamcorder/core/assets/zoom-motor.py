"""Takes the zoom motor out of a recording of a camcorder for src/mic.rs.

  uv run --no-project --with numpy --with scipy python recamcorder/core/assets/zoom-motor.py

zoom_motor_source.wav was recorded by the camcorder's own microphone: faint, in
a noisy room, with the motor running from 0.2 to 1.7 s. What is heard before
and after it is the noise that is taken away. Writes zoom_motor.raw: 48 kHz,
16 bits, mono, only the part where the motor runs evenly.
"""
from pathlib import Path

import numpy as np
from scipy.io import wavfile
from scipy.ndimage import gaussian_filter, uniform_filter1d
from scipy.signal import istft, stft

here = Path(__file__).parent
FS = 48000
QUIET = (0.0, 0.10), (1.78, 1.88)
RUNNING = 0.27, 1.68
SIZE, HOP = 2048, 512

fs, x = wavfile.read(here / "zoom_motor_source.wav")
assert fs == FS
# Both channels hear the same motor, but not the same noise.
x = x.mean(1) / 32768

f, t, z = stft(x, FS, nperseg=SIZE, noverlap=SIZE - HOP)
power = np.abs(z) ** 2
quiet = np.any([(t >= a + 0.02) & (t <= b - 0.02) for a, b in QUIET], axis=0)
# There is little of it, so neighbouring frequencies are averaged too.
noise = uniform_filter1d(power[:, quiet].mean(1), 9)[:, None]
# Smoothed a little, or single points left over would ring.
gain = 1 - 1.6 * noise / np.maximum(gaussian_filter(power, (1.0, 1.5)), 1e-20)
gain = gaussian_filter(np.clip(gain, 0.05, 1), (0.7, 0.7))
# Below this there is only the room.
gain *= (1 / (1 + (300 / np.maximum(f, 1)) ** 10))[:, None]


def peaking(hz, q, db):
    """Response of Biquad::peaking_at."""
    w0, a = 2 * np.pi * hz / FS, 10 ** (db / 40)
    alpha, u = np.sin(w0) / (2 * q), np.exp(-2j * np.pi * f / FS)
    return np.abs((1 + alpha * a - 2 * np.cos(w0) * u + (1 - alpha * a) * u * u)
                  / (1 + alpha / a - 2 * np.cos(w0) * u + (1 - alpha / a) * u * u))


# The recording went through a microphone already; undo the colour that
# src/mic.rs is going to add (`tone`).
gain /= (peaking(420, 0.8, -3) * peaking(3300, 1.3, 7))[:, None]

_, y = istft(z * gain, FS, nperseg=SIZE, noverlap=SIZE - HOP)
y = y[int(RUNNING[0] * FS):int(RUNNING[1] * FS)]
# Even out slow changes of the level; the fast ones belong to the gears.
level = np.sqrt(uniform_filter1d(y ** 2, int(0.25 * FS), mode="nearest"))
y = y / level
y *= 0.98 / np.abs(y).max()
(here / "zoom_motor.raw").write_bytes((y * 32767).round().astype("<i2").tobytes())
print(f"{len(y) / FS:.2f} s, rms {np.sqrt((y ** 2).mean()):.3f}")
