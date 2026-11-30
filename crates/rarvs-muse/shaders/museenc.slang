// MUSE エンコーダと伝送路の GPU 版。
//
// crates/rarvs-muse の encoder.rs と motion.rs をそのまま移した。処理の意味・規格の出典はそちらのコメントを参照。
// CPU 版の `Encoder::push` と同じく 1 フレーム先読みする。画像を 1 枚受け取るごとに:
//
//   museEncPrepare → museEncChromaH → museEncChromaV      入力 → 処理格子の YM と帯域制限した色差 (新しいスロット)
//   (待っているフレームがあれば)
//   museEncSad, museEncMad → museEncPick                  待っているフレーム → 新しい画像の動きベクトル・動き情報
//   museEncTargetsYM, museEncTargetsC                     待っているフレームの伝送標本の目標値
//   museEncEmphYM, museEncEmphC                           線形エンファシス (帯行列を解く) と非線形エンファシス
//   museEncAssemble → museEncEdges                        ヘッダ・固定ライン・制御信号を含む 1 フレーム
//   museEncTransmit                                       伝送路 (利得の誤差と白色雑音) → デコーダの入力
//
// CPU 版との違い: 計算はすべて f32 (CPU 版はエンファシスの連立方程式・Lanczos の和・逆ガンマが f64)。
// 動きベクトルの SAD は木構造で足すので CPU 版と足す順が違い、ほぼ同点の候補では選ぶベクトルが変わりうる。
// 伝送路の雑音は (シード, フレーム, 標本) から作るハッシュなので、CPU 版とは統計的にしか一致しない。
module museenc;

import musecommon;

public static const int THREADS = 256;

/// planes の配置 (各 WIDTH × HEIGHT)。スロット s の YM, R−YM, (B−YM)·4/5 は 3s + 0..2
static const int EP_TMP = 6;      // 帯域制限前の色差 (2 平面)
static const int EP_TMPH = 8;     // 水平だけ帯域制限した色差 (2 平面)
public static const int ENC_PLANES = 10;

/// work の配置 [float]
static const int H_TAPS = 25;
static const int V_TAPS = 13;
static const int EW_HTAPS = 0;
static const int EW_VTAPS = 32;
/// エンファシスの LU 分解 (YM 374 点、C 94 点)。各点 7 個: L の 3 個 (i−3, i−2, i−1) と U の 4 個 (対角, +1, +2, +3)
static const int EW_LU_YM = 64;
static const int EW_LU_C = EW_LU_YM + 7 * YM_N;
/// 動きベクトルの SAD の部分和 [候補 128][ブロック SAD_BLOCKS]
static const int SAD_BLOCKS = 25;
static const int SAD_ROWS_PER_BLOCK = 10;
static const int EW_SAD = EW_LU_C + 7 * C_N;
static const int EW_MAD = EW_SAD + 128 * SAD_BLOCKS;          // [HEIGHT]
static const int EW_TYM = EW_MAD + HEIGHT;                    // 目標値 2 × ROWS × YM_N
static const int EW_TC = EW_TYM + 2 * ROWS * YM_N;            // 目標値 2 × ROWS × C_N
static const int EW_EYM = EW_TC + 2 * ROWS * C_N;             // エンファシス後
static const int EW_EC = EW_EYM + 2 * ROWS * YM_N;
public static const int ENC_WORK_SIZE = EW_EC + 2 * ROWS * C_N;

/// state の配置 [uint]
static const int ES_MOTION = 0;     // [2] × (h, v, 動き情報)
static const int ES_PREV_LAST = 8;  // [2] 前フレームの最後の標本 (float のビット)
public static const int ENC_STATE_SIZE = 16;

