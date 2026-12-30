"""撮った素材をつなぎ、テロップと音を重ね、RARVS の VHS に通して 1 本に仕上げる。

    python finish.py source    映像をつないで、テープに録画する絵 (out/source.rgb) を作る
    python finish.py sound     曲と部屋の音を混ぜて、テープの音の劣化を掛ける (out/sound.wav)
    python finish.py tape      VHS に通して書き出す (out/revhs-teaser2-master.mkv)
"""
import json, os, subprocess, sys
from pathlib import Path
import numpy as np
from scipy.io import wavfile
from scipy.signal import fftconvolve, butter, sosfilt

HERE = Path(__file__).resolve().parent
OUT = HERE / "out"
HOST = HERE / "../host/assets/music"
WEB = HERE / "../web/src/assets"
TOOL = HERE / "../../target/teaser/release/revhs-teaser2.exe"
RATE = 48000
FPS = 60000 / 1001
board = json.loads(subprocess.run(
    ["node", "--input-type=module", "-e", f"import * as t from {json.dumps((HERE / 'takes.js').as_uri())}; console.log(JSON.stringify({{BAR1:t.BAR1,BAR2:t.BAR2,LAMP:t.LAMP,INSERT:t.INSERT,PLAY:t.PLAY,MAIN:t.MAIN,END:t.END,SPEED:t.SPEED,FEATURES:t.FEATURES}}))"],
    capture_output=True, text=True, check=True).stdout)
B1, B2, LAMP, INSERT, PLAY, MAIN, END, SPEED = (board[k] for k in ("BAR1", "BAR2", "LAMP", "INSERT", "PLAY", "MAIN", "END", "SPEED"))
FEATURES = board["FEATURES"]
FEATURE = B2 * SPEED
# テープが走り始めるまでの青い画面、早送りの終わり、止めるところ、全体の長さ (どれも仕上がりの秒)
LEAD = 0.5
CUE = LEAD + MAIN
RESUME = CUE + len(FEATURES) * B2
STOP = RESUME + END + 0.6
TOTAL = STOP + 1.2


def source():
    # それぞれの撮影を、ちょうどの長さに切ってつなぐ
    clips = [("main", MAIN)] + [(f, FEATURE) for f in FEATURES] + [("end", END + 2.4)]
    jobs = []
    for name, seconds in clips:
        frames = round(seconds * FPS)
        # 部屋は暗いので、テレビ番組のように少し持ち上げてから録画する
        gamma = f"if(lt(t,{LAMP}),1.55,1.27)" if name == "main" else {"wallbox": "1.65", "youtube": "1.45"}.get(name, "1.27")
        fade = ",fade=t=in:st=0.3:d=2.6" if name == "main" else ""
        graph = (f"[0:v]eq=gamma='{gamma}':saturation=1.12:eval=frame{fade},scale=754:480:flags=area,format=gbrp[r];"
                 f"[1:v]scale=754:480:flags=area,format=gbrap[t];[r][t]overlay=format=gbrp,format=rgb24[v]")
        jobs.append(subprocess.Popen(["ffmpeg", "-y", "-v", "error", "-i", OUT / name / "room.mkv", "-i", OUT / f"telop-{name}.mkv",
                                      "-filter_complex", graph, "-map", "[v]", "-frames:v", str(frames), "-f", "rawvideo", OUT / f"clip-{name}.rgb"]))
    for j in jobs:
        assert j.wait() == 0
    with open(OUT / "source.rgb", "wb") as o:
        for name, seconds in clips:
            p = OUT / f"clip-{name}.rgb"
            got = p.stat().st_size // (754 * 480 * 3)
            print(name, got, round(seconds * FPS))
            with open(p, "rb") as f:
                while b := f.read(1 << 26):
                    o.write(b)
            p.unlink()


def song(name):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", HOST / f"{name}.mp3", "-ar", str(RATE), "-ac", "2", "-f", "f32le", "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.float32).reshape(-1, 2)


def ramp(n, points):
    """[(秒, 音量), …] を直線でつなぐ"""
    t = np.arange(n) / RATE
    return np.interp(t, [p[0] for p in points], [p[1] for p in points])[:, None]


