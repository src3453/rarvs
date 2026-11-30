// MUSE (アナログハイビジョン) デコーダの GPU 版。
//
// crates/rarvs-muse の decoder.rs をそのまま移した。処理の意味・規格の出典はそちらのコメントを参照。
// 1 フレーム (2 フィールド) ごとに、次の順にディスパッチする (どれも前のカーネルの結果を読む):
//
//   museDecControl                       レベル推定・制御信号の復号 (1 スレッド)
//   museDemod                            ディエンファシス・逆伝送ガンマ (1 標本 1 スレッド)
//   musePlaceY32 → museFillY32           フィールド内の 32.4 MHz 五の目格子
//   museIntraY                           動き部の YM
//   musePlaceIntraC → museFillIntraC → museIntraC   動き部の色差
//   (前フレームがあり、フィールド内補間だけのモードでないとき)
//   museStillYPlace → museStillYFill     静止部の YM (前フレームは全体動きベクトルで補償)
//   museStillCScatter → museStillCFillH → museStillCFillV → museStillC   静止部の色差
//   (フルスペックのとき)
//   museMotionDiff → museMotionBoxH → museMotionThreshold → museMotionDilateH → museMotionFinal
//   museResolve                          混合・逆マトリクス・ガンマ
//
// CPU 版との違い: 計算はすべて f32 (CPU 版は Lanczos の和と非線形ディエンファシスの一部が f64)。
// 足す順は CPU 版と同じにしてあるので、差はほぼ丸めだけになる。
module muse;

import musecommon;

// ---------------------------------------------------------------------------
// 定数 (crates/rarvs-muse/src/format.rs, lattice.rs)
// ---------------------------------------------------------------------------

static const int CQ_ROWS = 258;        // 同じ色のライン (1 つおき) の行数

/// 標本 1 つぶんの領域 (YM, C, y32) の大きさ [float]
static const int SLOT_YM = 0;
static const int SLOT_C = 2 * ROWS * YM_N;                  // 385968
static const int SLOT_Y32 = SLOT_C + 2 * ROWS * C_N;        // 483976
public static const int SLOT_SIZE = SLOT_Y32 + 2 * ROWS * GRID32;

/// work の配置 [float]
static const int W_QK = 0;                                  // 五の目補間の核 (m, n, k) × QK_COUNT
public static const int QK_COUNT = 144;
static const int W_Y32SRC = 512;
static const int W_CGRID = W_Y32SRC + 2 * ROWS * GRID32;
static const int W_CGRIDF = W_CGRID + 4 * CQ_ROWS * GRID8;
static const int W_STILLY = W_CGRIDF + 4 * CQ_ROWS * GRID8;
static const int W_STILLC = W_STILLY + WIDTH * HEIGHT;      // 2 × HEIGHT × GRID16
static const int W_STILLCK = W_STILLC + 2 * HEIGHT * GRID16; // 既知の印 (0 / 1)
static const int W_ROWHAS = W_STILLCK + 2 * HEIGHT * GRID16; // 2 × HEIGHT
static const int W_RGB = W_ROWHAS + 2 * HEIGHT;              // 出力 R'G'B' (WIDTH × HEIGHT × 3)
public static const int WORK_SIZE = W_RGB + 3 * WIDTH * HEIGHT;

/// planes の配置 (各 WIDTH × HEIGHT)
static const int P_INTRA = 0;   // + 0: YM, 1: R−YM, 2: (B−YM)·4/5
static const int P_STILL = 3;
public static const int PLANES = 6;

/// motion の配置
static const int M_D = 0;                                   // 2 × ROWS × GRID16
static const int M_TMP = M_D + 2 * ROWS * GRID16;
static const int M_M0 = M_TMP + 2 * ROWS * GRID16;          // WIDTH × HEIGHT
static const int M_WIDE = M_M0 + WIDTH * HEIGHT;
static const int M_OUT = M_WIDE + WIDTH * HEIGHT;           // [2] × WIDTH × HEIGHT
public static const int MOTION_SIZE = M_OUT + 2 * WIDTH * HEIGHT;

/// state の配置 [uint]
static const int S_LEVEL_A = 0;
static const int S_LEVEL_B = 1;
static const int S_PENDING = 2;        // 前フレームの第 2 フィールドの制御語
static const int S_PENDING_VALID = 3;
static const int S_APPLIED = 4;        // [slot × 2 + field] 適用する制御語 (3 スロット)
static const int S_MOTION_VALID = 10;  // [2] 動き量のスロットに検出結果が入っているか
public static const int S_INFO = 16;   // 復号情報 (ホストが読む): 復号した語 ×2, 訂正数 ×2, 訂正不能 ×2, 失った群 ×2, 推定した印
public static const int STATE_SIZE = 32;