public struct MuseEncodeParams
{
    // --- 入力 ---
    public uint srcWidth;
    public uint srcHeight;
    public uint srcFormat;     // 0 = 8 ビット RGB (詰めたバイト列), 1 = f32 RGB のシーンリニア
    public uint newSlot;       // 入力を置くスロット
    // --- 動き ---
    public uint pendSlot;      // エンコードするフレームのスロット
    public uint motionCur;     // このフレームの (ベクトル, 動き情報) の state の位置
    public uint motionNext;    // 次のフレームの第 1 フィールド用
    public uint vectorMode;    // 0 = ゼロ, 1 = 推定, 2 = 固定
    public int fixedH;
    public int fixedV;
    public uint autoInfo;
    // --- エンコード ---
    public uint emphasis;
    public uint convention;
    public uint phase0;        // 第 1・第 2 フィールドの位相ビット (ビット 0 = b1, 1 = b9, 2 = b10)
    public uint phase1;
    public uint control0;      // 第 1・第 2 フィールドで送る制御語 (動きベクトル・動き情報以外)
    public uint control1;
    public uint prevLastRead;
    public uint prevLastWrite;
    // --- 伝送路 ---
    public float gain;
    public float noise;
    public float channelMhz;
    public uint seed;
    public uint frameNo;
}

StructuredBuffer<MuseEncodeParams> encParams;
/// 入力画像 (srcFormat に従う)
RWStructuredBuffer<uint> src;
RWStructuredBuffer<float> encPlanes;
RWStructuredBuffer<float> encWork;
RWStructuredBuffer<uint> encState;
/// エンコードした伝送信号 (1125 × 480、伝送路の前)
RWStructuredBuffer<float> encFrame;
/// 伝送路を通した信号 (デコーダの入力)
RWStructuredBuffer<float> signalOut;

MuseEncodeParams eparams() { return encParams[0]; }

int planeBase(int plane) { return plane * WIDTH * HEIGHT; }

// ---------------------------------------------------------------------------
// 入力
// ---------------------------------------------------------------------------

float bt709Oetf(float l) { return l < 0.018 ? 4.5 * l : 1.099 * pow(l, 0.45) - 0.099; }

/// 入力の画素 (表示用の R'G'B')
float3 srcPixel(MuseEncodeParams p, int x, int y)
{
    int i = (y * int(p.srcWidth) + x) * 3;
    if (p.srcFormat == 0)
    {
        float3 c;
        for (int k = 0; k < 3; k++)
        {
            uint b = (src[(i + k) / 4] >> (8 * ((i + k) % 4))) & 0xFFu;
            c[k] = float(b) / 255.0;
        }
        return c;
    }
    float3 l = float3(asfloat(src[i]), asfloat(src[i + 1]), asfloat(src[i + 2]));
    return float3(bt709Oetf(clamp(l.x, 0.0, 1.0)), bt709Oetf(clamp(l.y, 0.0, 1.0)), bt709Oetf(clamp(l.z, 0.0, 1.0)));
}

/// 入力を処理格子に双一次補間で合わせ (Picture::resize)、線形光の YM と +3 dB した色差にする
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncPrepare(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseEncodeParams p = eparams();
    int x = idx % WIDTH;
    int y = idx / WIDTH;
    int sw = int(p.srcWidth), sh = int(p.srcHeight);
    float3 c;
    if (sw == WIDTH && sh == HEIGHT) c = srcPixel(p, x, y);
    else
    {
        float sx = float(sw) / float(WIDTH);
        float sy = float(sh) / float(HEIGHT);
        float fy = clamp((float(y) + 0.5) * sy - 0.5, 0.0, float(sh - 1));
        int y0 = int(floor(fy));
        int y1 = min(y0 + 1, sh - 1);
        float wy = fy - float(y0);
        float fx = clamp((float(x) + 0.5) * sx - 0.5, 0.0, float(sw - 1));
        int x0 = int(floor(fx));
        int x1 = min(x0 + 1, sw - 1);
        float wx = fx - float(x0);
        float3 a = srcPixel(p, x0, y0) * (1.0 - wx) + srcPixel(p, x1, y0) * wx;
        float3 b = srcPixel(p, x0, y1) * (1.0 - wx) + srcPixel(p, x1, y1) * wx;
        c = a * (1.0 - wy) + b * wy;
    }
    float r = inverseGamma(c.x), g = inverseGamma(c.y), b = inverseGamma(c.z);
    float ym = 0.294 * r + 0.588 * g + 0.118 * b;
    int s = int(p.newSlot) * 3;
    encPlanes[planeBase(s) + idx] = ym;
    encPlanes[planeBase(EP_TMP) + idx] = C_GAIN_NORM * (r - ym);
    encPlanes[planeBase(EP_TMP + 1) + idx] = C_GAIN_NORM * (0.8 * (b - ym));
}

