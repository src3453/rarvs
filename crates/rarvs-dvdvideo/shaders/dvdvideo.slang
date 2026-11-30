// DVD-Video プレイヤーの画素処理の GPU 版。
//
// 符号化・復号のビットストリーム (可変長符号) は CPU のまま。ここは画素単位で重い
// 次の処理だけを受け持つ:
//
//   dvdY, dvdChroma … RGB (float) → 4:2:0 の Y/Cb/Cr (符号化の入力)
//   dvdPlayer       … Y/Cb/Cr 4:2:0 → RGB (プレイヤーの DAC・色差アップサンプリング)
//   dvdSad          … P フレームの動き探索 (マクロブロックごと)
//
// CPU 版 (rarvs_dvdvideo::video_to_yuv / player::write / Encoder::motion_vectors) と
// 同じ式・同じ候補の順にしているので、動きベクトルは一致し、画素は丸めの範囲で一致する。
module dvdvideo;

/// ホストから渡すパラメータ。4 バイトのスカラーだけ、48 バイト (Rust 側の DvdGpuParams と同じ並び)。
public struct DvdParams
{
    // --- 映像の大きさ ---
    public uint width;        // 符号化の幅 (720)
    public uint height;       // フレームのライン数 (480/576)
    public uint srcWidth;     // 入力 RGB の幅 (画素を間引く前の有効映像幅。754/922)
    public uint dstWidth;     // プレイヤー出力の幅 (754/922)
    // --- 動き探索 ---
    public uint mbWidth;
    public uint mbHeight;
    public int searchLimit;   // 探索範囲 [画素] (偶数)
    // --- プレイヤー ---
    public uint chromaInterp; // 1: 色差をバイリニアで補間、0: 最近傍
    public float dacStep;     // 映像 DAC の量子化幅 (1, 2, 4, …, 16)
    public uint pad0;
    public uint pad1;
    public uint pad2;
}

/// [0] だけ使う
StructuredBuffer<DvdParams> dvdParams;
/// 入力 RGB (srcWidth × height)。dvdY / dvdChroma が読む
Texture2D<float4> dvdSource;
/// Y / Cb / Cr の平面を 1 本に置く。各標本は uint (0..255)。
/// [0, width·height) = Y、[width·height, +cw·ch) = Cb、[+cw·ch, …) = Cr
RWStructuredBuffer<uint> dvdPlanes;
/// プレイヤーの出力 RGB (dstWidth × height × 3、0..1 の表示用の値)
RWStructuredBuffer<float> dvdRgb;
/// 動き探索の現在フレームの輝度 (符号化の入力)
RWStructuredBuffer<uint> dvdCurY;
/// 動き探索の参照フレームの輝度 (直前の再構成)
RWStructuredBuffer<uint> dvdRefY;
/// マクロブロックごとの (dx, dy, sad, 0)。全画素精度
RWStructuredBuffer<int> dvdMv;

DvdParams dp() { return dvdParams[0]; }

int planeBase(int plane)
{
    DvdParams p = dp();
    int w = int(p.width);
    int h = int(p.height);
    int cw = w / 2;
    int ch = h / 2;
    if (plane == 0)
        return 0;
    if (plane == 1)
        return w * h;
    return w * h + cw * ch;
}

/// Rust の f32::round (0 から遠い方へ丸める) と同じ。ここでは値が 0 以上
float roundRust(float v) { return floor(v + 0.5); }

float sourceChannel(int x, int y, int c)
{
    float4 v = dvdSource.Load(int3(x, y, 0));
    if (c == 0)
        return v.r;
    if (c == 1)
        return v.g;
    return v.b;
}

/// 出力の輝度画素 (x, y) に対応する入力 RGB と輝度 (CPU 版と同じ水平バイリニア)
void rgbAt(int x, int y, float scale, int srcWidth, out float r, out float g, out float b, out float yy)
{
    float fx = clamp((float(x) + 0.5) * scale - 0.5, 0.0, float(srcWidth - 1));
    int x0 = int(floor(fx));
    int x1 = min(x0 + 1, srcWidth - 1);
    float t = fx - float(x0);
    float a0 = sourceChannel(x0, y, 0);
    float a1 = sourceChannel(x1, y, 0);
    r = a0 + (a1 - a0) * t;
    float b0 = sourceChannel(x0, y, 1);
    float b1 = sourceChannel(x1, y, 1);
    g = b0 + (b1 - b0) * t;
    float c0 = sourceChannel(x0, y, 2);
    float c1 = sourceChannel(x1, y, 2);
    b = c0 + (c1 - c0) * t;
    yy = 0.299 * r + 0.587 * g + 0.114 * b;
}