public static const int THREADS = 256;

// ---------------------------------------------------------------------------
// バインディング
// ---------------------------------------------------------------------------

/// ホストから渡すパラメータ (4 バイトのスカラーだけ、Rust 側と同じ順)
public struct MuseDecodeParams
{
    public uint curSlot;      // 標本のリングバッファ (3 スロット) のうち現フレーム
    public uint prev1Slot;
    public uint prev2Slot;
    public uint hasPrev1;
    public uint hasPrev2;
    public uint mode;         // 0 = フルスペック, 1 = フィールド内補間だけ, 2 = すべて静止
    public uint emphasis;
    public uint estimateLevels;
    public uint convention;   // 0 = musecpp, 1 = 規格の文言どおり
    public uint motionRead;   // 前フレームの動き量のスロット
    public uint motionWrite;
    public float motionT0;
    public float motionT1;
}

StructuredBuffer<MuseDecodeParams> paramBuffer;
/// 受信した伝送信号 (1125 ライン × 480 クロック、レベル推定前)
RWStructuredBuffer<float> signal;
/// 復号途中の標本 (3 スロット × SLOT_SIZE)
RWStructuredBuffer<float> samples;
RWStructuredBuffer<uint> state;
RWStructuredBuffer<float> work;
/// 動き部・静止部の平面 (PLANES × WIDTH × HEIGHT)
RWStructuredBuffer<float> planes;
RWStructuredBuffer<float> motion;
/// 出力 (WIDTH × HEIGHT、R'G'B')
[format("rgba8")]
WTexture2D<float4> dstImage;

MuseDecodeParams params() { return paramBuffer[0]; }

// ---------------------------------------------------------------------------
// フレーム構造・標本格子
// ---------------------------------------------------------------------------

uint applied(uint slot, int fp) { return state[S_APPLIED + slot * 2 + fp]; }

float levelA() { return asfloat(state[S_LEVEL_A]); }
float levelB() { return asfloat(state[S_LEVEL_B]); }

/// レベル補正後の符号値 (line, clock は 1 始まり)
float sig(int line, int clock)
{
    return (signal[(line - 1) * CLOCKS + (clock - 1)] - levelB()) / levelA();
}

// ---------------------------------------------------------------------------
// 補間 (crates/rarvs-muse/src/interp.rs)
// ---------------------------------------------------------------------------

struct SamplesRow : IRow
{
    int base;
    float get(int k) { return samples[base + k]; }
}

struct WorkRow : IRow
{
    int base;
    float get(int k) { return work[base + k]; }
}

/// 五の目格子の欠けた点 (y, x) を、work[src..] の width × height の格子から補間する
float quincunxAt(int src, int width, int height, int y, int x)
{
    float s = 0.0;
    float w = 0.0;
    for (int i = 0; i < QK_COUNT; i++)
    {
        int yy = y + int(work[W_QK + 3 * i]);
        int xx = x + int(work[W_QK + 3 * i + 1]);
        if (yy < 0 || xx < 0 || yy >= height || xx >= width) continue;
        float k = work[W_QK + 3 * i + 2];
        s += k * work[src + yy * width + xx];
        w += k;
    }
    return abs(w) > 1e-6 ? s / w : 0.0;
}

// ---------------------------------------------------------------------------
// レベル推定・制御信号
// ---------------------------------------------------------------------------

float rawMean(int line, int c0, int c1)
{
    float s = 0.0;
    for (int c = c0; c <= c1; c++) s += signal[(line - 1) * CLOCKS + (c - 1)];
    return s / float(c1 - c0 + 1);
}

/// 戻り値: x = 4 ビット, y = 0 正しい / 1 訂正した / 2 訂正不能
uint2 hammingDecode(uint word)
{
    uint best = 0;
    uint dist = 99;
    for (uint n = 0; n < 16; n++)
    {
        uint d = countbits(hammingEncode(n) ^ word);
        if (d < dist) { dist = d; best = n; }
    }
    return uint2(best, dist == 0 ? 0u : (dist == 1 ? 1u : 2u));
}

/// スロット s の符号語 (2 クロック 1 ビット、平均がグレーより上なら 1)
uint slotCodeword(int fp, int s)
{
    int line = controlLine(fp) + s / 5;
    int clock = 20 + (s % 5) * 16;
    uint w = 0;
    for (int bit = 0; bit < 8; bit++)
    {
        float m = (sig(line, clock + 2 * bit) + sig(line, clock + 2 * bit + 1)) / 2.0;
        if (m > GRAY) w |= 0x80u >> bit;
    }
    return w;
}

