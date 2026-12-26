// 低域変換方式の磁気テープ記録・再生 (Simple モデル) の GPU 版。crates/rarvs-ntsc の tape/mod.rs の移植。
//
// コンポジットの GPU 版 (crates/rarvs-composite/shaders/composite.slang) のエンコーダと受像機の間に挟み、
// エンコーダが書いたコンポジット信号 (signal) を記録・再生した信号で置き換える。
//
// ホスト (tape/gpu.rs) と CPU 版で分担する:
// - CPU: フィールドごとの欠陥のタイムライン (トラッキング・しわ・目詰まり・ドロップアウトの位置)、
//   ラインごとの乱数の初期状態と係数、走行系の時間軸のずれ (ラインごとの値)。どれもライン数ぶんの計算で軽い
// - GPU: サンプルごとの処理 (信号経路、ドロップアウトの再生側の処理、時間軸のずれ)
//
// 乱数は CPU 版と同じ splitmix64 を 32 ビット 2 つで計算するので、同じ乱数の並びになる。
//
// 1 フィールドぶんを次の順にディスパッチする: tapeLine → tapeDropouts → tapeComb → tapeTransport
module tape;

import timing;
import filter;

/// 係数だけの biquad (状態はカーネルの中で持つ)
public struct Coeffs
{
    public float b0, b1, b2, a1, a2;
}

/// ホストから渡すパラメータ (4 バイトのスカラーと係数)
public struct TapeParams
{
    public Coeffs recNotch;
    public Coeffs recLp0;
    public Coeffs recLp1;
    public Coeffs pre;
    public Coeffs de;
    /// 長時間モードの非線形エンファシスの帯域フィルタ (tape/emphasis.rs)
    public Coeffs nlBp;
    public Coeffs noiseLp;
    public Coeffs sharp;
    /// 再生輝度の EQ (使わない段は恒等)
    public Coeffs eq0;
    public Coeffs eq1;
    public Coeffs eq2;
    public Coeffs eq3;
    public Coeffs cBp;
    public Coeffs cLp;
    public Coeffs cnLp;
    public float lumaNoiseNorm;
    public float lumaNoiseIre;
    /// 雑音の 1 サンプル前の値を引く割合 (1 = 周波数に比例して増える形、0 = 平坦)
    public float lumaNoiseDiff;
    /// 再生 EQ が持ち上げる雑音の、輝度 1 IRE あたりの増え方 [Np]
    public float lumaNoiseSlope;
    /// 非線形エンファシスの係数 (nlA = 0 なら使わない) と、変調雑音を通すときの大きさ [IRE]
    public float nlA0;
    public float nlA;
    public float nlC;
    public float nlSurface;
    public float rfNoiseGain;
    public float rfImd;
    public float rfDcu;
    public float whiteClip;
    public float syncFloor;
    public float beardThreshold;
    public float beardStrength;
    public int delay;
    /// スペーシング損失: 書き込み速度 [m/s]、輝度 → 搬送波周波数
    public float smSpeed;
    public float smFSync;
    public float smHzPerIre;
    public float smSyncIre;
    /// 色の磁気飽和 (tanh) の飽和レベル。0 なら線形
    public float magSat;
    /// 乱数の正規分布の尺度 (Rng::normal の定数。CPU と同じ丸めの値をホストが渡す)
    public float normScale;
    public float blank;
    public uint rasterLines;
    /// 再生信号を書く側 (0 / 1)。もう一方は前のフィールドの再生信号
    public uint cur;
    /// 前のフィールドの再生信号があるか、と、そのフィールドがストリームに足したライン数
    public uint prevValid;
    public uint prevLines;
    /// ヘッド切替のライン、垂直揺れの遅れ (切替の前 / 後) [ライン]
    public uint hsStart;
    public int vCur;
    public int vNext;
    /// ヘッド切替のラインで、次のヘッドの信号に変わるサンプル
    public uint hsFrom;
    public uint dropCount;
    public uint standard;
    /// デッキのくし形の相手 [ライン前] (0 = 使わない)
    public uint combLag;
    /// 変調雑音 (tape/mod.rs の SurfaceNoise)
    public float surfaceA;
    public float surfaceLuma;
    public float surfaceChroma;
}