/// 色差の水平の帯域制限 (16.2 MHz 格子のナイキスト、filter_1d と同じく端は延長)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncChromaH(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * WIDTH * HEIGHT) return;
    int ci = idx / (WIDTH * HEIGHT);
    int pix = idx % (WIDTH * HEIGHT);
    int x = pix % WIDTH;
    int row = pix - x;
    int b = planeBase(EP_TMP + ci) + row;
    float s = 0.0;
    for (int k = 0; k < H_TAPS; k++) s += encWork[EW_HTAPS + k] * encPlanes[b + clamp(x + k - H_TAPS / 2, 0, WIDTH - 1)];
    encPlanes[planeBase(EP_TMPH + ci) + pix] = s;
}

/// 色差の垂直の帯域制限 (同色ラインの間隔に合わせて 1/4)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncChromaV(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * WIDTH * HEIGHT) return;
    MuseEncodeParams p = eparams();
    int ci = idx / (WIDTH * HEIGHT);
    int pix = idx % (WIDTH * HEIGHT);
    int x = pix % WIDTH;
    int y = pix / WIDTH;
    int b = planeBase(EP_TMPH + ci) + x;
    float s = 0.0;
    for (int k = 0; k < V_TAPS; k++) s += encWork[EW_VTAPS + k] * encPlanes[b + clamp(y + k - V_TAPS / 2, 0, HEIGHT - 1) * WIDTH];
    encPlanes[planeBase(int(p.newSlot) * 3 + 1 + ci) + pix] = s;
}

// ---------------------------------------------------------------------------
// 動き (motion.rs)
// ---------------------------------------------------------------------------

/// 前フレームの YM を、行 y、列位置 x (小数) で線形補間して読む。範囲外は端の値
float samplePrev(int base, float x, int y)
{
    int yy = clamp(y, 0, HEIGHT - 1);
    float xx = clamp(x, 0.0, float(WIDTH - 1));
    int x0 = int(floor(xx));
    int x1 = min(x0 + 1, WIDTH - 1);
    float t = xx - float(x0);
    return encPlanes[base + yy * WIDTH + x0] * (1.0 - t) + encPlanes[base + yy * WIDTH + x1] * t;
}

groupshared float gSum[THREADS];

/// ワークグループ内の総和 (gSum に入れた値。結果は gSum[0])
void reduceSum(int t)
{
    for (int stride = THREADS / 2; stride > 0; stride /= 2)
    {
        GroupMemoryBarrierWithGroupSync();
        if (t < stride) gSum[t] += gSum[t + stride];
    }
    GroupMemoryBarrierWithGroupSync();
}