/// 1 フィールドの制御信号を復号する。戻り値: x = 語, y = 訂正数, z = 訂正不能数, w = 失った群の数
uint4 decodeControl(int fp)
{
    uint corrected = 0, uncorrectable = 0, lost = 0, bits = 0;
    for (int g = 0; g < 8; g++)
    {
        int votes[4] = { 0, 0, 0, 0 };
        int valid = 0;
        int first = -1;
        for (int r = 0; r < 3; r++)
        {
            uint2 d = hammingDecode(slotCodeword(fp, r * 8 + g));
            if (d.y == 2) { uncorrectable++; continue; }
            if (d.y == 1) corrected++;
            if (first < 0) first = int(d.x);
            valid++;
            for (int j = 0; j < 4; j++) votes[j] += (d.x & (8u >> j)) != 0 ? 1 : -1;
        }
        if (valid == 0) { lost++; continue; }
        for (int j = 0; j < 4; j++)
        {
            bool one = votes[j] == 0 ? (uint(first) & (8u >> j)) != 0 : votes[j] > 0;
            if (one) bits |= 1u << (4 * g + j);
        }
    }
    // 値を決められなかった群があれば、動きベクトルは使わず、動き情報は「通常」にする
    if (lost > 0) bits &= ~CTL_MOTION_MASK;
    return uint4(bits, corrected, uncorrectable, lost);
}

[shader("compute")]
[numthreads(1, 1, 1)]
void museDecControl()
{
    MuseDecodeParams p = params();
    float a = 1.0, b = 0.0;
    if (p.estimateLevels != 0)
    {
        // ライン 1 = 239、ライン 2 = 16、クランプライン = 128 の最小二乗
        float high = rawMean(1, 20, 215);
        float low = rawMean(2, 20, 215);
        float gray = 0.5 * (rawMean(563, 128, 383) + rawMean(1125, 128, 383));
        float px[3] = { 16.0, 128.0, 239.0 };
        float py[3] = { low, gray, high };
        float mx = (px[0] + px[1] + px[2]) / 3.0;
        float my = (py[0] + py[1] + py[2]) / 3.0;
        float sxy = 0.0, sxx = 0.0;
        for (int i = 0; i < 3; i++) { sxy += (px[i] - mx) * (py[i] - my); sxx += (px[i] - mx) * (px[i] - mx); }
        a = sxy / sxx;
        b = my - a * mx;
    }
    state[S_LEVEL_A] = asuint(a);
    state[S_LEVEL_B] = asuint(b);

    uint4 c0 = decodeControl(0);
    uint4 c1 = decodeControl(1);
    uint second = c0.x;
    uint first;
    bool inferred = state[S_PENDING_VALID] == 0;
    if (!inferred) first = state[S_PENDING];
    // 前フレームが無いときは、同じフレームの第 2 フィールドから推定する (b1・b9・b10 ともフィールドごとに反転)
    else first = second ^ (1u | (1u << 8) | (1u << 9));
    state[S_PENDING] = c1.x;
    state[S_PENDING_VALID] = 1;
    state[S_APPLIED + p.curSlot * 2 + 0] = first;
    state[S_APPLIED + p.curSlot * 2 + 1] = second;
    state[S_INFO + 0] = c0.x;
    state[S_INFO + 1] = c1.x;
    state[S_INFO + 2] = c0.y;
    state[S_INFO + 3] = c1.y;
    state[S_INFO + 4] = c0.z;
    state[S_INFO + 5] = c1.z;
    state[S_INFO + 6] = c0.w;
    state[S_INFO + 7] = c1.w;
    state[S_INFO + 8] = inferred ? 1u : 0u;
}

// ---------------------------------------------------------------------------
// ディエンファシス・逆伝送ガンマ
// ---------------------------------------------------------------------------

/// YM 区間の i 番目 (区間外は 128) を非線形ディエンファシスしたもの
float ymSectionAt(int line, int i, bool emph)
{
    if (i < 0 || i >= YM_N) return GRAY;
    float v = sig(line, 107 + i);
    return emph ? nonlinearDeemphasisCode(v) : v;
}

/// C 区間の i 番目。左の区間外はヘッダのクロック 11, 10, 9 (非線形ディエンファシスしない)、右は 128
float cSectionAt(int line, int i)
{
    if (i < 0) return sig(line, 11 + (i + 1));
    if (i >= C_N) return GRAY;
    return nonlinearDeemphasisCode(sig(line, 12 + i));
}

