// MUSE のエンコーダ (museenc.slang) とデコーダ (muse.slang) が共有する定数・関数。
// 出典は crates/rarvs-muse の format.rs, lattice.rs, control.rs, colorimetry.rs, emphasis.rs, interp.rs。
module musecommon;

// ---------------------------------------------------------------------------
// フレーム構造
// ---------------------------------------------------------------------------

public static const int LINES = 1125;
public static const int CLOCKS = 480;
public static const int ROWS = 516;           // 1 フィールドの映像ライン数
public static const int YM_N = 374;           // 1 ラインの YM 標本数 (= 16.2 MHz 格子の列数)
public static const int C_N = 94;             // 1 ラインの C 標本数
public static const int WIDTH = 1122;         // 処理格子
public static const int HEIGHT = 1032;
public static const int GRID32 = 748;
public static const int GRID16 = 374;
public static const int GRID8 = 188;

public static const float GRAY = 128.0;
public static const float LEVEL_LOW = 16.0;
public static const float LEVEL_HIGH = 239.0;
public static const float YM_BLACK = 16.0;
public static const float YM_WHITE = 239.0;
public static const float CODE_RANGE = 223.0;
public static const float C_CODE_SCALE = 112.0;
public static const float HD_LOW = 64.0;
public static const float HD_HIGH = 192.0;
/// C_GAIN (√2) × C_NORM (223 / 112)
public static const float C_GAIN_NORM = 1.41421356237 * (223.0 / 112.0);

public static const float PI = 3.14159265358979;

public int firstCLine(int fp) { return fp == 0 ? 43 : 605; }
public int cLine(int fp, int r) { return firstCLine(fp) + r; }
public int ymLine(int fp, int r) { return firstCLine(fp) + 4 + r; }
public int controlLine(int fp) { return fp == 0 ? 559 : 1121; }
/// フィールドの r 行目が処理格子の何行目か
public int frameRow(int fp, int r) { return fp == 0 ? 2 * r + 1 : 2 * r; }
/// 処理格子の行 y のフィールドと行
public int2 fieldOfFrameRow(int y) { return (y & 1) == 1 ? int2(0, (y - 1) / 2) : int2(1, y / 2); }
/// R−YM を運ぶラインか
public bool isRLine(int line) { return (line & 1) == 1; }

// ---------------------------------------------------------------------------
// 標本格子 (位置は 97.2 MHz 格子の単位)
// ---------------------------------------------------------------------------

/// YM のライン上の先頭標本の位置 (2 か 5)
public int ymFirstPosition(int line, bool b9, uint conv)
{
    bool odd = (line & 1) == 1;
    bool oddRight = conv == 0 ? !b9 : b9;
    return odd == oddRight ? 5 : 2;
}

/// C のライン上の先頭標本の画面上の位置
public int cFirstPosition(int line, bool b10, uint conv)
{
    bool quotientOdd = ((line / 2) & 1) == 1;
    bool right = conv == 0 ? (quotientOdd != b10) : (quotientOdd == b10);
    int field = line <= 563 ? 0 : 6;
    return field + (right ? 12 : 0);
}

// ---------------------------------------------------------------------------
// 制御語のビット (control.rs の ControlWord::to_bits)
// ---------------------------------------------------------------------------

public bool ctlB1(uint w) { return (w & 1u) != 0; }
public int ctlMotionH(uint w) { int v = int((w >> 1) & 15u); return v >= 8 ? v - 16 : v; }
public int ctlMotionV(uint w) { int v = int((w >> 5) & 7u); return v >= 4 ? v - 8 : v; }
public bool ctlB9(uint w) { return ((w >> 8) & 1u) != 0; }
public bool ctlB10(uint w) { return ((w >> 9) & 1u) != 0; }
public bool ctlLowSensitivity(uint w) { return ((w >> 13) & 1u) != 0; }
public bool ctlInhibitTwoFrame(uint w) { return ((w >> 14) & 1u) != 0; }
public uint ctlMotionInfo(uint w) { return (w >> 15) & 7u; }
/// 動きベクトルと動き情報のビット
public static const uint CTL_MOTION_MASK = (0x7Fu << 1) | (7u << 15);
public uint ctlWithMotion(uint w, int h, int v, uint info)
{
    return (w & ~CTL_MOTION_MASK) | ((uint(h) & 15u) << 1) | ((uint(v) & 7u) << 5) | ((info & 7u) << 15);
}

public static const uint GENERATOR[4] = { 0x8Bu, 0x4Eu, 0x2Du, 0x17u };

/// (8,4) 拡大ハミング符号
public uint hammingEncode(uint nibble)
{
    uint acc = 0;
    for (int i = 0; i < 4; i++)
        if ((nibble & (8u >> i)) != 0) acc ^= GENERATOR[i];
    return acc;
}