/// 候補ベクトルごとの SAD の部分和。ワークグループ = (候補, 10 行のブロック)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncSad(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    MuseEncodeParams p = eparams();
    int t = int(gtid.x);
    int cand = int(gid.x) / SAD_BLOCKS;
    int block = int(gid.x) % SAD_BLOCKS;
    int v = cand / 16 - 4;
    int h = cand % 16 - 8;
    float dx = 1.5 * float(h);
    int prev = planeBase(int(p.pendSlot) * 3);
    int cur = planeBase(int(p.newSlot) * 3);
    // 行 16, 20, …, 1012 (250 行)、列 24, 27, …, 1095 (358 列)
    const int COLS = 358;
    float s = 0.0;
    for (int k = t; k < SAD_ROWS_PER_BLOCK * COLS; k += THREADS)
    {
        int y = 16 + 4 * (block * SAD_ROWS_PER_BLOCK + k / COLS);
        int x = 24 + 3 * (k % COLS);
        s += abs(encPlanes[cur + y * WIDTH + x] - samplePrev(prev, float(x) - dx, y - v));
    }
    gSum[t] = s;
    reduceSum(t);
    if (t == 0) encWork[EW_SAD + gid.x] = gSum[0];
}

/// 前フレームとの差の絶対値の行ごとの和 (動き情報用)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncMad(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    MuseEncodeParams p = eparams();
    int t = int(gtid.x);
    int row = int(gid.x) * WIDTH;
    int prev = planeBase(int(p.pendSlot) * 3) + row;
    int cur = planeBase(int(p.newSlot) * 3) + row;
    float s = 0.0;
    for (int x = t; x < WIDTH; x += THREADS) s += abs(encPlanes[prev + x] - encPlanes[cur + x]);
    gSum[t] = s;
    reduceSum(t);
    if (t == 0) encWork[EW_MAD + gid.x] = gSum[0];
}

groupshared float gSad[128];

/// 全体動きベクトルを選び (ゼロより 2% 以上良くなければゼロ)、動き情報を決める
[shader("compute")]
[numthreads(128, 1, 1)]
void museEncPick(uint3 gtid : SV_GroupThreadID)
{
    MuseEncodeParams p = eparams();
    int t = int(gtid.x);
    float s = 0.0;
    for (int b = 0; b < SAD_BLOCKS; b++) s += encWork[EW_SAD + t * SAD_BLOCKS + b];
    gSad[t] = s;
    GroupMemoryBarrierWithGroupSync();
    if (t != 0) return;
    int h = 0, v = 0;
    if (p.vectorMode == 1)
    {
        int zeroIdx = 4 * 16 + 8;
        float zero = gSad[zeroIdx];
        float best = zero;
        for (int c = 0; c < 128; c++)
        {
            if (c != zeroIdx && gSad[c] < best) { best = gSad[c]; h = c % 16 - 8; v = c / 16 - 4; }
        }
        if (!(best < 0.98 * zero)) { h = 0; v = 0; }
    }
    else if (p.vectorMode == 2) { h = p.fixedH; v = p.fixedV; }
    float mad = 0.0;
    for (int y = 0; y < HEIGHT; y++) mad += encWork[EW_MAD + y];
    mad = mad / float(WIDTH * HEIGHT) * CODE_RANGE;
    uint info = mad < 0.01 ? 1u : (mad < 0.3 ? 2u : (mad > 20.0 ? 3u : 0u));
    int o = ES_MOTION + 3 * int(p.motionNext);
    encState[o] = uint(h);
    encState[o + 1] = uint(v);
    encState[o + 2] = info;
}

// ---------------------------------------------------------------------------
// 伝送標本の目標値
// ---------------------------------------------------------------------------

bool phB1(uint ph) { return (ph & 1u) != 0; }
bool phB9(uint ph) { return (ph & 2u) != 0; }
bool phB10(uint ph) { return (ph & 4u) != 0; }

/// 24.3 MHz 標本: 48.6 MHz 格子の行からフィールドオフセット位相の列を取る
struct S24Row : IRow
{
    int base;
    int b1;
    float get(int j) { return encPlanes[base + 2 * j + b1]; }
}

