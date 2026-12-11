// 全ラスタ (帰線区間込み) のライン構造。rarvs-core の raster.rs の移植。
//
// ライン番号は 1 始まりのフレーム内の番号 (NTSC 1..=525、PAL 1..=625)。
// 各フィールドのバッファは垂直同期の後から始まり、次のフィールドの等化パルス・垂直同期を末尾に含む。
module raster;

import timing;

/// 半ラインごとの同期パルス
public static const int PULSE_NONE = 0;
public static const int PULSE_HSYNC = 1;
public static const int PULSE_EQUALIZING = 2;
public static const int PULSE_BROAD = 3;

/// ラインの映像区間
public static const int VIDEO_NONE = 0;
public static const int VIDEO_FULL = 1;
/// ラインの前半だけ映像 (NTSC 263、PAL 623)
public static const int VIDEO_FIRST_HALF = 2;
/// ラインの後半だけ映像 (PAL 23)
public static const int VIDEO_SECOND_HALF = 3;

public struct LineDesc
{
    /// フレーム内のライン番号 (1 始まり)
    public int number;
    /// 前半・後半の同期パルス
    public int half0;
    public int half1;
    public int video;
    /// カラーバーストがある
    public bool burst;
    /// 映像の入るフレーム画像の行 (なければ -1)
    public int imageRow;

    public bool hasHsync() { return half0 == PULSE_HSYNC; }

    /// 映像区間 [x, y) [サンプル]。映像がなければ (0, 0)
    public int2 videoSpan(Standard s)
    {
        int mid = halfVideoSplit(s);
        if (video == VIDEO_FULL)
            return int2(s.activeStart, s.activeEnd());
        if (video == VIDEO_FIRST_HALF)
        {
            // 半ラインの映像は中央の等化パルスの手前 (フロントポーチ 1.5 µs) で終わる
            int end = int(float(s.lineSamples) * 0.5 - 1.5e-6 * s.fs);
            return int2(s.activeStart, min(end, mid));
        }
        if (video == VIDEO_SECOND_HALF)
            return int2(mid, s.activeEnd());
        return int2(0, 0);
    }
}

/// 後半だけ映像のライン (PAL 23) の映像の開始位置。WSS と重ならない位置にする
int halfVideoSplit(Standard s)
{
    int mid = s.activeStart + s.activeWidth / 2;
    return s.pal ? max(int(38.5e-6 * s.fs), mid) : mid;
}

/// PAL のブルッフ・ブランキング: バーストを抜くラインか
bool bruchBlanked(uint frame, int n)
{
    bool even = (frame & 1u) == 0u;
    if (n >= 1 && n <= 6)
        return even ? true : n <= 5;
    if (n >= 310 && n <= 319)
        return even ? n <= 318 : n >= 311;
    if (n >= 622 && n <= 625)
        return even ? n >= 622 : n >= 623;
    return false;
}

bool inRange(int n, int a, int b) { return n >= a && n <= b; }