/// 1 スレッド 1 標本 (2 フィールド × 516 行 × (374 + 94))
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museDemod(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    int per = YM_N + C_N;
    if (idx >= 2 * ROWS * per) return;
    MuseDecodeParams p = params();
    int row = idx / per;           // fp × ROWS + r
    int j = idx % per;
    int fp = row / ROWS;
    int r = row % ROWS;
    int base = int(p.curSlot) * SLOT_SIZE;
    bool emph = p.emphasis != 0;
    if (j < YM_N)
    {
        int line = ymLine(fp, r);
        float v;
        if (emph)
        {
            float acc = 0.0;
            for (int k = 1; k < 4; k++) acc += DEEMPH[k] * (ymSectionAt(line, j - k, true) + ymSectionAt(line, j + k, true));
            v = DEEMPH[0] * ymSectionAt(line, j, true) + acc;
        }
        else v = sig(line, 107 + j);
        float code = (clamp(v, YM_BLACK, YM_WHITE) - YM_BLACK) / (YM_WHITE - YM_BLACK);
        samples[base + SLOT_YM + row * YM_N + j] = ymInverseTransmissionGamma(code);
    }
    else
    {
        int i = j - YM_N;
        int line = cLine(fp, r);
        float v;
        if (emph)
        {
            float acc = 0.0;
            for (int k = 1; k < 4; k++) acc += DEEMPH[k] * (cSectionAt(line, i - k) + cSectionAt(line, i + k));
            v = DEEMPH[0] * cSectionAt(line, i) + acc;
        }
        else v = sig(line, 12 + i);
        float y = clamp((v - GRAY) / C_CODE_SCALE, -1.0, 1.0);
        samples[base + SLOT_C + row * C_N + i] = cInverseTransmissionGamma(y) / C_GAIN_NORM;
    }
}

// ---------------------------------------------------------------------------
// フィールド内補間 (動き部)
// ---------------------------------------------------------------------------

/// YM の標本が 32.4 MHz 格子の偶奇どちらの列にあるか (0 / 1)
int ymK0(uint slot, int fp, int r, uint conv)
{
    return (ymFirstPosition(ymLine(fp, r), ctlB9(applied(slot, fp)), conv) - 2) / 3;
}

/// 1 フィールドの YM 標本を 32.4 MHz の五の目格子に置く (2 × 516 × 748)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void musePlaceY32(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * ROWS * GRID32) return;
    MuseDecodeParams p = params();
    int fp = idx / (ROWS * GRID32);
    int r = (idx / GRID32) % ROWS;
    int k = idx % GRID32;
    int k0 = ymK0(p.curSlot, fp, r, p.convention);
    float v = 0.0;
    if ((k & 1) == k0) v = samples[int(p.curSlot) * SLOT_SIZE + SLOT_YM + (fp * ROWS + r) * YM_N + (k - k0) / 2];
    work[W_Y32SRC + idx] = v;
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museFillY32(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * ROWS * GRID32) return;
    MuseDecodeParams p = params();
    int fp = idx / (ROWS * GRID32);
    int r = (idx / GRID32) % ROWS;
    int k = idx % GRID32;
    int src = W_Y32SRC + fp * ROWS * GRID32;
    bool known = (k & 1) == ymK0(p.curSlot, fp, r, p.convention);
    samples[int(p.curSlot) * SLOT_SIZE + SLOT_Y32 + idx] = known ? work[W_Y32SRC + idx] : quincunxAt(src, GRID32, ROWS, r, k);
}

/// 動き部の YM: 32.4 MHz 格子 (位置 2 + 3k) から処理格子の列 x (位置 2 + 2x) へ
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museIntraY(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseDecodeParams p = params();
    int x = idx % WIDTH;
    int2 fr = fieldOfFrameRow(idx / WIDTH);
    SamplesRow row = { int(p.curSlot) * SLOT_SIZE + SLOT_Y32 + (fr.x * ROWS + fr.y) * GRID32 };
    planes[(P_INTRA + 0) * WIDTH * HEIGHT + idx] = evalUniform(row, GRID32, 2.0, 3.0, 2.0 + 2.0 * float(x));
}

/// C の 8.1 MHz 格子で、行 r の標本が偶奇どちらの列にあるか
int cRight(uint slot, int fp, int r, uint conv)
{
    int line = cLine(fp, r);
    return (cFirstPosition(line, ctlB10(applied(slot, fp)), conv) - 6 * fp) == 12 ? 1 : 0;
}