/// YM: 24.3 MHz 標本 (位置 2 + 2·b1 + 4j) を伝送標本位置で評価し、YM 伝送ガンマをかけた符号値
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncTargetsYM(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * ROWS * YM_N) return;
    MuseEncodeParams p = eparams();
    int fp = idx / (ROWS * YM_N);
    int r = (idx / YM_N) % ROWS;
    int i = idx % YM_N;
    uint ph = fp == 0 ? p.phase0 : p.phase1;
    int b1 = phB1(ph) ? 1 : 0;
    S24Row row = { planeBase(int(p.pendSlot) * 3) + frameRow(fp, r) * WIDTH, b1 };
    int k0 = ymFirstPosition(ymLine(fp, r), phB9(ph), p.convention);
    float v = clamp(evalUniform(row, WIDTH / 2, 2.0 + 2.0 * float(b1), 4.0, float(k0 + 6 * i)), 0.0, 1.0);
    encWork[EW_TYM + idx] = YM_BLACK + (YM_WHITE - YM_BLACK) * ymTransmissionGamma(v);
}

/// C: 伝送標本位置で線形補間し、C 伝送ガンマをかけた符号値
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncTargetsC(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * ROWS * C_N) return;
    MuseEncodeParams p = eparams();
    int fp = idx / (ROWS * C_N);
    int r = (idx / C_N) % ROWS;
    int i = idx % C_N;
    uint ph = fp == 0 ? p.phase0 : p.phase1;
    int line = cLine(fp, r);
    int plane = int(p.pendSlot) * 3 + (isRLine(line) ? 1 : 2);
    int base = planeBase(plane) + frameRow(fp, r) * WIDTH;
    float pos = float(cFirstPosition(line, phB10(ph), p.convention) + 24 * i);
    float fc = clamp((pos - 2.0) / 2.0, 0.0, float(WIDTH - 1));
    int c0 = int(floor(fc));
    int c1 = min(c0 + 1, WIDTH - 1);
    float v = encPlanes[base + c0] + (encPlanes[base + c1] - encPlanes[base + c0]) * (fc - float(c0));
    encWork[EW_TC + idx] = clamp(GRAY + C_CODE_SCALE * cTransmissionGamma(clamp(v, -1.0, 1.0)), LEVEL_LOW, LEVEL_HIGH);
}

// ---------------------------------------------------------------------------
// エンファシス
// ---------------------------------------------------------------------------

/// 区間 (長さ n) の線形エンファシス: ディエンファシス FIR をかけると目標値に戻る列を、
/// ホストが分解しておいた LU で解く。`left`・`right` は区間外の値 (近い順)。結果は out に書く
void solveEmphasis(int lu, int n, int target, int out, float3 left, float3 right)
{
    // 前進代入 (区間外の値は右辺へ移す)
    for (int i = 0; i < n; i++)
    {
        float s = encWork[target + i];
        for (int d = -3; d <= 3; d++)
        {
            int j = i + d;
            float c = DEEMPH[abs(d)];
            if (j < 0) s -= c * left[-j - 1];
            else if (j >= n) s -= c * right[j - n];
        }
        for (int d = 3; d >= 1; d--)
            if (i - d >= 0) s -= encWork[lu + 7 * i + (3 - d)] * encWork[out + i - d];
        encWork[out + i] = s;
    }
    // 後退代入
    for (int i = n - 1; i >= 0; i--)
    {
        float s = encWork[out + i];
        for (int d = 1; d <= 3; d++)
            if (i + d < n) s -= encWork[lu + 7 * i + 3 + d] * encWork[out + i + d];
        encWork[out + i] = s / encWork[lu + 7 * i + 3];
    }
}

float hdValue(int line, int clock)
{
    bool rising = line == 1 ? true : (line == 2 ? false : (line & 1) == 0);
    float lo = rising ? HD_LOW : HD_HIGH;
    float hi = rising ? HD_HIGH : HD_LOW;
    if (clock <= 5) return lo;
    if (clock == 6) return GRAY;
    return hi;
}