/// ラインごとの値 (ホストが CPU 版と同じ手順で作る)
public struct TapeLine
{
    /// 乱数の状態 (このラインの信号経路のサンプルの処理を始めるところ)
    public uint rngLo;
    public uint rngHi;
    public int base;
    public float noiseGain;
    public float spacing;
    public float cn;
    public float cd;
    public float sd;
    /// video サンプルから先 (映像) の cos, sin。色の同期ループの誤差が加わる
    public float videoCd;
    public float videoSd;
    public int video;
    public float cuPhase;
    /// 走行系の時間軸のずれ [サンプル]
    public float offset;
    /// 次のヘッドの信号のずれ [サンプル] (ヘッド切替のラインの hsFrom から先で使う)
    public float nextOffset;
    /// 色のずれから輝度のずれを引いた差 [サンプル] と、その次のヘッドの値
    public float chromaLag;
    public float nextChromaLag;
    /// 変調雑音の乱数の状態
    public uint surfaceRngLo;
    public uint surfaceRngHi;
    /// 隣のトラックから漏れる色: 振幅の比、直前のフィールドのライン、90° 単位の回転
    public float leak;
    public uint leakFrom;
    public uint leakTurns;
}

/// 再生側で処理するドロップアウト (ライン順)
public struct Drop
{
    public uint line;
    public uint start;
    public uint end;
    /// 0: DOC が検出しない浅さ、1: RF が途切れたまま、2: 前のラインで置き換える、3: 灰色で埋める
    public uint mode;
    /// スペーシング [m] (0)、灰色の明るさ [IRE] (3)
    public float depth;
    public float cuLoss;
    public uint rngLo;
    public uint rngHi;
}

StructuredBuffer<TapeParams> tapeParams;
StructuredBuffer<TapeLine> tapeLines;
StructuredBuffer<Drop> drops;
/// ヘッド切替のラインの [hsFrom, lineSamples) に足すノイズ
StructuredBuffer<float> hsNoise;
/// 再生した輝度・色 (2 × rasterLines × lineSamples。cur の側に書く)
RWStructuredBuffer<float> tapeY;
RWStructuredBuffer<float> tapeC;
/// 隣のトラックの漏れとデッキのくし形を通した色 (並びは tapeC と同じ)
RWStructuredBuffer<float> tapeDeck;
/// コンポジット信号 (rasterLines × lineSamples)。エンコーダの出力を読み、時間軸をずらした再生信号を書く
RWStructuredBuffer<float> signal;

TapeParams P() { return tapeParams[0]; }

// ---------------------------------------------------------------------------
// splitmix64 (rarvs-core の rng.rs)。64 ビットを (lo, hi) の 32 ビット 2 つで持つ
// ---------------------------------------------------------------------------

/// 32 × 32 → 64 ビットの積
uint2 mulWide(uint x, uint y)
{
    uint x0 = x & 0xFFFFu;
    uint x1 = x >> 16;
    uint y0 = y & 0xFFFFu;
    uint y1 = y >> 16;
    uint p00 = x0 * y0;
    uint p01 = x0 * y1;
    uint p10 = x1 * y0;
    uint p11 = x1 * y1;
    uint mid = (p00 >> 16) + (p01 & 0xFFFFu) + (p10 & 0xFFFFu);
    uint lo = (p00 & 0xFFFFu) | (mid << 16);
    uint hi = p11 + (p01 >> 16) + (p10 >> 16) + (mid >> 16);
    return uint2(lo, hi);
}

/// 64 ビットの積の下位 64 ビット
uint2 mul64(uint2 a, uint2 b)
{
    uint2 p = mulWide(a.x, b.x);
    p.y += a.x * b.y + a.y * b.x;
    return p;
}

uint2 shr64(uint2 a, int k) { return uint2((a.x >> k) | (a.y << (32 - k)), a.y >> k); }