/// フレーム `frame` の `n` ライン目 (1 始まり) の構造
public LineDesc lineDesc(Standard s, uint frame, int n)
{
    LineDesc d;
    d.number = n;
    d.half0 = PULSE_HSYNC;
    d.half1 = PULSE_NONE;
    d.video = VIDEO_FULL;
    if (!s.pal)
    {
        if (inRange(n, 1, 3) || inRange(n, 7, 9) || inRange(n, 264, 265) || inRange(n, 270, 271))
        {
            d.half0 = PULSE_EQUALIZING; d.half1 = PULSE_EQUALIZING; d.video = VIDEO_NONE;
        }
        else if (inRange(n, 4, 6) || inRange(n, 267, 268))
        {
            d.half0 = PULSE_BROAD; d.half1 = PULSE_BROAD; d.video = VIDEO_NONE;
        }
        else if (n == 266)
        {
            d.half0 = PULSE_EQUALIZING; d.half1 = PULSE_BROAD; d.video = VIDEO_NONE;
        }
        else if (n == 269)
        {
            d.half0 = PULSE_BROAD; d.half1 = PULSE_EQUALIZING; d.video = VIDEO_NONE;
        }
        else if (n == 272)
        {
            d.half0 = PULSE_EQUALIZING; d.half1 = PULSE_NONE; d.video = VIDEO_NONE;
        }
        else if (inRange(n, 10, 21) || inRange(n, 273, 284))
        {
            d.video = VIDEO_NONE;
        }
        else if (n == 263)
        {
            d.half1 = PULSE_EQUALIZING; d.video = VIDEO_FIRST_HALF;
        }
    }
    else
    {
        if (inRange(n, 1, 2) || inRange(n, 314, 315))
        {
            d.half0 = PULSE_BROAD; d.half1 = PULSE_BROAD; d.video = VIDEO_NONE;
        }
        else if (n == 3)
        {
            d.half0 = PULSE_BROAD; d.half1 = PULSE_EQUALIZING; d.video = VIDEO_NONE;
        }
        else if (n == 313)
        {
            d.half0 = PULSE_EQUALIZING; d.half1 = PULSE_BROAD; d.video = VIDEO_NONE;
        }
        else if (inRange(n, 4, 5) || inRange(n, 311, 312) || inRange(n, 316, 317) || inRange(n, 624, 625))
        {
            d.half0 = PULSE_EQUALIZING; d.half1 = PULSE_EQUALIZING; d.video = VIDEO_NONE;
        }
        else if (n == 318)
        {
            d.half0 = PULSE_EQUALIZING; d.half1 = PULSE_NONE; d.video = VIDEO_NONE;
        }
        else if (inRange(n, 6, 22) || inRange(n, 319, 335))
        {
            d.video = VIDEO_NONE;
        }
        else if (n == 23)
        {
            d.video = VIDEO_SECOND_HALF;
        }
        else if (n == 623)
        {
            d.half1 = PULSE_EQUALIZING; d.video = VIDEO_FIRST_HALF;
        }
    }
    d.burst = d.half0 == PULSE_HSYNC && (!s.pal || !bruchBlanked(frame, n));
    d.imageRow = -1;
    int a0 = n - s.activeFirst0;
    int a1 = n - s.activeFirst1;
    if (a0 >= 0 && a0 < s.fieldLines)
        d.imageRow = 2 * a0;
    else if (a1 >= 0 && a1 < s.fieldLines)
        d.imageRow = 2 * a1 + 1;
    return d;
}

/// フィールド (frame, parity) のバッファの `raster` ライン目の構造
public LineDesc rasterLineDesc(Standard s, uint frame, uint parity, int raster)
{
    int n = s.rasterFirst(parity) + raster;
    uint f = frame;
    if (n > s.frameTotalLines)
    {
        n -= s.frameTotalLines;
        f += 1u;
    }
    return lineDesc(s, f, n);
}

/// 通算ライン番号のラインの構造
public LineDesc streamLineDesc(Standard s, uint streamLine)
{
    uint t = uint(s.frameTotalLines);
    return lineDesc(s, streamLine / t, int(streamLine % t) + 1);
}

/// サンプル n の区間 [n, n+1) を区間 [a, b) が覆う割合
public float coverage(int n, float a, float b)
{
    float x = float(n);
    return clamp(min(x + 1.0, b) - max(x, a), 0.0, 1.0);
}

/// ラインの同期パルスの区間。`hEnd` は水平同期の後縁。xy = 区間、z = 垂直同期なら 1
public float3 syncPulse(Standard s, int kind, int half, float hEnd)
{
    float halfLine = float(s.lineSamples) * 0.5;
    float t0 = float(half) * halfLine;
    if (kind == PULSE_HSYNC)
        return float3(t0, t0 + hEnd, 0.0);
    if (kind == PULSE_EQUALIZING)
        return float3(t0, t0 + s.eqWidth, 0.0);
    if (kind == PULSE_BROAD)
        return float3(t0, t0 + halfLine - s.serrationWidth, 1.0);
    return float3(t0, t0, 0.0);
}

/// 位置 n を水平 (x)・垂直 (y) の同期パルスが覆う割合
public float2 pulseCoverage(float3 p0, float3 p1, int n)
{
    float c0 = coverage(n, p0.x, p0.y);
    float c1 = coverage(n, p1.x, p1.y);
    return float2((p0.z > 0.5 ? 0.0 : c0) + (p1.z > 0.5 ? 0.0 : c1), (p0.z > 0.5 ? c0 : 0.0) + (p1.z > 0.5 ? c1 : 0.0));
}