/// YM 区間 (1 スレッド 1 ライン)。区間の両側は 128
[shader("compute")]
[numthreads(64, 1, 1)]
void museEncEmphYM(uint3 tid : SV_DispatchThreadID)
{
    int row = int(tid.x);
    if (row >= 2 * ROWS) return;
    MuseEncodeParams p = eparams();
    int t = EW_TYM + row * YM_N;
    int o = EW_EYM + row * YM_N;
    if (p.emphasis == 0)
    {
        for (int i = 0; i < YM_N; i++) encWork[o + i] = encWork[t + i];
        return;
    }
    solveEmphasis(EW_LU_YM, YM_N, t, o, float3(GRAY), float3(GRAY));
    for (int i = 0; i < YM_N; i++) encWork[o + i] = nonlinearEmphasisCode(encWork[o + i]);
}

/// C 区間 (1 スレッド 1 ライン)。左側はヘッダのクロック 11, 10, 9 で、クロック 11 は
/// 「クロック 10 と 12 の平均」なので、解いてから決め直して解き直す (CPU 版と同じく 3 回)
[shader("compute")]
[numthreads(64, 1, 1)]
void museEncEmphC(uint3 tid : SV_DispatchThreadID)
{
    int row = int(tid.x);
    if (row >= 2 * ROWS) return;
    MuseEncodeParams p = eparams();
    int t = EW_TC + row * C_N;
    int o = EW_EC + row * C_N;
    if (p.emphasis == 0)
    {
        for (int i = 0; i < C_N; i++) encWork[o + i] = encWork[t + i];
        return;
    }
    int line = cLine(row / ROWS, row % ROWS);
    float c10 = hdValue(line, 10);
    float c9 = hdValue(line, 9);
    float c11 = 0.5 * (c10 + encWork[t]);
    for (int it = 0; it < 3; it++)
    {
        solveEmphasis(EW_LU_C, C_N, t, o, float3(c11, c10, c9), float3(GRAY));
        c11 = 0.5 * (c10 + nonlinearEmphasisCode(encWork[o]));
    }
    for (int i = 0; i < C_N; i++) encWork[o + i] = nonlinearEmphasisCode(encWork[o + i]);
}

// ---------------------------------------------------------------------------
// フレームの組み立て
// ---------------------------------------------------------------------------

/// ライン 1・2 (基準レベル、VITS、フレームパルス) のクロック clock (12 以上) の値
float fixedLineValue(int line, int clock)
{
    float base = line == 1 ? LEVEL_HIGH : LEVEL_LOW;
    float impulse = line == 1 ? LEVEL_LOW : LEVEL_HIGH;
    float first = line == 1 ? LEVEL_LOW : LEVEL_HIGH;
    float second = line == 1 ? LEVEL_HIGH : LEVEL_LOW;
    if (clock < 216) return base;
    if (clock == 264) return impulse;
    if (clock < 317) return GRAY;
    int k = clock - 317;
    if (k < 140) return ((k / 4) & 1) == 0 ? first : second;
    if (k < 156) return second;
    return first;
}

/// このフレームで送る制御語 (fp = 0 は第 2 フィールド用、1 は次のフレームの第 1 フィールド用)
uint controlWord(MuseEncodeParams p, int fp)
{
    uint base = fp == 0 ? p.control0 : p.control1;
    int o = ES_MOTION + 3 * int(fp == 0 ? p.motionCur : p.motionNext);
    uint info = p.autoInfo != 0 ? encState[o + 2] : ctlMotionInfo(base);
    return ctlWithMotion(base, int(encState[o]), int(encState[o + 1]), info);
}