uint2 mix64(uint2 z)
{
    z ^= shr64(z, 30);
    z = mul64(z, uint2(0x1CE4E5B9u, 0xBF58476Du));
    z ^= shr64(z, 27);
    z = mul64(z, uint2(0x133111EBu, 0x94D049BBu));
    return z ^ shr64(z, 31);
}

public struct Rng
{
    public uint2 s;

    [mutating]
    public uint2 next()
    {
        uint lo = s.x + 0x7F4A7C15u;
        uint carry = lo < s.x ? 1u : 0u;
        s = uint2(lo, s.y + 0x9E3779B9u + carry);
        return mix64(s);
    }

    [mutating]
    public float uniform()
    {
        return float(next().y >> 8) * (1.0 / 16777216.0);
    }

    /// 16 ビットの一様乱数 4 つの和 (Irwin–Hall) による正規分布
    [mutating]
    public float normal(float scale)
    {
        uint2 v = next();
        float a = float(v.x & 0xFFFFu) + float(v.x >> 16) + float(v.y & 0xFFFFu) + float(v.y >> 16);
        return (a - 2.0 * 65535.0) * scale;
    }
}

// ---------------------------------------------------------------------------

Biquad biquad(Coeffs c)
{
    Biquad q;
    q.b0 = c.b0; q.b1 = c.b1; q.b2 = c.b2; q.a1 = c.a1; q.a2 = c.a2;
    q.z1 = 0.0; q.z2 = 0.0;
    return q;
}

/// 非線形エンファシスの 1 ラインぶんの状態 (tape/emphasis.rs と同じ計算)
struct NlEmphasis
{
    float z1, z2;

    float boost(TapeParams p, float u) { return u * (p.nlA0 + p.nlA / (1.0 + abs(u) / p.nlC)); }

    [mutating]
    void advance(TapeParams p, float x, float u)
    {
        z1 = p.nlBp.b1 * x - p.nlBp.a1 * u + z2;
        z2 = p.nlBp.b2 * x - p.nlBp.a2 * u;
    }

    [mutating]
    float record(TapeParams p, float x)
    {
        if (p.nlA <= 0.0)
            return x;
        float u = p.nlBp.b0 * x + z1;
        advance(p, x, u);
        return x + boost(p, u);
    }

    [mutating]
    float play(TapeParams p, float v)
    {
        if (p.nlA <= 0.0)
            return v;
        float b0 = p.nlBp.b0;
        float w = b0 * v + z1;
        float wa = abs(w);
        float k = 1.0 + b0 * p.nlA0;
        float b = k + b0 * p.nlA - wa / p.nlC;
        float root = sqrt(b * b + 4.0 * k * wa / p.nlC);
        float ua = b > 0.0 ? 2.0 * wa / (b + root) : (root - b) * p.nlC / (2.0 * k);
        float u = w < 0.0 ? -ua : ua;
        float y = v - boost(p, u);
        advance(p, y, u);
        return y;
    }
};

/// e^x の近似 (tape/mod.rs の exp_ratio)
float expRatio(float x)
{
    float e = 1.0 + x * x / 12.0;
    return (e + 0.5 * x) / (e - 0.5 * x);
}

/// 周波数 f でスペーシング d のときの損失 (振幅比)
float spacingLoss(float f, float d) { return exp(-TAU * abs(f) * max(d, 0.0) / max(P().smSpeed, 1e-6)); }

/// 輝度レベル [IRE] を記録した搬送波の周波数 [Hz]
float carrier(float y) { return max(P().smFSync + (y - P().smSyncIre) * P().smHzPerIre, 0.0); }

/// Padé 近似の tanh (magnetic.rs の fast_tanh)
float fastTanh(float x)
{
    if (abs(x) >= 3.0)
        return x < 0.0 ? -1.0 : 1.0;
    float x2 = x * x;
    return x * (27.0 + x2) / (27.0 + 9.0 * x2);
}

int lineSamples() { return standardFor(P().standard).lineSamples; }