/// 同じ色のライン (1 つおき) を 8.1 MHz 格子 (位置 6·fp + 12n) の五の目格子に置く。
/// 格子は [fp][ci] の 4 つ (ci = 0: R−YM, 1: B−YM)、各 258 行 × 188
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void musePlaceIntraC(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 4 * CQ_ROWS * GRID8) return;
    MuseDecodeParams p = params();
    int g = idx / (CQ_ROWS * GRID8);
    int q = (idx / GRID8) % CQ_ROWS;
    int n = idx % GRID8;
    int fp = g / 2;
    int ci = g % 2;
    int r = ci + 2 * q; // 第 1・第 2 フィールドとも先頭の C ラインは R−YM
    int right = cRight(p.curSlot, fp, r, p.convention);
    float v = 0.0;
    if ((n & 1) == right) v = samples[int(p.curSlot) * SLOT_SIZE + SLOT_C + (fp * ROWS + r) * C_N + (n - right) / 2];
    work[W_CGRID + idx] = v;
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museFillIntraC(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 4 * CQ_ROWS * GRID8) return;
    MuseDecodeParams p = params();
    int g = idx / (CQ_ROWS * GRID8);
    int q = (idx / GRID8) % CQ_ROWS;
    int n = idx % GRID8;
    int fp = g / 2;
    int ci = g % 2;
    bool known = (n & 1) == cRight(p.curSlot, fp, ci + 2 * q, p.convention);
    int src = W_CGRID + g * CQ_ROWS * GRID8;
    work[W_CGRIDF + idx] = known ? work[W_CGRID + idx] : quincunxAt(src, GRID8, CQ_ROWS, q, n);
}

/// 縦に線形補間した 8.1 MHz 格子の 1 行
struct CLerpRow : IRow
{
    int base0;
    int base1;
    float t;
    float get(int n) { return work[base0 + n] * (1.0 - t) + work[base1 + n] * t; }
}

/// 動き部の色差 (2 平面 × WIDTH × HEIGHT)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museIntraC(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * WIDTH * HEIGHT) return;
    int ci = idx / (WIDTH * HEIGHT);
    int pix = idx % (WIDTH * HEIGHT);
    int x = pix % WIDTH;
    int2 fr = fieldOfFrameRow(pix / WIDTH);
    int fp = fr.x;
    int r = fr.y;
    int r0 = ci;
    float qf = clamp((float(r) - float(r0)) / 2.0, 0.0, float(CQ_ROWS - 1));
    int q0 = int(floor(qf));
    int q1 = min(q0 + 1, CQ_ROWS - 1);
    int g = W_CGRIDF + (fp * 2 + ci) * CQ_ROWS * GRID8;
    CLerpRow row = { g + q0 * GRID8, g + q1 * GRID8, qf - float(q0) };
    planes[(P_INTRA + 1 + ci) * WIDTH * HEIGHT + pix] = evalUniform(row, GRID8, 6.0 * float(fp), 12.0, 2.0 + 2.0 * float(x));
}

// ---------------------------------------------------------------------------
// フレーム間・フィールド間補間 (静止部)
// ---------------------------------------------------------------------------

/// 現フレームの標本と、動きの分だけ戻した前フレームのフィールド内補間を重ねた 32.4 MHz の行
struct StillRow : IRow
{
    int curBase;  // 現フレームの YM 標本の行
    int k0;
    int prevBase; // 前フレームの y32 の行
    int mvh;
    float get(int k)
    {
        if ((k & 1) == k0) return samples[curBase + (k - k0) / 2];
        return samples[prevBase + clamp(k - mvh, 0, GRID32 - 1)];
    }
}

/// 静止部の YM を、フィールドオフセット位相の列 (x の偶奇 = b1) に置く。残りは 0 (次で埋める)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museStillYPlace(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseDecodeParams p = params();
    int x = idx % WIDTH;
    int y = idx / WIDTH;
    int2 fr = fieldOfFrameRow(y);
    uint w = applied(p.curSlot, fr.x);
    int b1 = ctlB1(w) ? 1 : 0;
    float v = 0.0;
    if ((x & 1) == b1)
    {
        // 前フレームの、動きの分だけ戻した位置 (現フレームの位置 p ← 前フレームの p − d)
        int srcRow = clamp(y - ctlMotionV(w), 0, HEIGHT - 1);
        int2 sfr = fieldOfFrameRow(srcRow);
        StillRow row;
        row.curBase = int(p.curSlot) * SLOT_SIZE + SLOT_YM + (fr.x * ROWS + fr.y) * YM_N;
        row.k0 = ymK0(p.curSlot, fr.x, fr.y, p.convention);
        row.prevBase = int(p.prev1Slot) * SLOT_SIZE + SLOT_Y32 + (sfr.x * ROWS + sfr.y) * GRID32;
        row.mvh = ctlMotionH(w);
        v = evalUniform(row, GRID32, 2.0, 3.0, 2.0 + 2.0 * float(x));
    }
    work[W_STILLY + idx] = v;
}