/// 制御語の g 番目の 4 ビット群 (ビット 4g + j が群の (8 >> j))
public uint ctlNibble(uint bits, int g)
{
    uint n = 0;
    for (int j = 0; j < 4; j++)
        if (((bits >> (4 * g + j)) & 1u) != 0) n |= 8u >> j;
    return n;
}

// ---------------------------------------------------------------------------
// 色の変換
// ---------------------------------------------------------------------------

/// 逆ガンマ (ガンマ補正済み → 線形光)
public float inverseGamma(float x)
{
    float d = max(x - (-0.354155), 0.0);
    return 0.541579 * pow(d, 2.2) + (-0.055193);
}

/// 逆ガンマの逆 (線形光 → ガンマ補正済み)
public float gammaOut(float y)
{
    float d = max((y - (-0.055193)) / 0.541579, 0.0);
    return pow(d, 1.0 / 2.2) + (-0.354155);
}

public float ymTransmissionGamma(float x)
{
    if (x <= 0.0) return 2.5 * x;
    return (sqrt(0.16 + 2.4 * x) - 0.4) / 1.2;
}

public float ymInverseTransmissionGamma(float y) { return y <= 0.0 ? 0.4 * y : 0.6 * y * y + 0.4 * y; }

public float cGammaPos(float x)
{
    if (x <= 1.0 / 24.0) return 5.0 / 3.0 * x;
    if (x <= 1.0 / 8.0) return -48.0 / 11.0 * x * x + 67.0 / 33.0 * x - 1.0 / 132.0;
    return 31.0 / 33.0 * x + 2.0 / 33.0;
}

public float cGammaPosInv(float y)
{
    float ya = cGammaPos(1.0 / 24.0);
    float yb = cGammaPos(1.0 / 8.0);
    if (y <= ya) return 0.6 * y;
    if (y <= yb)
    {
        float a = 48.0 / 11.0;
        float b = 67.0 / 33.0;
        float c = 1.0 / 132.0 + y;
        return (b - sqrt(max(b * b - 4.0 * a * c, 0.0))) / (2.0 * a);
    }
    return (y - 2.0 / 33.0) * 33.0 / 31.0;
}

public float cTransmissionGamma(float x)
{
    float v = cGammaPos(abs(x));
    return x < 0.0 ? -v : v;
}

public float cInverseTransmissionGamma(float y)
{
    float v = cGammaPosInv(abs(y));
    return y < 0.0 ? -v : v;
}

// ---------------------------------------------------------------------------
// エンファシス
// ---------------------------------------------------------------------------

public static const float DEEMPH[4] = { 0.5, 5.0 / 32.0, 1.0 / 16.0, 1.0 / 32.0 };

public float nonlinearEmphasis(float x)
{
    float a = abs(x);
    float y;
    if (a <= 224.0) y = a;
    else if (a <= 1024.0)
    {
        float d = a - 4224.0;
        y = 128.0 + sqrt(max(393216.0 - 3.0 / 125.0 * d * d, 0.0));
    }
    else y = 512.0 + (a - 1024.0) / 5.0;
    return x < 0.0 ? -y : y;
}

public float nonlinearDeemphasis(float y)
{
    float a = abs(y);
    float x;
    if (a <= 224.0) x = a;
    else if (a <= 512.0)
    {
        float d = a - 128.0;
        x = 4224.0 - sqrt(max((393216.0 - d * d) * 125.0 / 3.0, 0.0));
    }
    else x = 1024.0 + (a - 512.0) * 5.0;
    return y < 0.0 ? -x : x;
}

public float nonlinearEmphasisCode(float code) { return GRAY + nonlinearEmphasis((code - GRAY) * 2.0) / 2.0; }
public float nonlinearDeemphasisCode(float code) { return GRAY + nonlinearDeemphasis((code - GRAY) * 2.0) / 2.0; }

// ---------------------------------------------------------------------------
// 補間
// ---------------------------------------------------------------------------

public static const float LANCZOS_LOBES = 8.0;

public float sinc(float x)
{
    if (abs(x) < 1e-9) return 1.0;
    float px = PI * x;
    return sin(px) / px;
}

public float lanczos(float x) { return abs(x) >= LANCZOS_LOBES ? 0.0 : sinc(x) * sinc(x / LANCZOS_LOBES); }

/// 等間隔の標本列の読み方
public interface IRow
{
    public float get(int k);
}

/// 等間隔の標本列 (位置 first + period·k、k = 0..n−1) を位置 pos で帯域制限補間する。範囲外は端の値
public float evalUniform<R : IRow>(R row, int n, float first, float period, float pos)
{
    float t = (pos - first) / period;
    int k0 = int(ceil(t - LANCZOS_LOBES));
    int k1 = int(floor(t + LANCZOS_LOBES));
    float s = 0.0;
    float ws = 0.0;
    for (int k = k0; k <= k1; k++)
    {
        float w = lanczos(t - float(k));
        s += w * row.get(clamp(k, 0, n - 1));
        ws += w;
    }
    return s / ws;
}
