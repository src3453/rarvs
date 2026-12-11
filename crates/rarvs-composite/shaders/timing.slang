// テレビ方式のタイミングと信号レベル (crates/rarvs-ntsc/src/timing.rs の移植)。
//
// 4fsc でサンプリングした 1 次元のコンポジット信号を IRE 単位で扱う。
// 値は Rust 側の NTSC / PAL 定数と同じにしておくこと。
module timing;

public static const float PI = 3.14159265358979323846;
public static const float FRAC_PI_2 = PI * 0.5;
public static const float FRAC_PI_4 = PI * 0.25;
public static const float TAU = PI * 2.0;
public static const float FRAC_1_SQRT_2 = 0.70710678118654752440;

/// 4fsc サンプリングでの副搬送波の 4 象限位相
public float cos4(int k)
{
    return k == 0 ? 1.0 : (k == 2 ? -1.0 : 0.0);
}

public float sin4(int k)
{
    return k == 1 ? 1.0 : (k == 3 ? -1.0 : 0.0);
}

/// 位相を [-π, π) に折り返す
public float wrapAngle(float a)
{
    return a - TAU * round(a / TAU);
}

public struct Levels
{
    public float sync;
    public float blank;
    public float black;
    public float white;
    /// バースト振幅 (片側)
    public float burst;

    public float span() { return white - black; }
}

public struct Standard
{
    public bool pal;
    public float fsc;
    public float fs;
    public int lineSamples;
    public int syncEnd;
    public int burstStart;
    public int burstEnd;
    public int activeStart;
    public int activeWidth;
    public int fieldLines;
    /// 1 フレームの総ライン数 (525 / 625)
    public int frameTotalLines;
    /// フィールドのバッファのライン数 (帰線区間込み)
    public int rasterLines;
    /// バッファの先頭・有効映像の 1 行目のライン番号 (1 始まり) [第 1, 第 2 フィールド]
    public int rasterFirst0;
    public int rasterFirst1;
    public int activeFirst0;
    public int activeFirst1;
    /// 垂直同期の始まる位置 [ライン番号、半ラインは .5]
    public float vsyncLine0;
    public float vsyncLine1;
    /// 等化パルスの幅・垂直同期の切り込みの幅 [サンプル]
    public float eqWidth;
    public float serrationWidth;
    /// 1 フィールドの総ライン数 (262.5 / 312.5)
    public float totalLinesPerField;
    public Levels ire;

    public int activeEnd() { return activeStart + activeWidth; }

    public int rasterFirst(uint parity) { return parity == 0 ? rasterFirst0 : rasterFirst1; }
    public int activeFirst(uint parity) { return parity == 0 ? activeFirst0 : activeFirst1; }
    public float vsyncLine(uint parity) { return parity == 0 ? vsyncLine0 : vsyncLine1; }

    /// そのフィールドがストリームに足すライン数 (NTSC 262 / 263、PAL 312 / 313)
    public int streamLines(uint parity)
    {
        int half = frameTotalLines / 2;
        return parity == 0 ? half : frameTotalLines - half;
    }

    /// 有効映像の 1 行目がフィールドバッファの何ライン目か
    public int activeRasterIndex(uint parity) { return activeFirst(parity) - rasterFirst(parity); }

    /// 幅広パルスの始まりから有効映像の 1 行目までのライン数
    public float vsyncToActive() { return float(activeFirst0) - vsyncLine0; }

    /// フィールド (frame, parity) のバッファの raster ライン目の通算ライン番号の下位 32 ビット
    /// (副搬送波位相・PAL スイッチは下位 2 ビットしか使わないので桁あふれしてよい)
    public uint streamLineLow(int raster, uint frame, uint parity)
    {
        return frame * uint(frameTotalLines) + uint(rasterFirst(parity) - 1 + raster);
    }

    /// 通算ラインの副搬送波位相オフセット (90° 単位)
    public int linePhaseBaseAt(uint streamLine) { return int(((streamLine & 3u) * uint(lineSamples & 3)) & 3u); }

    /// PAL スイッチ (V の符号)。NTSC は常に +1
    public float vSwitchAt(uint streamLine) { return (!pal || (streamLine & 1u) == 0u) ? 1.0 : -1.0; }

    /// 1 ライン進んだときの副搬送波位相の進み (90° 単位)
    public int linePhaseStep() { return lineSamples & 3; }
}

public Standard ntscStandard()
{
    Standard s;
    s.pal = false;
    s.fsc = 315.0e6 / 88.0;
    s.fs = 4.0 * (315.0e6 / 88.0);
    s.lineSamples = 910;
    s.syncEnd = 67;
    s.burstStart = 76;
    s.burstEnd = 112;
    s.activeStart = 135;
    s.activeWidth = 754;
    s.fieldLines = 240;
    s.frameTotalLines = 525;
    s.rasterLines = 263;
    s.rasterFirst0 = 10;
    s.rasterFirst1 = 272;
    s.activeFirst0 = 22;
    s.activeFirst1 = 285;
    s.vsyncLine0 = 4.0;
    s.vsyncLine1 = 266.5;
    s.eqWidth = 33.0;
    s.serrationWidth = 67.0;
    s.totalLinesPerField = 262.5;
    s.ire.sync = -40.0;
    s.ire.blank = 0.0;
    s.ire.black = 7.5;
    s.ire.white = 100.0;
    s.ire.burst = 20.0;
    return s;
}

public Standard palStandard()
{
    Standard s;
    s.pal = true;
    s.fsc = 4433618.75;
    s.fs = 4.0 * 4433618.75;
    s.lineSamples = 1135;
    s.syncEnd = 83;
    s.burstStart = 100;
    s.burstEnd = 140;
    s.activeStart = 186;
    s.activeWidth = 922;
    s.fieldLines = 288;
    s.frameTotalLines = 625;
    s.rasterLines = 313;
    s.rasterFirst0 = 6;
    s.rasterFirst1 = 318;
    s.activeFirst0 = 23;
    s.activeFirst1 = 336;
    s.vsyncLine0 = 1.0;
    s.vsyncLine1 = 313.5;
    s.eqWidth = 42.0;
    s.serrationWidth = 83.0;
    s.totalLinesPerField = 312.5;
    s.ire.sync = -300.0 / 7.0;
    s.ire.blank = 0.0;
    s.ire.black = 0.0;
    s.ire.white = 100.0;
    s.ire.burst = 150.0 / 7.0;
    return s;
}

public Standard standardFor(uint kind)
{
    return kind == 1 ? palStandard() : ntscStandard();
}