[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museStillYFill(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseDecodeParams p = params();
    int x = idx % WIDTH;
    int y = idx / WIDTH;
    int b1 = ctlB1(applied(p.curSlot, fieldOfFrameRow(y).x)) ? 1 : 0;
    planes[(P_STILL + 0) * WIDTH * HEIGHT + idx] = (x & 1) == b1 ? work[W_STILLY + idx] : quincunxAt(W_STILLY, WIDTH, HEIGHT, y, x);
}

/// 静止部の色差: 16.2 MHz 格子 (位置 6n) に 4 フィールド分を置く。前フレームは動きの分ずらす。
/// 1 スレッドが 1 行 (ci, y) を受け持ち、CPU 版と同じ順 (前フレーム → 現フレーム、第 1 → 第 2 フィールド) に書く
[shader("compute")]
[numthreads(64, 1, 1)]
void museStillCScatter(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * HEIGHT) return;
    MuseDecodeParams p = params();
    int ci = idx / HEIGHT;
    int y = idx % HEIGHT;
    int base = W_STILLC + idx * GRID16;
    int kbase = W_STILLCK + idx * GRID16;
    for (int n = 0; n < GRID16; n++) { work[base + n] = 0.0; work[kbase + n] = 0.0; }
    bool has = false;
    for (int s = 0; s < 2; s++)
    {
        bool isPrev = s == 0;
        uint slot = isPrev ? p.prev1Slot : p.curSlot;
        for (int fp = 0; fp < 2; fp++)
        {
            uint wcur = applied(p.curSlot, fp);
            int mvh = isPrev ? ctlMotionH(wcur) : 0;
            int mvv = isPrev ? ctlMotionV(wcur) : 0;
            bool b10 = ctlB10(applied(slot, fp));
            // frameRow(fp, r) + mvv == y になる r
            int t = y - mvv - (fp == 0 ? 1 : 0);
            if (t < 0 || (t & 1) != 0) continue;
            int r = t / 2;
            if (r >= ROWS) continue;
            int line = cLine(fp, r);
            if ((isRLine(line) ? 0 : 1) != ci) continue;
            int first = cFirstPosition(line, b10, p.convention);
            for (int i = 0; i < C_N; i++)
            {
                float pos = float(first + 24 * i) + 3.0 * float(mvh);
                // f32::round と同じく 0.5 は 0 から遠い方へ
                float q = pos / 6.0;
                float nr = q < 0.0 ? -floor(-q + 0.5) : floor(q + 0.5);
                if (nr >= 0.0 && nr < float(GRID16))
                {
                    int n = int(nr);
                    work[base + n] = samples[int(slot) * SLOT_SIZE + SLOT_C + (fp * ROWS + r) * C_N + i];
                    work[kbase + n] = 1.0;
                    has = true;
                }
            }
        }
    }
    work[W_ROWHAS + idx] = has ? 1.0 : 0.0;
}

/// 行内: 既知点の間を線形補間する (端は近い既知点の値)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museStillCFillH(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * HEIGHT * GRID16) return;
    int row = idx / GRID16;
    int x = idx % GRID16;
    int base = W_STILLC + row * GRID16;
    int kbase = W_STILLCK + row * GRID16;
    if (work[W_ROWHAS + row] == 0.0 || work[kbase + x] != 0.0) return;
    int a = x - 1;
    while (a >= 0 && work[kbase + a] == 0.0) a--;
    int b = x + 1;
    while (b < GRID16 && work[kbase + b] == 0.0) b++;
    float v;
    if (a < 0) v = work[base + b];
    else if (b >= GRID16) v = work[base + a];
    else v = work[base + a] + (work[base + b] - work[base + a]) * float(x - a) / float(b - a);
    work[base + x] = v;
}