def ir(name):
    rate, x = wavfile.read(WEB / name)
    x = x.astype(np.float64) / (np.iinfo(x.dtype).max if x.dtype.kind == "i" else 1)
    x = x if x.ndim == 2 else np.stack([x, x], 1)
    return x


def convolve(x, h):
    return np.stack([fftconvolve(x[:, c], h[:, c])[: len(x)] for c in (0, 1)], 1)


def place(out, x, at, gain=1.0):
    i = round(at * RATE)
    n = min(len(x), len(out) - i)
    out[i : i + n] += x[:n] * gain


def sound():
    n = round(TOTAL * RATE)
    mix = np.zeros((n, 2))
    # 前半: 灯りがつく瞬間に、曲が静かな前奏から一気に開く (曲の 24.0 秒)
    a = song("airways").astype(np.float64)
    start = 24.0 - LAMP
    cutoff = INSERT + 0.98
    part = a[round(start * RATE) : round((start + cutoff + 1.2) * RATE)].copy()
    part *= ramp(len(part), [(0, 0), (0.4, 0), (3.0, 1.9), (LAMP - 0.02, 1.9), (LAMP, 0.95), (cutoff, 0.95), (cutoff + 0.05, 0)])
    room = ir("room-ir.wav")
    tail = convolve(part, room)
    place(mix, part, LEAD)
    place(mix, tail, LEAD, 0.22)
    # 後半: テープの絵が出る瞬間に曲が開く (15.16 秒)。はじめの 1 小節はテレビのスピーカーから、そのあと前に出る
    h = song("haircomb-disco").astype(np.float64)
    length = (LEAD + PLAY, RESUME + END)
    first = 8 * B2
    part = h[round(first * RATE) : round((first + length[1] - length[0] + 0.05) * RATE)].copy()
    speaker = convolve(part, ir("tv-speaker-ir.wav"))
    speaker *= np.sqrt((part[: RATE * 2] ** 2).mean() / (speaker[: RATE * 2] ** 2).mean())
    far = speaker * 0.62 + convolve(speaker, room) * 0.12
    k = ramp(len(part), [(0, 0), (1.5 * B2, 0), (2 * B2, 1), (999, 1)])
    part = part * k + far * (1 - k)
    # 早送りのあいだは、少しだけ痩せさせる
    thin = sosfilt(butter(2, 260, "high", fs=RATE, output="sos"), part, axis=0)
    c, r = CUE - length[0], RESUME - length[0]
    k = ramp(len(part), [(0, 0), (c, 0), (c + 0.06, 0.75), (r - 0.06, 0.75), (r, 0), (999, 0)])
    part = part * (1 - k) + thin * k
    end = len(part) / RATE
    part *= ramp(len(part), [(0, 0.0), (0.02, 0.9), (end - 0.05, 0.9), (end, 0)])
    place(mix, part, length[0])
    place(mix, convolve(np.vstack([part, np.zeros((RATE * 2, 2))]), room), length[0], 0.05)
    # 部屋の音: ひも、ボタン、テープ、機構。曲に埋もれないように持ち上げる
    read = lambda p: np.fromfile(OUT / p, np.float32).reshape(-1, 2).astype(np.float64)
    main = read("main/room.f32")[: round(MAIN * RATE)]
    main *= ramp(len(main), [(0, 2.2), (INSERT + 0.8, 2.2), (INSERT + 1.0, 3.0), (PLAY - 0.05, 3.0), (PLAY + 0.6, 0.7), (999, 0.7)])
    place(mix, main, LEAD)
    tv = read("main/tv.f32")[: round((PLAY - 0.1) * RATE)] - 0
    room_only = read("main/room.f32")[: len(tv)]
    # tv.f32 には操作音も入っているので、差し引いてテレビの音だけにする
    air = tv - room_only
    air *= ramp(len(air), [(0, 0.8), (INSERT, 0.8), (INSERT + 0.6, 0), (999, 0)])
    place(mix, air, LEAD, 0.45)
    last = read("end/room.f32")[: round((END + 0.6) * RATE)]
    last *= ramp(len(last), [(0, 0.5), (END - 0.9, 0.5), (END - 0.8, 2.4), (999, 2.4)])
    place(mix, last, RESUME)
    # デッキの早送りの音と、止まる音
    deck = HERE / "../../crates/rarvs-decksound/assets"
    def shot(name):
        raw = subprocess.run(["ffmpeg", "-v", "error", "-i", deck / name, "-ar", str(RATE), "-ac", "2", "-f", "f32le", "-"], capture_output=True, check=True).stdout
        return np.frombuffer(raw, np.float32).reshape(-1, 2).astype(np.float64)
    whirr = shot("search.wav")
    want = round((RESUME - CUE) * RATE)
    whirr = np.tile(whirr, (want // len(whirr) + 1, 1))[:want]
    whirr *= 0.035 / np.sqrt((whirr**2).mean()) * ramp(want, [(0, 0), (0.25, 1), (want / RATE - 0.15, 1), (want / RATE, 0)])
    place(mix, whirr, CUE)
    for at, name in [(LEAD - 0.12, "mode_clunk_1.wav"), (CUE - 0.03, "mode_clunk_2.wav"), (RESUME - 0.03, "mode_clunk_3.wav"), (STOP - 0.03, "mode_clunk_1.wav")]:
        x = shot(name)
        place(mix, x, at, 0.22 / np.abs(x).max())
    peak = np.abs(mix).max()
    print("最大", round(20 * np.log10(peak), 1), "dB")
    mix *= 10 ** (-2 / 20) / peak  # マスターなので、歪ませずに余裕を残す
    done = subprocess.run([TOOL, "sound"], input=mix.astype("<f4").tobytes(), capture_output=True, check=True).stdout
    x = np.frombuffer(done, "<f4").reshape(-1, 2)[:n]
    wavfile.write(OUT / "sound.wav", RATE, x)


def tape():
    osd = json.loads(subprocess.run(["node", HERE / "osd.mjs"], capture_output=True, encoding="utf-8", check=True).stdout)
    # 早送りの加速で遅れるぶんを足して、小節の頭で場面が変わるようにする
    plan = {
        "seconds": TOTAL, "wear": 7, "noise": 3.5, "shake": 6, "fade": 3, "tracking": 0.75, "search": SPEED,
        # ノイズバーを「早送り」の字とテロップのあいだへ寄せ、バーの下の色のずれは早めに戻す
        "bars": 0.45, "overrides": {"tbc": {"enabled": True}, "tape": {"chroma_lock_lines": 4}, "osd": osd},
        "events": [[0, "stop"], [LEAD, "play"], [CUE, "cue"], [RESUME, "play"], [STOP, "stop"]],
        "seeks": [[LEAD, 0], [CUE + 0.2, MAIN + 0.2 * SPEED], [RESUME, MAIN + len(FEATURES) * FEATURE]],
    }
    (OUT / "plan.json").write_text(json.dumps(plan))
    vhs = subprocess.Popen([TOOL, "tape", OUT / "source.rgb", OUT / "plan.json", OUT / "positions.json"], stdout=subprocess.PIPE)
    # 可逆のマスター。画素は VHS の出力のままで、4:3 に見せる画素の縦横比だけを書き添える
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgb0", "-s", "754x480", "-r", "60000/1001", "-i", "-", "-i", OUT / "sound.wav",
                    "-vf", "setsar=320/377:max=1000,setfield=prog", "-c:v", "ffv1", "-level", "3", "-g", "1", "-slices", "16", "-slicecrc", "1", "-pix_fmt", "bgr0",
                    "-color_primaries", "bt709", "-color_trc", "bt709", "-c:a", "pcm_s24le", "-metadata:s:a:0", "language=und", OUT / "revhs-teaser2-master.mkv"],
                   stdin=vhs.stdout, check=True)
    assert vhs.wait() == 0


print(f"早送り {CUE:.2f}  再生 {RESUME:.2f}  停止 {STOP:.2f}  全体 {TOTAL:.2f} 秒")
for step in sys.argv[1:] or ["source", "sound", "tape"]:
    globals()[step]()