/// 1 標本 1 スレッド (1125 × 480)。クロック 1 と 11 は次の museEncEdges で決める
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncAssemble(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= LINES * CLOCKS) return;
    MuseEncodeParams p = eparams();
    int line = idx / CLOCKS + 1;
    int clock = idx % CLOCKS + 1;
    float v = GRAY;
    int fp = line <= 563 ? 0 : 1;
    int cr = line - firstCLine(fp);
    int yr = line - (firstCLine(fp) + 4);
    if (clock >= 2 && clock <= 10) v = hdValue(line, clock);
    else if (clock >= 12 && clock <= 105 && cr >= 0 && cr < ROWS) v = encWork[EW_EC + (fp * ROWS + cr) * C_N + clock - 12];
    else if (clock >= 107 && yr >= 0 && yr < ROWS) v = encWork[EW_EYM + (fp * ROWS + yr) * YM_N + clock - 107];
    else if (line <= 2 && clock >= 12) v = fixedLineValue(line, clock);
    else
    {
        // 伝送制御信号: 5 ライン × 5 スロット × 16 クロック (2 クロック 1 ビット)
        int dl = line - controlLine(fp);
        if (dl >= 0 && dl < 5 && clock >= 20 && clock < 20 + 5 * 16)
        {
            int s = dl * 5 + (clock - 20) / 16;
            uint cw = s < 24 ? hammingEncode(ctlNibble(controlWord(p, fp), s % 8)) : 0u;
            int bit = ((clock - 20) % 16) / 2;
            v = (cw & (0x80u >> bit)) != 0 ? LEVEL_HIGH : LEVEL_LOW;
        }
    }
    encFrame[idx] = v;
}

/// クロック 11 (クロック 10 と 12 の平均) とクロック 1 (クロック 2 と前のラインの最後の平均)
[shader("compute")]
[numthreads(64, 1, 1)]
void museEncEdges(uint3 tid : SV_DispatchThreadID)
{
    int l = int(tid.x);
    if (l >= LINES) return;
    MuseEncodeParams p = eparams();
    int b = l * CLOCKS;
    float prevLast = l == 0 ? asfloat(encState[ES_PREV_LAST + p.prevLastRead]) : encFrame[b - 1];
    encFrame[b + 10] = 0.5 * (encFrame[b + 9] + encFrame[b + 11]);
    encFrame[b] = 0.5 * (encFrame[b + 1] + prevLast);
    if (l == LINES - 1) encState[ES_PREV_LAST + p.prevLastWrite] = asuint(encFrame[b + CLOCKS - 1]);
}

// ---------------------------------------------------------------------------
// 伝送路
// ---------------------------------------------------------------------------

uint pcgHash(uint v)
{
    uint state = v * 747796405u + 2891336453u;
    uint word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

/// 利得の誤差、帯域制限、白色雑音 (Box–Muller、(シード, フレーム, 標本) のハッシュ)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museEncTransmit(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= LINES * CLOCKS) return;
    MuseEncodeParams p = eparams();
    float v = GRAY + (encFrame[idx] - GRAY) * p.gain;
    if (p.channelMhz > 0.0)
    {
        // Gaussian FIR, -3 dB at channelMhz. Samples are 16.2 MHz.
        float sigma = 0.132505 * 16.2 / p.channelMhz;
        int radius = min(32, int(ceil(4.0 * sigma)));
        int lineStart = (idx / CLOCKS) * CLOCKS;
        float sum = 0.0;
        float weightSum = 0.0;
        for (int offset = -32; offset <= 32; offset++)
        {
            if (abs(offset) <= radius)
            {
                int sample = clamp(idx + offset, lineStart, lineStart + CLOCKS - 1);
                float x = float(offset) / sigma;
                float weight = exp(-0.5 * x * x);
                sum += (GRAY + (encFrame[sample] - GRAY) * p.gain) * weight;
                weightSum += weight;
            }
        }
        v = sum / weightSum;
    }
    if (p.noise > 0.0)
    {
        uint h = pcgHash(pcgHash(p.seed ^ pcgHash(p.frameNo)) ^ uint(idx));
        float u1 = (float(pcgHash(h) >> 8) + 1.0) / 16777217.0;
        float u2 = float(pcgHash(h ^ 0x9E3779B9u) >> 8) / 16777216.0;
        v += p.noise * sqrt(-2.0 * log(u1)) * cos(2.0 * PI * u2);
    }
    signalOut[idx] = v;
}