/// 既知点の無い行は上下の行から線形補間する
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museStillCFillV(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * HEIGHT * GRID16) return;
    int row = idx / GRID16;
    int ci = row / HEIGHT;
    int y = row % HEIGHT;
    int x = idx % GRID16;
    int hb = W_ROWHAS + ci * HEIGHT;
    if (work[hb + y] != 0.0) return;
    int a = y - 1;
    while (a >= 0 && work[hb + a] == 0.0) a--;
    int b = y + 1;
    while (b < HEIGHT && work[hb + b] == 0.0) b++;
    if (a < 0 && b >= HEIGHT) return;
    if (a < 0) a = b;
    if (b >= HEIGHT) b = a;
    float t = a == b ? 0.0 : float(y - a) / float(b - a);
    int pb = W_STILLC + ci * HEIGHT * GRID16;
    work[pb + y * GRID16 + x] = work[pb + a * GRID16 + x] * (1.0 - t) + work[pb + b * GRID16 + x] * t;
}

/// 16.2 MHz 格子 (位置 6n) から処理格子の列 x (位置 2 + 2x) へ線形補間
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museStillC(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * WIDTH * HEIGHT) return;
    int ci = idx / (WIDTH * HEIGHT);
    int pix = idx % (WIDTH * HEIGHT);
    int x = pix % WIDTH;
    int y = pix / WIDTH;
    float fx = min((2.0 + 2.0 * float(x)) / 6.0, float(GRID16 - 1));
    int n0 = int(floor(fx));
    int n1 = min(n0 + 1, GRID16 - 1);
    float t = fx - float(n0);
    int b = W_STILLC + (ci * HEIGHT + y) * GRID16;
    planes[(P_STILL + 1 + ci) * WIDTH * HEIGHT + pix] = work[b + n0] * (1.0 - t) + work[b + n1] * t;
}

// ---------------------------------------------------------------------------
// 動き検出
// ---------------------------------------------------------------------------

/// このフィールドで 2 フレーム差を使うのに 2 フレーム前が無い (全部動きとする)
bool fieldSkipped(MuseDecodeParams p, int fp)
{
    return !ctlInhibitTwoFrame(applied(p.curSlot, fp)) && p.hasPrev2 == 0;
}

/// 2 フレーム前 (または 1 フレーム前) との差 [符号値] (2 × 516 × 374)
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museMotionDiff(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * ROWS * GRID16) return;
    MuseDecodeParams p = params();
    int fp = idx / (ROWS * GRID16);
    int r = (idx / GRID16) % ROWS;
    int i = idx % GRID16;
    if (fieldSkipped(p, fp)) return;
    uint w = applied(p.curSlot, fp);
    bool twoFrame = !ctlInhibitTwoFrame(w);
    uint refSlot = twoFrame ? p.prev2Slot : p.prev1Slot;
    int mvh = ctlMotionH(w);
    int mvv = ctlMotionV(w);
    if (twoFrame)
    {
        uint wp = applied(p.prev1Slot, fp);
        mvh += ctlMotionH(wp);
        mvv += ctlMotionV(wp);
    }
    int y = frameRow(fp, r);
    int srcRow = clamp(y - mvv, 0, HEIGHT - 1);
    int2 sfr = fieldOfFrameRow(srcRow);
    int rrow = int(refSlot) * SLOT_SIZE + SLOT_Y32 + (sfr.x * ROWS + sfr.y) * GRID32;
    int k = ymK0(p.curSlot, fp, r, p.convention) + 2 * i;
    float v = samples[int(p.curSlot) * SLOT_SIZE + SLOT_YM + (fp * ROWS + r) * YM_N + i];
    float rv = samples[rrow + clamp(k - mvh, 0, GRID32 - 1)];
    float d = abs(v - rv) * CODE_RANGE;
    // 色差の差 (同じ位相の 2 フレーム前と、ずれが無いときだけ)
    if (twoFrame && mvh == 0 && mvv == 0)
    {
        int c = (fp * ROWS + r) * C_N + i / 4;
        float dc = abs(samples[int(p.curSlot) * SLOT_SIZE + SLOT_C + c] - samples[int(refSlot) * SLOT_SIZE + SLOT_C + c]) * CODE_RANGE;
        d = max(d, dc);
    }
    motion[M_D + idx] = d;
}

/// 水平 5 標本の箱型
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museMotionBoxH(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= 2 * ROWS * GRID16) return;
    int row = idx / GRID16;
    int i = idx % GRID16;
    int lo = max(i - 2, 0);
    int hi = min(i + 2, GRID16 - 1);
    float s = 0.0;
    for (int j = lo; j <= hi; j++) s += motion[M_D + row * GRID16 + j];
    motion[M_TMP + idx] = s / float(hi - lo + 1);
}