// ---------------------------------------------------------------------------
// RGB → 4:2:0
// ---------------------------------------------------------------------------

/// 輝度 (1 出力画素 = 1 スレッド)
[numthreads(8, 8, 1)]
void dvdY(uint3 tid : SV_DispatchThreadID)
{
    DvdParams p = dp();
    int w = int(p.width);
    int h = int(p.height);
    int x = int(tid.x);
    int y = int(tid.y);
    if (x >= w || y >= h)
        return;
    float scale = float(p.srcWidth) / float(p.width);
    float r, g, b, yy;
    rgbAt(x, y, scale, int(p.srcWidth), r, g, b, yy);
    float v = clamp(roundRust(16.0 + 219.0 * yy), 1.0, 254.0);
    dvdPlanes[y * w + x] = uint(v);
}

/// 色差 (1 出力画素 = 1 スレッド)。CPU 版と同じく、全解像度の U/V の 2×2 平均を取る
[numthreads(8, 8, 1)]
void dvdChroma(uint3 tid : SV_DispatchThreadID)
{
    DvdParams p = dp();
    int w = int(p.width);
    int h = int(p.height);
    int cw = w / 2;
    int ch = h / 2;
    int cx = int(tid.x);
    int cy = int(tid.y);
    if (cx >= cw || cy >= ch)
        return;
    float scale = float(p.srcWidth) / float(p.width);
    float su = 0.0;
    float sv = 0.0;
    for (int dy = 0; dy < 2; dy++)
    {
        for (int dx = 0; dx < 2; dx++)
        {
            float r, g, b, yy;
            rgbAt(cx * 2 + dx, cy * 2 + dy, scale, int(p.srcWidth), r, g, b, yy);
            su += 128.0 + 224.0 * (b - yy) / 1.772;
            sv += 128.0 + 224.0 * (r - yy) / 1.402;
        }
    }
    int cb = planeBase(1) + cy * cw + cx;
    int cr = planeBase(2) + cy * cw + cx;
    dvdPlanes[cb] = uint(clamp(roundRust(su * 0.25), 0.0, 255.0));
    dvdPlanes[cr] = uint(clamp(roundRust(sv * 0.25), 0.0, 255.0));
}

// ---------------------------------------------------------------------------
// プレイヤーの出力 (4:2:0 → RGB)
// ---------------------------------------------------------------------------

float planeValue(int base, int x, int y, int w) { return float(dvdPlanes[base + y * w + x]); }

/// CPU 版 player::write の bilinear と同じ (端は clamp、x1/y1 は min)
float bilinearPlane(int base, int w, int h, float fx, float fy)
{
    float x = clamp(fx, 0.0, float(w - 1));
    float y = clamp(fy, 0.0, float(h - 1));
    int x0 = int(floor(x));
    int y0 = int(floor(y));
    int x1 = min(x0 + 1, w - 1);
    int y1 = min(y0 + 1, h - 1);
    float tx = x - float(x0);
    float ty = y - float(y0);
    float a = planeValue(base, x0, y0, w);
    float b = planeValue(base, x1, y0, w);
    float c = planeValue(base, x0, y1, w);
    float d = planeValue(base, x1, y1, w);
    float top = a + (b - a) * tx;
    float bot = c + (d - c) * tx;
    return top + (bot - top) * ty;
}

float nearestPlane(int base, int w, int h, float fx, float fy)
{
    int x = int(clamp(roundRust(fx), 0.0, float(w - 1)));
    int y = int(clamp(roundRust(fy), 0.0, float(h - 1)));
    return planeValue(base, x, y, w);
}