/// 1 ラインを記録・再生する (tape/mod.rs の simple_line)。スレッド = バッファのライン
[shader("compute")]
[numthreads(64, 1, 1)]
void tapeLine(uint3 tid : SV_DispatchThreadID)
{
    TapeParams p = P();
    int l = int(tid.x);
    if (l >= int(p.rasterLines))
        return;
    int ls = lineSamples();
    TapeLine line = tapeLines[l];
    Rng rng;
    rng.s = uint2(line.rngLo, line.rngHi);
    int x0 = l * ls;
    int o = (int(p.cur) * int(p.rasterLines) + l) * ls;
    for (int n = 0; n < ls; n++)
        tapeC[o + n] = 0.0;

    Biquad recNotch = biquad(p.recNotch);
    Biquad recLp0 = biquad(p.recLp0);
    Biquad recLp1 = biquad(p.recLp1);
    Biquad pre = biquad(p.pre);
    Biquad de = biquad(p.de);
    Biquad noiseLp = biquad(p.noiseLp);
    Biquad sharp = biquad(p.sharp);
    Biquad eq0 = biquad(p.eq0);
    Biquad eq1 = biquad(p.eq1);
    Biquad eq2 = biquad(p.eq2);
    Biquad eq3 = biquad(p.eq3);
    Biquad cBp = biquad(p.cBp);
    Biquad lpI = biquad(p.cLp);
    Biquad lpQ = biquad(p.cLp);
    Biquad nI = biquad(p.cnLp);
    Biquad nQ = biquad(p.cnLp);
    float cuPhase = line.cuPhase;
    uint beardLeft = 0;
    float lastNoise = 0.0;
    NlEmphasis nlRec = { 0.0, 0.0 };
    NlEmphasis nlPlay = { 0.0, 0.0 };

    for (int n = 0; n < ls; n++)
    {
        float xv = signal[x0 + n];

        // ---- 輝度 (FM) ----
        float yr = recLp1.process(recLp0.process(recNotch.process(xv)));
        float pe = clamp(pre.process(nlRec.record(p, yr)), p.syncFloor, p.whiteClip);
        // 過変調でキャリアが消え、復調出力が黒側へ跳ねる区間を始める
        if (beardLeft == 0 && pe > p.beardThreshold && rng.uniform() < 0.25 * p.beardStrength)
            beardLeft = 4u + uint(rng.uniform() * 24.0 * p.beardStrength);
        float z = rng.normal(p.normScale);
        float noise = noiseLp.process(z - p.lumaNoiseDiff * lastNoise) * p.lumaNoiseNorm * p.lumaNoiseIre * line.noiseGain * p.rfNoiseGain;
        lastNoise = z;
        if (p.lumaNoiseSlope > 0.0)
            noise *= expRatio((pe - p.blank) * p.lumaNoiseSlope);
        if (line.spacing > 0.0)
        {
            // その瞬間の搬送波周波数でのスペーシング損失ぶんノイズが増える (白ほど大きい)
            noise /= max(spacingLoss(carrier(pe), line.spacing), 0.02);
        }

        // ---- 色 (低域変換) ----
        int k = (n + line.base) & 3;
        float cr = cBp.process(xv);
        float bi = lpI.process(2.0 * cr * cos4(k));
        float bq = lpQ.process(2.0 * cr * sin4(k));
        float a = sqrt(bi * bi + bq * bq);
        if (a > 1e-4 && p.magSat > 0.0)
        {
            float g = p.magSat * fastTanh(a / p.magSat) / a;
            bi *= g;
            bq *= g;
        }
        bi += nI.process(rng.normal(p.normScale)) * line.cn;
        bq += nQ.process(rng.normal(p.normScale)) * line.cn;

        // 再生クロマを (遅延をつけて) 書き込む
        int m = n + p.delay;
        if (m >= 0 && m < ls)
        {
            float cd = m < line.video ? line.cd : line.videoCd;
            float sd = m < line.video ? line.sd : line.videoSd;
            float ri = bi * cd - bq * sd;
            float rq = bi * sd + bq * cd;
            int km = (m + line.base) & 3;
            tapeC[o + m] = ri * cos4(km) + rq * sin4(km);
        }

        // 搬送波とクロマの相互変調
        cuPhase += p.rfDcu;
        if (cuPhase > TAU)
            cuPhase -= TAU;
        float imd = 0.0;
        if (p.rfImd > 0.0)
        {
            float s2 = sin(2.0 * cuPhase);
            float c2 = cos(2.0 * cuPhase);
            imd = p.rfImd * ((bi * bi - bq * bq) * c2 - 2.0 * bi * bq * s2);
        }
        float yd = nlPlay.play(p, de.process(pe + noise + imd));
        if (beardLeft > 0)
        {
            beardLeft -= 1;
            yd = yd * 0.15 - 5.0;
        }
        tapeY[o + n] = eq3.process(eq2.process(eq1.process(eq0.process(sharp.process(yd)))));
    }

    // ---- 変調雑音 (tape/mod.rs の surface_noise) ----
    if (p.surfaceLuma <= 0.0)
        return;
    rng.s = uint2(line.surfaceRngLo, line.surfaceRngHi);
    noiseLp = biquad(p.noiseLp);
    de = biquad(p.de);
    sharp = biquad(p.sharp);
    eq0 = biquad(p.eq0);
    eq1 = biquad(p.eq1);
    eq2 = biquad(p.eq2);
    eq3 = biquad(p.eq3);
    NlEmphasis nlSurf = { 0.0, 0.0 };
    float gap = 0.0;
    for (int n = 0; n < ls; n++)
    {
        float last = gap;
        gap = p.surfaceA * gap + (1.0 - p.surfaceA) * rng.normal(p.normScale);
        float v = de.process(noiseLp.process(gap - last));
        if (p.nlA > 0.0)
            v = nlSurf.play(p, v * p.nlSurface) / p.nlSurface;
        v = sharp.process(v);
        v = eq3.process(eq2.process(eq1.process(eq0.process(v))));
        float y = tapeY[o + n];
        tapeY[o + n] = y + p.surfaceLuma * carrier(y) * v;
        tapeC[o + n] *= 1.0 - p.surfaceChroma * gap;
    }
}