/// 垂直 3 行 (フィールド内) の箱型としきい値で、処理格子の動き量 (0〜1) にする
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museMotionThreshold(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseDecodeParams p = params();
    int x = idx % WIDTH;
    int2 fr = fieldOfFrameRow(idx / WIDTH);
    int fp = fr.x;
    int r = fr.y;
    if (fieldSkipped(p, fp)) { motion[M_M0 + idx] = 1.0; return; }
    int i = min(x / 3, GRID16 - 1);
    int r0 = max(r - 1, 0);
    int r1 = min(r + 1, ROWS - 1);
    float s = 0.0;
    for (int rr = r0; rr <= r1; rr++) s += motion[M_TMP + (fp * ROWS + rr) * GRID16 + i];
    float d = s / float(r1 - r0 + 1);
    float t0 = p.motionT0, t1 = p.motionT1;
    if (ctlLowSensitivity(applied(p.curSlot, fp))) { t0 *= 2.0; t1 *= 2.0; }
    motion[M_M0 + idx] = clamp((d - t0) / (t1 - t0), 0.0, 1.0);
}

/// 静止部は隣の列も使うので、動き量を 7 列に広げる
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museMotionDilateH(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    int x = idx % WIDTH;
    int y = idx / WIDTH;
    float m = 0.0;
    for (int xx = max(x - 3, 0); xx <= min(x + 3, WIDTH - 1); xx++) m = max(m, motion[M_M0 + y * WIDTH + xx]);
    motion[M_WIDE + idx] = m;
}

/// 3 行に広げ、前フレームの動き量を半分残し、制御信号の動き情報 (完全静止・シーンチェンジ) で上書きする
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museMotionFinal(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseDecodeParams p = params();
    int x = idx % WIDTH;
    int y = idx / WIDTH;
    float m = 0.0;
    for (int yy = max(y - 1, 0); yy <= min(y + 1, HEIGHT - 1); yy++) m = max(m, motion[M_WIDE + yy * WIDTH + x]);
    if (state[S_MOTION_VALID + p.motionRead] != 0) m = max(m, 0.5 * motion[M_OUT + int(p.motionRead) * WIDTH * HEIGHT + idx]);
    int fp = fieldOfFrameRow(y).x;
    if (!fieldSkipped(p, fp))
    {
        uint info = ctlMotionInfo(applied(p.curSlot, fp));
        if (info == 1) m = 0.0;
        else if (info == 3) m = 1.0;
    }
    motion[M_OUT + int(p.motionWrite) * WIDTH * HEIGHT + idx] = m;
    if (idx == 0) state[S_MOTION_VALID + p.motionWrite] = (fieldSkipped(p, 0) || fieldSkipped(p, 1)) ? 0u : 1u;
}

// ---------------------------------------------------------------------------
// 出力
// ---------------------------------------------------------------------------

/// 動き量で静止部と動き部を混ぜ、逆マトリクスと逆ガンマで R'G'B' にする
[shader("compute")]
[numthreads(THREADS, 1, 1)]
void museResolve(uint3 tid : SV_DispatchThreadID)
{
    int idx = int(tid.x);
    if (idx >= WIDTH * HEIGHT) return;
    MuseDecodeParams p = params();
    int n = WIDTH * HEIGHT;
    float3 moving = float3(planes[(P_INTRA + 0) * n + idx], planes[(P_INTRA + 1) * n + idx], planes[(P_INTRA + 2) * n + idx]);
    float3 c = moving;
    if (p.hasPrev1 != 0 && p.mode != 1)
    {
        float3 still = float3(planes[(P_STILL + 0) * n + idx], planes[(P_STILL + 1) * n + idx], planes[(P_STILL + 2) * n + idx]);
        if (p.mode == 2) c = still;
        else
        {
            float k = motion[M_OUT + int(p.motionWrite) * n + idx];
            c = still + (moving - still) * k;
        }
    }
    // 逆マトリクス: G = YM − ¼(B−YM) − ½(R−YM)
    float r = c.x + c.y;
    float b = c.x + 1.25 * c.z;
    float g = c.x - 0.25 * c.z - 0.5 * c.y;
    float3 rgb = float3(gammaOut(clamp(r, 0.0, 1.0)), gammaOut(clamp(g, 0.0, 1.0)), gammaOut(clamp(b, 0.0, 1.0)));
    work[W_RGB + 3 * idx + 0] = rgb.x;
    work[W_RGB + 3 * idx + 1] = rgb.y;
    work[W_RGB + 3 * idx + 2] = rgb.z;
    dstImage.Store(int2(idx % WIDTH, idx / WIDTH), float4(saturate(rgb), 1.0));
}