[numthreads(8, 8, 1)]
void dvdPlayer(uint3 tid : SV_DispatchThreadID)
{
    DvdParams p = dp();
    int w = int(p.width);
    int h = int(p.height);
    int cw = w / 2;
    int ch = h / 2;
    int dst = int(p.dstWidth);
    int x = int(tid.x);
    int y = int(tid.y);
    if (x >= dst || y >= h)
        return;

    float scale = float(w) / float(dst);
    float sx = clamp((float(x) + 0.5) * scale - 0.5, 0.0, float(w - 1));
    float step = p.dacStep;
    float yy = bilinearPlane(0, w, h, sx, float(y)) * step;
    yy = roundRust(yy / step) * step;

    float cx;
    float cy;
    if (p.chromaInterp != 0)
    {
        cx = (sx - 0.5) * 0.5;
        cy = (float(y) - 0.5) * 0.5;
    }
    else
    {
        cx = floor(sx * 0.5);
        cy = floor(float(y) * 0.5);
    }
    float cb;
    float cr;
    if (p.chromaInterp != 0)
    {
        cb = bilinearPlane(planeBase(1), cw, ch, cx, cy);
        cr = bilinearPlane(planeBase(2), cw, ch, cx, cy);
    }
    else
    {
        cb = nearestPlane(planeBase(1), cw, ch, cx, cy);
        cr = nearestPlane(planeBase(2), cw, ch, cx, cy);
    }
    cb = roundRust(cb / step) * step;
    cr = roundRust(cr / step) * step;

    float c = (yy - 16.0) * 1.164;
    float d = cb - 128.0;
    float e = cr - 128.0;
    float r = clamp((c + 1.596 * e) / 255.0, 0.0, 1.0);
    float g = clamp((c - 0.392 * d - 0.813 * e) / 255.0, 0.0, 1.0);
    float b = clamp((c + 2.017 * d) / 255.0, 0.0, 1.0);
    int o = (y * dst + x) * 3;
    dvdRgb[o] = r;
    dvdRgb[o + 1] = g;
    dvdRgb[o + 2] = b;
}

// ---------------------------------------------------------------------------
// 動き探索 (CPU 版 search_motion と同じ)
// ---------------------------------------------------------------------------

/// ワークグループ = マクロブロック 1 個。スレッド 0..7 が 8 近傍の SAD を 1 個ずつ計算し、
/// スレッド 0 が CPU と同じ順で最良を選ぶ。ステップは探索範囲から 2 ずつ狭める
groupshared int gSad[8];
groupshared int gCandX[8];
groupshared int gCandY[8];
groupshared int gBestX;
groupshared int gBestY;
groupshared int gBestSad;

int sadAt(int x0, int y0, int dx, int dy)
{
    DvdParams p = dp();
    int w = int(p.width);
    int h = int(p.height);
    int s = 0;
    for (int y = 0; y < 16; y++)
    {
        int ry = clamp(y0 + y + dy, 0, h - 1);
        int rowCur = (y0 + y) * w + x0;
        int rowRef = ry * w;
        for (int x = 0; x < 16; x++)
        {
            int rx = clamp(x0 + x + dx, 0, w - 1);
            s += abs(int(dvdCurY[rowCur + x]) - int(dvdRefY[rowRef + rx]));
        }
    }
    return s;
}

[numthreads(8, 1, 1)]
void dvdSad(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    DvdParams p = dp();
    int mx = int(gid.x);
    int my = int(gid.y);
    int x0 = mx * 16;
    int y0 = my * 16;
    int t = int(gtid.x);
    if (t == 0)
    {
        gBestX = 0;
        gBestY = 0;
        gBestSad = sadAt(x0, y0, 0, 0);
    }
    GroupMemoryBarrierWithGroupSync();

    int limit = p.searchLimit;
    for (int step = limit; step >= 2; step -= 2)
    {
        if (t < 8)
        {
            // CPU 版と同じ順: dy = -step, 0, +step のそれぞれで dx = -step, 0, +step
            // (中央の (0, 0) は飛ばす)
            int k = t;
            int dy;
            int dx;
            if (k < 3)
            {
                dy = -step;
                dx = (k - 1) * step;
            }
            else if (k < 5)
            {
                dy = 0;
                dx = (k == 3) ? -step : step;
            }
            else
            {
                dy = step;
                dx = (k - 6) * step;
            }
            gCandX[k] = gBestX + dx;
            gCandY[k] = gBestY + dy;
            if (abs(gCandX[k]) > limit || abs(gCandY[k]) > limit)
                gSad[k] = 2147483647;
            else
                gSad[k] = sadAt(x0, y0, gCandX[k], gCandY[k]);
        }
        GroupMemoryBarrierWithGroupSync();
        if (t == 0)
        {
            for (int k = 0; k < 8; k++)
            {
                if (gSad[k] < gBestSad)
                {
                    gBestSad = gSad[k];
                    gBestX = gCandX[k];
                    gBestY = gCandY[k];
                }
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }

    if (t == 0)
    {
        int i = (my * int(p.mbWidth) + mx) * 4;
        dvdMv[i] = gBestX;
        dvdMv[i + 1] = gBestY;
        dvdMv[i + 2] = gBestSad;
        dvdMv[i + 3] = 0;
    }
}