/// ドロップアウトの再生側の処理 (tape/mod.rs の apply_dropouts)。前のラインで置き換えるので、ライン順に 1 スレッドで回す
[shader("compute")]
[numthreads(1, 1, 1)]
void tapeDropouts(uint3 tid : SV_DispatchThreadID)
{
    TapeParams p = P();
    int ls = lineSamples();
    int base = int(p.cur) * int(p.rasterLines) * ls;
    for (uint d = 0; d < p.dropCount; d++)
    {
        Drop drop = drops[d];
        Rng rng;
        rng.s = uint2(drop.rngLo, drop.rngHi);
        int l = int(drop.line);
        for (uint n = drop.start; n < drop.end; n++)
        {
            int i = base + l * ls + int(n);
            if (drop.mode == 2u)
            {
                tapeY[i] = tapeY[i - ls];
                tapeC[i] = 0.0;
            }
            else if (drop.mode == 3u)
            {
                tapeY[i] = drop.depth;
                tapeC[i] = 0.0;
            }
            else if (drop.mode == 1u)
            {
                // RF が途切れると FM 復調器はリミッタ雑音を出す (白っぽいスパークル)
                tapeY[i] = 75.0 + 30.0 * rng.normal(p.normScale);
                tapeC[i] = 0.0;
            }
            else
            {
                float gain = 1.0 / max(spacingLoss(carrier(tapeY[i]), drop.depth), 0.02);
                tapeY[i] += p.lumaNoiseIre * (gain - 1.0) * rng.normal(p.normScale);
                tapeC[i] *= drop.cuLoss;
            }
        }
    }
}

/// 再生した色のライン l (負なら直前のフィールド) のサンプル n。隣のトラックの漏れを足す (tape/mod.rs の deck_comb)
float leakedChroma(int l, int n, TapeParams p, int ls)
{
    int rl = int(p.rasterLines);
    int before = (1 - int(p.cur)) * rl;
    if (l < 0)
        return tapeC[(before + int(p.prevLines) + l) * ls + n];
    float v = tapeC[(int(p.cur) * rl + l) * ls + n];
    TapeLine line = tapeLines[l];
    if (line.leak == 0.0)
        return v;
    int o = (before + int(line.leakFrom)) * ls;
    float side;
    if ((line.leakTurns & 1u) == 0u)
        side = tapeC[o + n];
    else
        side = 0.5 * ((n + 1 < ls ? tapeC[o + n + 1] : 0.0) - (n > 0 ? tapeC[o + n - 1] : 0.0));
    return v + line.leak * (line.leakTurns >= 2u ? -side : side);
}

/// 隣のトラックの漏れとデッキのくし形。スレッド = (ライン, サンプル)
[shader("compute")]
[numthreads(64, 1, 1)]
void tapeComb(uint3 tid : SV_DispatchThreadID)
{
    TapeParams p = P();
    int ls = lineSamples();
    int l = int(tid.x) / ls;
    int n = int(tid.x) % ls;
    if (l >= int(p.rasterLines))
        return;
    float v = leakedChroma(l, n, p, ls);
    int from = l - int(p.combLag);
    if (p.combLag > 0u && (from >= 0 || p.prevValid != 0u))
        v = 0.5 * (v - leakedChroma(from, n, p, ls));
    tapeDeck[(int(p.cur) * int(p.rasterLines) + l) * ls + n] = v;
}

/// Lanczos (a = 4) の窓付き sinc
float lanczos4(float t)
{
    if (abs(t) < 1e-6)
        return 1.0;
    if (abs(t) >= 4.0)
        return 0.0;
    float pt = PI * t;
    return 4.0 * sin(pt) * sin(pt / 4.0) / (pt * pt);
}

/// ライン l の時間軸をずらす前の再生信号の、テープのバッファでの先頭。next は次のヘッドの信号か
int transportLine(int l, bool next, TapeParams p, int ls)
{
    int rl = int(p.rasterLines);
    int src = l - (next ? p.vNext : p.vCur);
    if (src < 0)
    {
        int pl = int(p.prevLines) + src;
        if (p.prevValid != 0 && pl >= 0)
            return ((1 - int(p.cur)) * rl + pl) * ls;
        return int(p.cur) * rl * ls;
    }
    // ストリームの先 (次のフィールド) はまだないので最後のラインを繰り返す
    return (int(p.cur) * rl + min(src, rl - 1)) * ls;
}

/// 走行系の時間軸のずれ (tape/mod.rs の transport)。スレッド = (ライン, サンプル)
[shader("compute")]
[numthreads(64, 1, 1)]
void tapeTransport(uint3 tid : SV_DispatchThreadID)
{
    TapeParams p = P();
    int ls = lineSamples();
    int l = int(tid.x) / ls;
    int n = int(tid.x) % ls;
    if (l >= int(p.rasterLines))
        return;
    // ヘッド切替のラインは途中から次のヘッドの信号になる
    bool splice = uint(l) == p.hsStart && uint(n) >= p.hsFrom;
    bool next = uint(l) > p.hsStart || splice;
    TapeLine line = tapeLines[l];
    float shift = splice ? line.nextOffset : line.offset;
    float lag = splice ? line.nextChromaLag : line.chromaLag;
    int o = transportLine(l, next, p, ls);
    float out = splice ? hsNoise[n - int(p.hsFrom)] : 0.0;
    // 0: 輝度、1: 色 (副搬送波の位相を保つため、ずれが少し違う)
    for (int ch = 0; ch < 2; ch++)
    {
        float d = ch == 0 ? shift : shift + lag;
        float f = floor(d);
        float frac = d - f;
        int k0 = n - int(f);
        float acc = 0.0;
        float sum = 0.0;
        for (int j = -3; j <= 4; j++)
        {
            float w = lanczos4(frac - float(j));
            int k = k0 - j;
            float v = ch == 0 ? p.blank : 0.0;
            if (k >= 0 && k < ls)
                v = ch == 0 ? tapeY[o + k] : tapeDeck[o + k];
            acc += w * v;
            sum += w;
        }
        out += acc / sum;
    }
    signal[l * ls + n] = out;
}
