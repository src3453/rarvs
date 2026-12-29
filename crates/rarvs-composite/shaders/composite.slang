// コンポジット信号のエンコード → 受像機デコードの GPU 版。
//
// crates/rarvs-composite の encoder.rs / decoder.rs のうち、劣化のない経路を移植している。
// どちらも CPU 版と同じく帰線区間込みの全ラスタで扱う:
// - エンコーダ: RGB → Y/I/Q (PAL は Y/U/V) → 帯域制限 → 直交変調 + 同期 (等化パルス・切り込み付き垂直同期) + バースト
//   (PAL はブルッフ・ブランキング)。1 フィールドのバッファは rasterLines ライン
// - 受像機: フィールドのバッファを途切れのないライン列 (ストリーム) として受け、
//   水平 AFC → 垂直同期分離と垂直発振器 → Y/C 分離 (ノッチ / ラインくし形) → バースト検出 →
//   副搬送波 PLL・PAL アイデント → 表示する窓 (垂直同期から決まる) の同期検波 → (PAL 遅延線) → RGB
//
// 未対応 (CPU 版だけにある): VBI のデータ・試験信号、信号要素ごとの劣化、3 次元・2 次元適応 Y/C 分離、
// S 映像・コンポーネント、発振器のドリフト・ワウ・フラッタ・ジッタ (色副搬送波の固定のずれだけ扱う)、NR、字幕。
//
// PAL 固有の色処理・バースト・アイデントは crates/rarvs-pal/shaders/pal.slang から import する。
//
// 1 フィールドぶんを次の順にディスパッチする (どれも前のカーネルの結果を読む):
//   vhsPrepare → vhsEncode → vhsSyncAfc → vhsShift → vhsVertical → vhsSeparate → vhsBurstLock → vhsDemod → vhsResolve
// (vhsPrepare は入力を差し替えたときだけ)
//
// 並列化の方針:
// - ラインの中の因果 IIR はチャンク (CHUNK サンプル) に分け、1 チャンク = 1 スレッドで回す。
//   各スレッドはチャンクの手前からゼロ状態で回し始め (ウォームアップ)、初期状態の影響が WARMUP_EPS 倍に
//   減衰してから書き出す。ライン先頭のチャンクは CPU 版と同じくサンプル 0 からゼロ状態で始まるので厳密に一致する。
// - フィールドをまたいで逐次の漸化式 (水平 AFC、垂直同期分離、副搬送波 PLL・PAL アイデント) は
//   1 ワークグループのカーネルにし、ラインごとの検出は全スレッドで並列に、漸化式だけを 1 スレッドが回す。
// - 受像機のライン (AFC 補正後の信号、Y/C 分離後の輝度・色、ラインごとの検波条件) は通算ラインで引く
//   リングバッファ (RING_FIELDS フィールドぶん) に持つ。表示する窓は前のフィールドにまたがることがある。
module composite;

import timing;
import filter;
import resample;
import raster;
import pal;

/// ホストから渡すパラメータ。4 バイトのスカラーだけを並べている (C# / Rust 側も同じ順で詰める)。
/// 定数バッファではなく 1 要素の構造化バッファで渡す: Unity は cbuffer の中の構造体を扱えないため。
public struct CompositeParams
{
    // --- フィールド ---
    public uint standard;     // 0 = NTSC, 1 = PAL
    public uint parity;       // 0 = 第 1 フィールド, 1 = 第 2 フィールド
    public uint frameNo;      // フレーム番号 (下位ビットだけ使う)
    public uint fieldIndex;   // 通算フィールド番号 (下位 32 ビット)
    // --- 入力 ---
    public uint srcWidth;
    public uint srcHeight;
    public uint inputLinear;  // 1: 入力はシーンリニア (1/2.2 乗で表示用の値に戻す)
    public uint ycMode;       // 0 = ノッチ, 1 = ラインくし形
    // --- エンコーダ ---
    public float lumaBwMhz;
    public float iBwMhz;
    public float qBwMhz;
    public float uvBwMhz;
    public float chromaGain;
    // --- 受像機 ---
    public float chromaBwMhz;  // 検波後の色差ローパス (cos 側: NTSC は I、PAL は V)
    public float hPll;
    public float burstPll;
    public float contrast;
    public float brightness;
    public float saturation;
    public float hueDeg;
    public uint acc;
    public uint colorKiller; // 0: なし、1: バーストの振幅、2: バーストの位相 (killer.rs)
    public uint palDelayLine;
    public uint outputLinear; // 1: 出力をシーンリニア (2.2 乗) にする
    public float vcxoOffsetHz; // 受像機の色副搬送波発振器の周波数ずれ [Hz]
    // --- エンコーダ (続き) ---
    public float encBlack;     // 黒レベル [IRE] (セットアップ)
    public float burstLevel;   // バースト振幅 (規格値 = 1)
    public float txExp;        // 送出側のガンマ補正の指数 (2.2 / γ)
    // --- 受像機 (続き) ---
    public float decBlack;     // 受像機が想定する黒レベル [IRE]
    public float rxExp;        // ブラウン管のガンマの補正の指数 (γ / 2.2)
    public float chromaBwBMhz; // 検波後の色差ローパス (sin 側: NTSC は Q、PAL は U)
    public float lumaShelfMhz;
    public float lumaShelfDb;
    public float chromaShelfMhz;
    public float chromaShelfDb;
    // NTSC の色差マトリクス (検波出力 (a, b) → R-Y, G-Y, B-Y)
    public float mR0, mR1, mG0, mG1, mB0, mB1;
    public float vPeriod;      // 垂直発振器の自走周期 [ライン]
    public float vSyncWindow;  // 垂直同期を受け付ける窓 (自走周期に対する割合)
    public float vAlpha;       // 垂直同期分離の積分回路の係数 (1 サンプルあたり)
    public float verticalPosition;
    // --- ストリーム (ホストが通算ラインから求める) ---
    public uint startSlot;     // このフィールドの最初のラインのリングバッファの位置
    public uint validBefore;   // このフィールドの手前に途切れずに続いているライン数
    public uint reset;         // 1: ストリームが途切れた (最初のフィールド・シーク)。フィールドをまたぐ状態を初期化する
    public float killerThresholdIre; // カラーキラーの検出閾値 [IRE] (バースト振幅)
}

/// フィールドの新しいラインごとの中間結果
public struct LineInfo
{
    public float syncEdge;   // 検出した同期の後縁 (なければ負)
    public float correction; // AFC の補正量 [サンプル]
    public float chromaSkew; // 色の搬送波のずれ [サンプル] (Field::chroma_skew)。ホストが書き、vhsBurstLock が使って 0 に戻す
    public float pad0;
    public float amp;        // バースト包絡線のピーク
    public float vStart;     // ラインの頭での垂直同期分離の積分値
    public float vMin;
    public float vMax;
}

/// 1 スレッドが受け持つサンプル数 (ホストのディスパッチ数もこれに合わせる)
public static const int CHUNK = 64;
/// フィールド単位の逐次処理のワークグループの大きさ。PAL の 313 ラインを 1 周で受け持てる大きさにする
/// (WebGPU の既定の上限 256 を超えるので、wgpu ではアダプタの上限を要求する)
public static const int SERIAL_THREADS = 320;
/// リングバッファに持つフィールド数 (decoder.rs の DISPLAY_FIELDS)
public static const int RING_FIELDS = 3;
/// ウォームアップで初期状態の影響をどこまで小さくするか
static const float WARMUP_EPS = 1e-6;

/// [0] だけ使う
StructuredBuffer<CompositeParams> paramBuffer;

/// 入力画像 (RGB、srcWidth × srcHeight)。vhsPrepare が有効映像の大きさへ縮小・拡大して読む
Texture2D<float4> srcImage;
/// 出力画像 (activeWidth × 2·fieldLines)。窓の行の偶奇の行だけ書く
[format("rgba32f")]
WTexture2D<float4> dstImage;

/// 帯域制限前の映像信号 (フレームの全行 = 2·fieldLines × activeWidth)。
/// xyz = Y [IRE]、cos 側 (NTSC は I、PAL は PAL スイッチを掛ける前の V)、sin 側 (Q / U)
RWStructuredBuffer<float4> video;
/// コンポジット信号 (rasterLines × lineSamples、帰線区間込み)
RWStructuredBuffer<float> signal;
/// AFC 補正後の信号のリングバッファ (ring × lineSamples)
RWStructuredBuffer<float> aligned;
/// Y/C 分離後の輝度・色のリングバッファ (2 × ring × lineSamples。前半が輝度、後半が色)
RWStructuredBuffer<float> ycRing;
/// 同期検波後の色差 (fieldLines × activeWidth × 2)。[2i] = cos 側 (I / ±V)、[2i + 1] = sin 側 (Q / U)
RWStructuredBuffer<float> detected;
/// ラインごとの検波条件のリングバッファ: x = 副搬送波の基準位相, y = PAL スイッチ, z = 色差のゲイン,
/// w = 色の搬送波のずれ (chromaSlip)
RWStructuredBuffer<float4> lineRefs;
/// フィールドの新しいライン (streamLines) の中間結果
RWStructuredBuffer<LineInfo> lines;
/// フィールドをまたぐ状態 (ST_* の位置)
RWStructuredBuffer<float> state;
/// ホストがフィールドごとに書く VBI のデータ・試験信号。[0, rasterLines) はバッファのラインごとの
/// データの番号 (なければ負)、その後ろに番号ごとの Y・C (それぞれ lineSamples) が並ぶ。
/// Y はブランキングを 0 とした輝度 (帯域制限の前に足す)、C は色副搬送波 (変調の後に足す)
StructuredBuffer<float> vbi;

// state の位置。時刻はこのフィールドの最初のラインを 0 とするライン単位 (フィールドの終わりで差し引く)
static const int ST_HPOS = 0;          // AFC の同期後縁位置
static const int ST_V = 1;             // 垂直同期分離の積分値
static const int ST_ARMED = 2;         // 積分値が下がって次のトリガを受け付ける
static const int ST_V_LAST = 3;        // 直前の垂直発振器のトリガの時刻
static const int ST_V_FREE_HOLD = 4;   // これより前には自走でトリガしない
static const int ST_V_DELAY = 5;       // 積分回路の遅れ [ライン]
static const int ST_RETRACE_COUNT = 6;
static const int ST_RETRACES = 7;      // 帰線の位置 (8 個、新しいものが後ろ)
static const int MAX_RETRACES = 8;
static const int ST_J0 = 15;           // 表示する窓の 1 行目のライン (このフィールドの最初のラインから)
static const int ST_ROW0 = 16;         // 窓の行の偶奇
static const int ST_OLDEST = 17;       // リングバッファに残っている最も古いライン
static const int ST_PLL_VALID = 18;
static const int ST_PLL_PREV = 19;
static const int ST_IDENT_VOTE = 20;
static const int ST_IDENT_PREV_VALID = 21;
static const int ST_IDENT_PREV_MU = 22;
static const int ST_V_ALPHA = 23;      // ST_V_DELAY を求めたときの積分回路の係数
static const int ST_KILL_X = 24;       // カラーキラー (killer.rs): バーストの位相差の平均 (複素数)
static const int ST_KILL_Y = 25;
static const int ST_KILL_LINES = 26;   // リセットしてからのライン数 (KILL_COUNT_MAX で止める)
static const int ST_KILLED = 27;
static const int ST_KILL_HIST = 28;    // 直前の KILL_LAG ラインの (位相, 重み)。古いものが前
static const int KILL_LAG = 8;
static const int ST_KILL_LEVEL = 44;   // バースト振幅の平均 [IRE]
public static const int STATE_FLOATS = 48;

/// 位相判定のカラーキラーの定数 (killer.rs)
static const float KILL_AVERAGE_LINES = 256.0;
static const float KILL_COUNT_MAX = 1024.0;
static const float KILL_FLOOR_IRE = 0.5;
static const float KILL_COHERENCE_ON = 0.53;
static const float KILL_COHERENCE_OFF = 0.47;

/// 積分回路のトリガ・再アームのしきい値
static const float V_TRIGGER = 0.5;
static const float V_REARM = 0.3;

CompositeParams params() { return paramBuffer[0]; }

Standard currentStandard() { return standardFor(params().standard); }

int ceilDiv(int a, int b) { return (a + b - 1) / b; }

int ringLines(Standard s) { return RING_FIELDS * s.rasterLines; }

/// ycRing の色の領域の先頭
int chromaBase(Standard s) { return ringLines(s) * s.lineSamples; }

/// このフィールドの最初のラインから rel ライン目のリングバッファの位置
int ringSlot(Standard s, int rel)
{
    int ring = ringLines(s);
    int k = (int(params().startSlot) + rel) % ring;
    return k < 0 ? k + ring : k;
}

/// このフィールドの新しいライン数
int newLines(Standard s) { return s.streamLines(params().parity); }

/// 受像機の黒レベルの Levels
Levels decoderLevels(Standard s)
{
    Levels lv = s.ire;
    lv.black = params().decBlack;
    return lv;
}

// ---------------------------------------------------------------------------
// エンコーダ
// ---------------------------------------------------------------------------

/// vhsPrepare の 1 ワークグループが受け持つ出力のタイル (TILE_W 画素 × TILE_R 行)
public static const int PREPARE_TILE_W = 32;
public static const int PREPARE_TILE_R = 4;
/// タイルの入力の範囲を置く groupshared の大きさ (float3 で 15 KB。WebGPU の既定の上限 16 KB に収める)。
/// 1920×1080 → 754×480 ではおよそ 86 × 14 画素。これより大きな縮小率では直接読む経路になる
static const int PREPARE_TILE_TEXELS = 1280;
groupshared float3 gTile[PREPARE_TILE_TEXELS];

float3 loadSource(int x, int y, bool linear)
{
    float3 c = srcImage.Load(int3(x, y, 0)).rgb;
    return linear ? sanitize(c) : c;
}

/// 入力の画素を有効映像の大きさ (activeWidth × 2·fieldLines) に合わせて読み、帯域制限前の Y / 色差 [IRE] にする。
///
/// 入力 1 枚につき 1 回だけ、両フィールドの行をまとめて作る (ホストは入力を差し替えたときだけ
/// このカーネルを流し、フィールドごとのカーネルはここで作った値を読む)。
/// エンコーダのウォームアップで同じ画素を何度も変換しないためでもある。
///
/// 縮小は 1 出力画素あたり数十回の読み込みになり、テクスチャの読み込みで律速される。
/// ワークグループのタイルが使う入力の範囲を 1 回だけ groupshared に読み、隣り合う出力画素で使い回す
[shader("compute")]
[numthreads(PREPARE_TILE_W, PREPARE_TILE_R, 1)]
void vhsPrepare(uint3 gid : SV_GroupID, uint3 gtid : SV_GroupThreadID)
{
    Standard s = currentStandard();
    int2 size = int2(int(params().srcWidth), int(params().srcHeight));
    int2 dst = int2(s.activeWidth, 2 * s.fieldLines);
    bool linear = params().inputLinear != 0;
    int x0 = int(gid.x) * PREPARE_TILE_W;
    int r0 = int(gid.y) * PREPARE_TILE_R;
    int x = x0 + int(gtid.x);
    int row = r0 + int(gtid.y);
    bool inside = x < dst.x && row < dst.y;
    float3 rgb = float3(0.0);

    if (all(size == dst))
    {
        if (!inside)
            return;
        rgb = loadSource(x, row, linear);
    }
    else
    {
        // LinearFrame::resized と同じ分離可能な三角フィルタ (縦横それぞれ重みの和で正規化)
        ResampleAxis ax = ResampleAxis(min(x, dst.x - 1), size.x, dst.x);
        ResampleAxis ay = ResampleAxis(min(row, dst.y - 1), size.y, dst.y);
        // タイル全体が使う入力の範囲 (重みの範囲は出力の位置に対して単調)
        int tx0 = ResampleAxis(x0, size.x, dst.x).lo;
        int tx1 = ResampleAxis(min(x0 + PREPARE_TILE_W, dst.x) - 1, size.x, dst.x).hi;
        int ty0 = ResampleAxis(r0, size.y, dst.y).lo;
        int ty1 = ResampleAxis(min(r0 + PREPARE_TILE_R, dst.y) - 1, size.y, dst.y).hi;
        int tw = tx1 - tx0;
        int texels = tw * (ty1 - ty0);
        // タイルごとに一様な条件なので、バリアをこの中に置ける
        bool cached = texels <= PREPARE_TILE_TEXELS;
        if (cached)
        {
            int flat = int(gtid.y) * PREPARE_TILE_W + int(gtid.x);
            for (int k = flat; k < texels; k += PREPARE_TILE_W * PREPARE_TILE_R)
                gTile[k] = loadSource(tx0 + k % tw, ty0 + k / tw, linear);
            GroupMemoryBarrierWithGroupSync();
        }
        if (!inside)
            return;

        float3 acc = float3(0.0);
        float wsumX = 0.0;
        float wsumY = 0.0;
        for (int j = ax.lo; j < ax.hi; j++)
            wsumX += ax.weight(j);
        for (int i = ay.lo; i < ay.hi; i++)
        {
            float wy = ay.weight(i);
            if (wy <= 0.0)
                continue;
            wsumY += wy;
            float3 rowAcc = float3(0.0);
            for (int j = ax.lo; j < ax.hi; j++)
            {
                float3 c = cached ? gTile[(i - ty0) * tw + (j - tx0)] : loadSource(j, i, linear);
                rowAcc += c * ax.weight(j);
            }
            acc += rowAcc * wy;
        }
        rgb = acc / max(wsumX * wsumY, 1e-20);
    }
    if (linear)
    {
        // rarvs-ntsc の VideoFrame::copy_from_linear と同じ表示用の値への変換
        rgb = pow(min(rgb, float3(1.0)), float3(1.0 / 2.2));
    }

    // 送出側のガンマ補正: 入力 (sRGB ≒ 2.2 乗) を線形に戻してから 1/γ 乗する
    float txExp = params().txExp;
    if (abs(txExp - 1.0) > 1e-6)
        rgb = pow(max(rgb, float3(0.0)), float3(txExp));

    Levels lv = s.ire;
    lv.black = params().encBlack;
    float span = lv.span();
    float y = lv.black + span * dot(rgb, float3(0.299, 0.587, 0.114));
    float i;
    float q;
    if (s.pal)
    {
        // PAL スイッチ (V の符号) はフィールドとラインで決まるので、エンコーダで掛ける
        float2 vu = palVuFromRgb(rgb, span);
        i = vu.x;
        q = vu.y;
    }
    else
    {
        i = span * dot(rgb, float3(0.5959, -0.2746, -0.3213));
        q = span * dot(rgb, float3(0.2115, -0.5227, 0.3112));
    }
    video[row * s.activeWidth + x] = float4(y, i, q, 0.0);
}



/// スレッド = (バッファのライン, CHUNK サンプルのチャンク)。帰線区間込みの全ラスタを書く
[shader("compute")]
[numthreads(64, 1, 1)]
void vhsEncode(uint3 tid : SV_DispatchThreadID)
{
    Standard s = currentStandard();
    int ls = s.lineSamples;
    int chunks = ceilDiv(ls, CHUNK);
    int l = int(tid.x) / chunks;
    int chunk = int(tid.x) % chunks;
    if (l >= s.rasterLines)
        return;

    CompositeParams P = params();
    Levels lv = s.ire;
    lv.black = P.encBlack;
    float aBw = s.pal ? P.uvBwMhz : P.iBwMhz;
    float bBw = s.pal ? P.uvBwMhz : P.qBwMhz;
    var yLp = Cascade<2>.butterLowpassAt(P.lumaBwMhz * 1e6, s.fs);
    var iLp = Cascade<1>.butterLowpassAt(aBw * 1e6, s.fs);
    var qLp = Cascade<1>.butterLowpassAt(bBw * 1e6, s.fs);
    int warmup = max(yLp.decaySamples(WARMUP_EPS), max(iLp.decaySamples(WARMUP_EPS), qLp.decaySamples(WARMUP_EPS)));
    // I/Q (U/V) のフィルタの遅れに合わせ、色差は群遅延のぶん先の画素から読む (実機の Y/C 遅延の整合)
    float yDelay = yLp.groupDelay(1e3, s.fs);
    int iLead = int(max(round(iLp.groupDelay(1e3, s.fs) - yDelay), 0.0));
    int qLead = int(max(round(qLp.groupDelay(1e3, s.fs) - yDelay), 0.0));
    int n0 = chunk * CHUNK;
    int n1 = min(n0 + CHUNK, ls);
    int start = max(0, n0 - warmup);

    uint sl = s.streamLineLow(l, P.frameNo, P.parity);
    LineDesc d = rasterLineDesc(s, P.frameNo, P.parity, l);
    int base = s.linePhaseBaseAt(sl);
    float sv = s.vSwitchAt(sl);
    int2 span = d.videoSpan(s);
    // 映像の入るラインなら、このフィールドの何行目の画像か (バッファ末尾の次のフィールドのラインは入らない)
    int imageLine = (d.imageRow >= 0 && (d.imageRow & 1) == int(P.parity)) ? d.imageRow / 2 : -1;
    int2 readSpan = imageLine >= 0 ? int2(span.x, min(span.y, ls)) : int2(0, 0);
    int videoRow = (2 * imageLine + int(P.parity)) * s.activeWidth - s.activeStart;
    float3 p0 = syncPulse(s, d.half0, 0, float(s.syncEnd));
    float3 p1 = syncPulse(s, d.half1, 1, float(s.syncEnd));
    // VBI のデータ・試験信号 (映像のないラインと、半ラインの映像のない側)
    int vbiSlot = d.video != VIDEO_FULL ? int(vbi[l]) : -1;
    int vbiY = s.rasterLines + 2 * vbiSlot * ls;
    int vbiC = vbiY + ls;

    // NTSC は I/Q 軸 (U/V から 33°)、PAL は U/V 軸
    float rot = s.pal ? PAL_CHROMA_ROTATION : 33.0 * PI / 180.0;
    float burstAmp = lv.burst * max(P.burstLevel, 0.0);
    float burstHalf = burstAmp * FRAC_1_SQRT_2;
    int offset = l * ls;
    // 4fsc では副搬送波の位相は 90° 刻みなので、cos/sin は 4 象限ぶんの表で足りる
    float4 cosIq;
    float4 sinIq;
    [ForceUnroll]
    for (int k = 0; k < 4; k++)
    {
        float a = float(k) * FRAC_PI_2 + rot;
        cosIq[k] = cos(a);
        sinIq[k] = sin(a);
    }

    for (int n = start; n < n1; n++)
    {
        float2 cov = pulseCoverage(p0, p1, n);
        bool inVideo = n >= span.x && n < span.y;
        bool pulse = cov.x > 0.0 || cov.y > 0.0;
        float y = lv.blank;
        float i = 0.0;
        float q = 0.0;
        if (pulse)
            y += (lv.sync - lv.blank) * (cov.x + cov.y);
        else if (inVideo)
            y = (n >= readSpan.x && n < readSpan.y) ? video[videoRow + n].x : lv.black;
        if (!pulse)
        {
            int ni = n + iLead;
            if (ni >= readSpan.x && ni < readSpan.y)
                i = sv * video[videoRow + ni].y; // PAL スイッチ (NTSC は sv = 1)
            int nq = n + qLead;
            if (nq >= readSpan.x && nq < readSpan.y)
                q = video[videoRow + nq].z;
        }
        if (vbiSlot >= 0 && !inVideo)
            y += vbi[vbiY + n];
        y = yLp.process(y);
        i = iLp.process(i);
        q = qLp.process(q);
        if (n < n0)
            continue; // ウォームアップ

        int k = (n + base) & 3;
        float c = P.chromaGain * (q * sinIq[k] + i * cosIq[k]);
        if (d.burst && n >= s.burstStart && n < s.burstEnd)
        {
            if (s.pal)
                c += burstHalf * palBurstWave(sv, k); // -U 軸から V 側へ ±45°
            else
                c -= burstAmp * sin4(k);
        }
        if (vbiSlot >= 0 && !(n >= span.x && n < span.y))
            c += vbi[vbiC + n];
        signal[offset + n] = y + c;
    }
}

// ---------------------------------------------------------------------------
// 受像機
// ---------------------------------------------------------------------------

/// 同期の後縁 (sync/2 を下から上へ横切る位置) を探す。左右対称の移動平均でならしてからスライスする
float findSyncEdge(int l, Standard s)
{
    static const int R = 4;
    int o = l * s.lineSamples;
    float thr = s.ire.sync / 2.0;
    float acc = 0.0;
    for (int k = 0; k < 2 * R + 1; k++)
        acc += signal[o + k];
    float normK = 1.0 / float(2 * R + 1);
    float prev = acc * normK;
    int lowRun = 0;
    for (int n = R + 1; n < s.activeStart - 10; n++)
    {
        acc += signal[o + n + R] - signal[o + n - R - 1];
        float cur = acc * normK;
        lowRun = prev < thr ? lowRun + 1 : 0;
        // 同期パルス幅の 1/4 以上低レベルが続いたあとの立ち上がりだけを採る
        if (lowRun >= 16 && prev < thr && cur >= thr)
        {
            float t = (thr - prev) / (cur - prev);
            return float(n) - 1.0 + t;
        }
        prev = cur;
    }
    return -1.0;
}

// フィールド単位のカーネルの作業領域 (スレッド t がライン t を受け持つ。SERIAL_THREADS はどの方式のライン数より大きい)
groupshared float gA[SERIAL_THREADS];
groupshared float gB[SERIAL_THREADS];
groupshared float gC[SERIAL_THREADS];
groupshared float gD[SERIAL_THREADS];

/// 位相差を ±半ラインに折り返す
float wrapHalfLine(float d, float ls) { return d - ls * round(d / ls); }

/// 水平 AFC: 各ラインの同期を並列に検出し、発振器の追従 (フィールドをまたいで状態を持つ) を 1 スレッドで回す。
/// 発振器は次の同期の位置を予測し、検出した同期との差 (位相比較器は ±半ラインで折り返す) に追従係数を掛けて引き寄せる
[shader("compute")]
[numthreads(SERIAL_THREADS, 1, 1)]
void vhsSyncAfc(uint3 gtid : SV_GroupThreadID)
{
    Standard s = currentStandard();
    int t = int(gtid.x);
    int count = newLines(s);
    if (t < count)
        gA[t] = findSyncEdge(t, s);
    GroupMemoryBarrierWithGroupSync();
    if (t != 0)
        return;

    float ls = float(s.lineSamples);
    float half = 0.5 * ls;
    float syncEnd = float(s.syncEnd);
    float k = clamp(params().hPll, 0.0, 1.0);
    float pos = params().reset != 0 ? syncEnd : state[ST_HPOS];
    for (int i = 0; i < count; i++)
    {
        float edge = gA[i];
        float p = pos;
        if (edge >= 0.0)
            p = pos + k * wrapHalfLine(edge - pos, ls);
        // 同期が外れて流れていくときも、ラインの頭からの位置として持つ
        float rel = p - syncEnd;
        if (abs(rel) > half)
            p = syncEnd + wrapHalfLine(rel, ls);
        pos = p;
        lines[i].syncEdge = edge;
        lines[i].correction = p - syncEnd;
    }
    state[ST_HPOS] = pos;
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

/// AFC 補正でずらす前の信号。ずれが大きいときは前後のラインを続けた 3 ライン (中央がライン i) から読む
float shiftSource(int i, int k, bool wide, int count, Standard s)
{
    int ls = s.lineSamples;
    float fill = s.ire.blank;
    if (!wide)
        return (k >= 0 && k < ls) ? signal[i * ls + k] : fill;
    if (k < 0 || k >= 3 * ls)
        return fill;
    int seg = k / ls;
    int li = i - 1 + seg;
    if (li < 0 || li >= count)
        return fill;
    return signal[li * ls + k - seg * ls];
}

/// AFC 補正後のラインをリングバッファへ書く (filter.rs の fractional_shift、decoder.rs の shift_across_lines)。
/// スレッド = (新しいライン, サンプル)
[shader("compute")]
[numthreads(64, 1, 1)]
void vhsShift(uint3 tid : SV_DispatchThreadID)
{
    Standard s = currentStandard();
    int ls = s.lineSamples;
    int count = newLines(s);
    int i = int(tid.x) / ls;
    int n = int(tid.x) % ls;
    if (i >= count)
        return;
    float shift = -lines[i].correction;
    // 小さいずれは 1 ラインだけで済ませる (はみ出すのは帰線区間の端だけ)
    bool wide = abs(shift) >= 16.0;
    float f = floor(shift);
    float frac = shift - f;
    int kk = (wide ? n + ls : n) - int(f);
    float out;
    if (frac == 0.0)
    {
        out = shiftSource(i, kk, wide, count, s);
    }
    else
    {
        float w[8];
        float sum = 0.0;
        [ForceUnroll]
        for (int j = 0; j < 8; j++)
        {
            w[j] = lanczos4(frac - float(j + 1 - 4));
            sum += w[j];
        }
        float acc = 0.0;
        [ForceUnroll]
        for (int j = 0; j < 8; j++)
            acc += (w[j] / sum) * shiftSource(i, kk - (j + 1 - 4), wide, count, s);
        out = acc;
    }
    aligned[ringSlot(s, i) * ls + n] = out;
}

/// 垂直同期分離の積分回路が、幅広パルスの始まりから何ライン遅れてしきい値を超えるか
/// (理想的な信号で求めておき、帰線の位置から差し引く。decoder.rs の vsync_delay)
float vsyncDelay(Standard s, float alpha)
{
    int ls = s.lineSamples;
    uint start = uint(floor(float(s.frameTotalLines) + s.vsyncLine0 - 1.0));
    float thr = s.ire.sync / 2.0;
    float v = 0.0;
    for (uint sl = start - 40u; sl < start + 12u; sl++)
    {
        LineDesc d = streamLineDesc(s, sl);
        float3 p0 = syncPulse(s, d.half0, 0, float(s.syncEnd));
        float3 p1 = syncPulse(s, d.half1, 1, float(s.syncEnd));
        for (int n = 0; n < ls; n++)
        {
            float cov = min(coverage(n, p0.x, p0.y) + coverage(n, p1.x, p1.y), 1.0);
            float x = s.ire.blank + (s.ire.sync - s.ire.blank) * cov;
            v += alpha * ((x < thr ? 1.0 : 0.0) - v);
            if (sl >= start && v > V_TRIGGER)
                return float(sl - start) + float(n) / float(ls);
        }
    }
    return 0.0;
}

/// 時刻 base + n/ls が target 以上になる最初の n (なければ ls)
int firstSampleAt(float base, float target, int ls)
{
    float lsf = float(ls);
    int n = int(clamp(floor((target - base) * lsf), 0.0, lsf));
    while (n > 0 && base + float(n - 1) / lsf >= target)
        n--;
    while (n < ls && !(base + float(n) / lsf >= target))
        n++;
    return n;
}

void pushRetrace(float r)
{
    int count = int(state[ST_RETRACE_COUNT]);
    if (count < MAX_RETRACES)
    {
        state[ST_RETRACES + count] = r;
        state[ST_RETRACE_COUNT] = float(count + 1);
        return;
    }
    for (int k = 1; k < MAX_RETRACES; k++)
        state[ST_RETRACES + k - 1] = state[ST_RETRACES + k];
    state[ST_RETRACES + MAX_RETRACES - 1] = r;
}

/// 垂直同期分離 (同期分離 → RC 積分 → しきい値) と、窓付きでトリガされる垂直発振器。
/// 最後に、帰線の位置から表示する窓 (j0, 行の偶奇) を決める。
///
/// 積分回路は線形なので、ラインごとの写像 v ← P·v + Q を並列に求めて各ラインの頭の値を出し、
/// ラインの中の最小・最大も並列に求める。しきい値を超えうるライン (垂直同期) だけ 1 スレッドでサンプルごとに回す
[shader("compute")]
[numthreads(SERIAL_THREADS, 1, 1)]
void vhsVertical(uint3 gtid : SV_GroupThreadID)
{
    Standard s = currentStandard();
    int t = int(gtid.x);
    int count = newLines(s);
    int ls = s.lineSamples;
    float alpha = params().vAlpha;
    float thr = s.ire.sync / 2.0;
    bool reset = params().reset != 0;

    if (t < count)
    {
        float p = 1.0;
        float q = 0.0;
        for (int n = 0; n < ls; n++)
        {
            float b = signal[t * ls + n] < thr ? 1.0 : 0.0;
            q += alpha * (b - q);
            p += alpha * (0.0 - p);
        }
        gA[t] = p;
        gB[t] = q;
    }
    GroupMemoryBarrierWithGroupSync();
    if (t == 0)
    {
        float v = reset ? 0.0 : state[ST_V];
        for (int i = 0; i < count; i++)
        {
            gC[i] = v;
            v = gA[i] * v + gB[i];
        }
        state[ST_V] = v;
    }
    GroupMemoryBarrierWithGroupSync();
    if (t < count)
    {
        float v = gC[t];
        float lo = v;
        float hi = v;
        for (int n = 0; n < ls; n++)
        {
            v += alpha * ((signal[t * ls + n] < thr ? 1.0 : 0.0) - v);
            lo = min(lo, v);
            hi = max(hi, v);
        }
        lines[t].vStart = gC[t];
        lines[t].vMin = lo;
        lines[t].vMax = hi;
    }
    GroupMemoryBarrierWithGroupSync();
    if (t != 0)
        return;

    CompositeParams P = params();
    float period = P.vPeriod;
    float window = clamp(P.vSyncWindow, 0.02, 0.9);
    float minGap = period * (1.0 - window);
    if (reset || state[ST_V_ALPHA] != alpha)
    {
        state[ST_V_DELAY] = vsyncDelay(s, alpha);
        state[ST_V_ALPHA] = alpha;
    }
    if (reset)
    {
        // 垂直発振器はすぐ引き込める状態にする。最初の 1 周期は自走でトリガしない
        state[ST_ARMED] = 1.0;
        state[ST_V_LAST] = -period * (1.0 - window);
        state[ST_V_FREE_HOLD] = period;
        state[ST_RETRACE_COUNT] = 0.0;
    }
    float delay = state[ST_V_DELAY];
    bool armed = state[ST_ARMED] != 0.0;
    float vLast = state[ST_V_LAST];
    float freeHold = state[ST_V_FREE_HOLD];
    for (int i = 0; i < count; i++)
    {
        float base = float(i);
        float freeAt = max(vLast + period, freeHold);
        int freeN = firstSampleAt(base, freeAt, ls);
        int syncN = firstSampleAt(base, vLast + minGap, ls);
        LineInfo info = lines[i];
        if (info.vMax > V_TRIGGER)
        {
            float v = info.vStart;
            for (int n = 0; n < ls; n++)
            {
                v += alpha * ((signal[i * ls + n] < thr ? 1.0 : 0.0) - v);
                if (v < V_REARM)
                    armed = true;
                if (armed && v > V_TRIGGER && n >= syncN)
                {
                    // 同期によるトリガ
                    float tt = base + float(n) / float(ls);
                    armed = false;
                    vLast = tt;
                    pushRetrace(tt - delay);
                    freeAt = vLast + period;
                }
                else if (n >= freeN)
                {
                    // 自走 (同期が来ない・窓の外)
                    vLast = freeAt;
                    pushRetrace(freeAt - delay);
                    freeAt = vLast + period;
                }
                else
                {
                    continue;
                }
                freeN = firstSampleAt(base, freeAt, ls);
                syncN = firstSampleAt(base, vLast + minGap, ls);
            }
        }
        else
        {
            // このラインでは同期のトリガは起きない (自走のトリガは 1 周期に 1 回)
            if (freeN < ls)
            {
                vLast = freeAt;
                pushRetrace(freeAt - delay);
            }
            if (info.vMin < V_REARM)
                armed = true;
        }
    }

    // --- 表示する窓 (垂直同期から決まる) ---
    int oldest = max(count - ringLines(s), -int(P.validBefore));
    float top = s.vsyncToActive();
    int retraces = int(state[ST_RETRACE_COUNT]);
    // まだ垂直同期を見ていない (電源投入直後): 信号どおりの位置に描く
    float a = s.vsyncLine(P.parity) - float(s.rasterFirst(P.parity)) + top + P.verticalPosition;
    float j0 = ceil(a - 0.25);
    for (int r = retraces - 1; r >= 0; r--)
    {
        float ar = state[ST_RETRACES + r] + top + P.verticalPosition;
        float jr = ceil(ar - 0.25);
        if (int(jr) + s.fieldLines <= count && int(jr) >= oldest)
        {
            a = ar;
            j0 = jr;
            break;
        }
    }
    state[ST_J0] = j0;
    state[ST_ROW0] = clamp(floor(2.0 * (j0 - a) + 0.5), 0.0, 1.0);
    state[ST_OLDEST] = float(oldest);

    // 時刻を次のフィールドの最初のラインからに直す
    float shiftBy = float(count);
    state[ST_ARMED] = armed ? 1.0 : 0.0;
    state[ST_V_LAST] = vLast - shiftBy;
    state[ST_V_FREE_HOLD] = freeHold - shiftBy;
    for (int r = 0; r < retraces; r++)
        state[ST_RETRACES + r] -= shiftBy;
}

/// くし形の相手: 副搬送波が 180° ずれたライン (NTSC は 1H、PAL は V の符号も揃う 2H 前)
int combLag(Standard s) { return s.pal ? PAL_COMB_LAG : 1; }

Biquad chromaBandpass(Standard s) { return Biquad.bandpassAt(s.fsc, 1.5, s.fs); }

Biquad lumaShelf(Standard s)
{
    return Biquad.highShelfAt(clamp(params().lumaShelfMhz, 0.01, 0.45 * s.fs * 1e-6) * 1e6, params().lumaShelfDb, s.fs);
}

/// 補正後のラインの色の搬送波が映像と一緒にずれている量 [サンプル] (decoder.rs の slip)
float chromaSlip(Standard s, int rel)
{
    return rel >= 0 ? lines[rel].chromaSkew - lines[rel].correction : lineRefs[ringSlot(s, rel)].w;
}

/// Y/C 分離 (ノッチ / ラインくし形) と受像機の輝度ハイシェルフ。スレッド = (新しいライン, CHUNK サンプルのチャンク)
[shader("compute")]
[numthreads(64, 1, 1)]
void vhsSeparate(uint3 tid : SV_DispatchThreadID)
{
    Standard s = currentStandard();
    int ls = s.lineSamples;
    int chunks = ceilDiv(ls, CHUNK);
    int i = int(tid.x) / chunks;
    int chunk = int(tid.x) % chunks;
    if (i >= newLines(s))
        return;

    int lag = combLag(s);
    // くし形はストリームの直前のラインを使う (途切れた直後はノッチ)
    bool useComb = params().ycMode == 1 && i - lag >= -int(params().validBefore);
    var nf = Cascade<1>.single(Biquad.notchAt(s.fsc, 1.0, s.fs));
    var bp = Cascade<1>.single(chromaBandpass(s));
    var shelf = Cascade<1>.single(lumaShelf(s));
    bool useShelf = !shelf.s[0].isIdentity();
    int yWarm = (useComb ? bp.decaySamples(WARMUP_EPS) : nf.decaySamples(WARMUP_EPS))
        + (useShelf ? shelf.decaySamples(WARMUP_EPS) : 0);
    int warmup = max(yWarm, bp.decaySamples(WARMUP_EPS));
    int n0 = chunk * CHUNK;
    int n1 = min(n0 + CHUNK, ls);
    int start = max(0, n0 - warmup);
    int cur = ringSlot(s, i) * ls;
    int prev = ringSlot(s, i - lag) * ls;
    // 相手のラインを、色の搬送波の位相が揃うようにずらす (decoder.rs の comb_partner)
    float slip = useComb ? chromaSlip(s, i) - chromaSlip(s, i - lag) : 0.0;
    slip -= 4.0 * round(slip / 4.0);
    bool turned = abs(slip) >= 1e-3;
    int whole = int(floor(slip));
    float w[8];
    float sum = 0.0;
    for (int j = 0; j < 8; j++)
    {
        w[j] = lanczos4(slip - floor(slip) - float(j - 3));
        sum += w[j];
    }
    for (int n = start; n < n1; n++)
    {
        float x = aligned[cur + n];
        float y;
        float c;
        if (useComb)
        {
            float partner = 0.0;
            if (turned)
            {
                for (int j = 0; j < 8; j++)
                {
                    int k = n - whole - (j - 3);
                    partner += (w[j] / sum) * ((k >= 0 && k < ls) ? aligned[prev + k] : s.ire.blank);
                }
            }
            else
            {
                partner = aligned[prev + n];
            }
            c = bp.process(0.5 * (x - partner));
            y = x - c;
        }
        else
        {
            y = nf.process(x);
            c = bp.process(x);
        }
        if (useShelf)
            y = shelf.process(y);
        if (n >= n0)
        {
            ycRing[cur + n] = y;
            ycRing[chromaBase(s) + cur + n] = c;
        }
    }
}

/// バースト検出と副搬送波 PLL・PAL アイデント (decoder.rs の lock_subcarrier)。
/// バーストの位相・振幅はラインごとに並列に、PLL とアイデントの漸化式 (フィールドをまたぐ) は 1 スレッドで回す
[shader("compute")]
[numthreads(SERIAL_THREADS, 1, 1)]
void vhsBurstLock(uint3 gtid : SV_GroupThreadID)
{
    Standard s = currentStandard();
    int t = int(gtid.x);
    int count = newLines(s);
    int ls = s.lineSamples;
    if (t < count)
    {
        // バーストゲートはテープ再生時の包絡線の遅れも含むよう広めに取る。
        // 位相は全体の和から、振幅 (ACC 用) は 1 周期ごとの包絡線のピークから求める
        int o = ringSlot(s, t) * ls;
        float zr = 0.0;
        float zi = 0.0;
        float amp = 0.0;
        for (int cyc = s.burstStart; cyc < s.burstEnd + 16; cyc += 4)
        {
            float cr = 0.0;
            float ci = 0.0;
            for (int n = cyc; n < cyc + 4; n++)
            {
                float c = ycRing[chromaBase(s) + o + n];
                cr += c * cos4(n & 3);
                ci -= c * sin4(n & 3);
            }
            zr += cr;
            zi += ci;
            amp = max(amp, 0.5 * sqrt(cr * cr + ci * ci));
        }
        lines[t].amp = amp;
        // 副搬送波の位相は時間軸の補正では動かない。色が映像と一緒にずれたぶんの回転 (1 サンプル = 90°) を除いて PLL を回す
        float slip = chromaSlip(s, t);
        float turn = -FRAC_PI_2 * slip;
        lines[t].chromaSkew = 0.0;
        gC[t] = slip;
        gA[t] = wrapAngle(atan2(zi, zr) - FRAC_PI_2 - turn); // バースト相関の位相 μ
        gB[t] = amp;
        // 位相判定のカラーキラーの重み: ゲート全体で測った振幅で正規化する
        float level = 2.0 / float(s.burstEnd - s.burstStart) * sqrt(zr * zr + zi * zi);
        gD[t] = level / (level + KILL_FLOOR_IRE);
    }
    GroupMemoryBarrierWithGroupSync();
    if (t != 0)
        return;

    CompositeParams P = params();
    if (P.reset != 0)
    {
        state[ST_PLL_VALID] = 0.0;
        state[ST_IDENT_VOTE] = 0.0;
        state[ST_IDENT_PREV_VALID] = 0.0;
        state[ST_KILL_X] = 0.0;
        state[ST_KILL_Y] = 0.0;
        state[ST_KILL_LINES] = 0.0;
        state[ST_KILL_LEVEL] = 0.0;
        state[ST_KILLED] = 1.0;
    }

    // カラーキラーの位相判定 (killer.rs): 8 ライン前のバーストとの位相差が平均して残る量で、フィールド全体の色を決める
    float2 killAvg = float2(state[ST_KILL_X], state[ST_KILL_Y]);
    float killLines = state[ST_KILL_LINES];
    float killLevel = state[ST_KILL_LEVEL];
    for (int i = 0; i < count; i++)
    {
        float2 prev = i < KILL_LAG ? float2(state[ST_KILL_HIST + 2 * i], state[ST_KILL_HIST + 2 * i + 1])
                                   : float2(gA[i - KILL_LAG], gD[i - KILL_LAG]);
        killLines = min(killLines + 1.0, KILL_COUNT_MAX);
        if (killLines <= float(KILL_LAG))
            continue;
        float w = max(1.0 / (killLines - float(KILL_LAG)), 1.0 / KILL_AVERAGE_LINES);
        float d = gA[i] - prev.x;
        killAvg += w * (gD[i] * prev.y * float2(cos(d), sin(d)) - killAvg);
        killLevel += w * (KILL_FLOOR_IRE * gD[i] / (1.0 - gD[i]) - killLevel);
    }
    for (int h = 0; h < KILL_LAG; h++)
    {
        state[ST_KILL_HIST + 2 * h] = gA[count - KILL_LAG + h];
        state[ST_KILL_HIST + 2 * h + 1] = gD[count - KILL_LAG + h];
    }
    bool phaseKilled = sqrt(length(killAvg)) < (state[ST_KILLED] != 0.0 ? KILL_COHERENCE_ON : KILL_COHERENCE_OFF);
    state[ST_KILL_X] = killAvg.x;
    state[ST_KILL_Y] = killAvg.y;
    state[ST_KILL_LINES] = killLines;
    state[ST_KILL_LEVEL] = killLevel;
    state[ST_KILLED] = phaseKilled ? 1.0 : 0.0;

    float step = float(s.linePhaseStep()) * FRAC_PI_2;
    float k = clamp(P.burstPll, 0.0, 1.0);
    // VCXO が 1 ラインのあいだに余分に進む位相 (1 次ループなので定常位相誤差として残る)
    float drift = TAU * P.vcxoOffsetHz * (float(ls) / s.fs);
    float gain0 = P.saturation / decoderLevels(s).span();
    bool pllValid = state[ST_PLL_VALID] != 0.0;
    float phase = state[ST_PLL_PREV];
    float vote = state[ST_IDENT_VOTE];
    bool prevValid = state[ST_IDENT_PREV_VALID] != 0.0;
    float prevMu = state[ST_IDENT_PREV_MU];
    for (int i = 0; i < count; i++)
    {
        float mu = gA[i];
        float amp = gB[i];
        bool valid = amp >= 3.0;
        uint sl = s.streamLineLow(i, P.frameNo, P.parity);
        float sv = 1.0;
        if (s.pal)
        {
            // アイデント: 隣り合うラインの μ の差は (ライン当たりの位相の進み) - 90°·sV
            float alt = s.vSwitchAt(sl);
            if (valid && prevValid)
            {
                float d = wrapAngle(mu - prevMu - step);
                if (abs(d) > FRAC_PI_4 && abs(d) < 3.0 * FRAC_PI_4)
                    vote = 0.95 * vote - (d < 0.0 ? -1.0 : 1.0) * alt;
            }
            prevValid = valid;
            prevMu = mu;
            sv = vote < 0.0 ? -alt : alt;
        }
        // バーストから測った副搬送波位相
        float measured = s.pal ? palBurstPhase(mu, sv) : mu;
        if (!pllValid)
        {
            phase = measured;
        }
        else
        {
            float pred = wrapAngle(phase + step + drift);
            if (!valid)
                phase = pred;
            else if (k >= 1.0)
                phase = measured; // 即時同期 (ラインごとにバーストへ合わせる)
            else
                phase = pred + k * wrapAngle(measured - pred);
        }
        pllValid = true;

        float gain = gain0;
        if (P.acc != 0)
        {
            // 位相判定では、バーストが途切れたラインのゲインを平均の振幅で決める (killer.rs の level)
            float level = P.colorKiller == 2 && !valid ? max(amp, killLevel) : amp;
            gain *= min(s.ire.burst / max(level, 1e-3), 8.0);
        }
        if ((P.colorKiller == 1 && amp < P.killerThresholdIre)
            || (P.colorKiller == 2 && (phaseKilled || amp < KILL_FLOOR_IRE)))
            gain = 0.0;
        lineRefs[ringSlot(s, i)] = float4(phase - FRAC_PI_2 * gC[i], sv, gain, gC[i]);
    }
    state[ST_PLL_VALID] = pllValid ? 1.0 : 0.0;
    state[ST_PLL_PREV] = phase;
    state[ST_IDENT_VOTE] = vote;
    state[ST_IDENT_PREV_VALID] = prevValid ? 1.0 : 0.0;
    state[ST_IDENT_PREV_MU] = prevMu;
}

/// 表示する窓の k 行目のライン (このフィールドの最初のラインから) と、それがリングバッファにあるか
int windowLine(int k) { return int(state[ST_J0]) + k; }
bool lineOk(Standard s, int j) { return j >= int(state[ST_OLDEST]) && j < newLines(s); }

/// 検波後の色差ローパス (2 次 Butterworth + 色差ハイシェルフ)
Cascade<2> chromaLowpass(Standard s, float bwMhz)
{
    Cascade<2> c;
    c.s[0] = Cascade<1>.butterLowpassAt(max(bwMhz, 0.01) * 1e6, s.fs).s[0];
    c.s[1] = Biquad.highShelfAt(clamp(params().chromaShelfMhz, 0.01, 0.45 * s.fs * 1e-6) * 1e6, params().chromaShelfDb, s.fs);
    return c;
}

/// 同期検波。スレッド = (窓の行, CHUNK 画素のチャンク)
[shader("compute")]
[numthreads(64, 1, 1)]
void vhsDemod(uint3 tid : SV_DispatchThreadID)
{
    Standard s = currentStandard();
    int aw = s.activeWidth;
    int ls = s.lineSamples;
    int chunks = ceilDiv(aw, CHUNK);
    int k = int(tid.x) / chunks;
    int chunk = int(tid.x) % chunks;
    if (k >= s.fieldLines)
        return;
    int x0 = chunk * CHUNK;
    int x1 = min(x0 + CHUNK, aw);
    int d = 2 * k * aw;
    int j = windowLine(k);
    if (!lineOk(s, j))
    {
        for (int x = x0; x < x1; x++)
        {
            detected[d + 2 * x] = 0.0;
            detected[d + 2 * x + 1] = 0.0;
        }
        return;
    }

    CompositeParams P = params();
    var lpA = chromaLowpass(s, P.chromaBwMhz);
    var lpB = chromaLowpass(s, P.chromaBwBMhz);
    // 輝度遅延線: 実機は色の経路 (バンドパス + 復調後のローパス) の遅れに合わせて輝度を遅らせる。
    // ここでは同じだけ色を前へ出す
    float lumaDelay = P.ycMode == 1 ? 0.0 : Biquad.notchAt(s.fsc, 1.0, s.fs).groupDelay(1e3, s.fs);
    float bpDelay = chromaBandpass(s).groupDelay(s.fsc, s.fs);
    int leadA = int(max(round(bpDelay + lpA.groupDelay(1e3, s.fs) - lumaDelay), 0.0));
    int leadB = int(max(round(bpDelay + lpB.groupDelay(1e3, s.fs) - lumaDelay), 0.0));
    int warmup = max(lpA.decaySamples(WARMUP_EPS), lpB.decaySamples(WARMUP_EPS));
    int nLo = s.activeStart + x0 + min(leadA, leadB);
    int nHi = s.activeStart + x1 + max(leadA, leadB);
    int start = max(0, nLo - warmup);

    // NTSC は I/Q 軸 (U/V から 33°) で検波する。PAL は U/V 軸のまま
    float hue = s.pal ? palDemodHue(P.hueDeg) : P.hueDeg * PI / 180.0 + 33.0 * PI / 180.0;
    int o = ringSlot(s, j);
    float psi = lineRefs[o].x + hue;
    o *= ls;
    float4 cosT;
    float4 sinT;
    [ForceUnroll]
    for (int q = 0; q < 4; q++)
    {
        float ang = float(q) * FRAC_PI_2 + psi;
        cosT[q] = cos(ang);
        sinT[q] = sin(ang);
    }
    float a = 0.0;
    float b = 0.0;
    for (int n = start; n < nHi; n++)
    {
        // ラインの終わりを越えたぶんは最後の値を保つ
        if (n < ls)
        {
            float c = 2.0 * ycRing[chromaBase(s) + o + n];
            a = lpA.process(c * cosT[n & 3]);
            b = lpB.process(c * sinT[n & 3]);
        }
        int xa = n - s.activeStart - leadA;
        if (xa >= x0 && xa < x1)
            detected[d + 2 * xa] = a;
        int xb = n - s.activeStart - leadB;
        if (xb >= x0 && xb < x1)
            detected[d + 2 * xb + 1] = b;
    }
}

/// 輝度・色差 → RGB。窓の k 行目を出力の行 2·k + row0 に書く
[shader("compute")]
[numthreads(8, 8, 1)]
void vhsResolve(uint3 tid : SV_DispatchThreadID)
{
    Standard s = currentStandard();
    int x = int(tid.x);
    int k = int(tid.y);
    int aw = s.activeWidth;
    if (x >= aw || k >= s.fieldLines)
        return;

    CompositeParams P = params();
    Levels lv = decoderLevels(s);
    int j = windowLine(k);
    float y = -lv.black;
    float u = 0.0;
    float v = 0.0;
    if (lineOk(s, j))
    {
        int slot = ringSlot(s, j);
        float4 ref = lineRefs[slot];
        y = ycRing[slot * s.lineSamples + x + s.activeStart] - lv.black;
        float da = detected[2 * (k * aw + x)];
        float db = detected[2 * (k * aw + x) + 1];
        if (s.pal)
        {
            v = da * ref.y * ref.z;
            u = db * ref.z;
            if (P.palDelayLine != 0 && k > 0 && lineOk(s, j - 1))
            {
                // 1H 遅延線で前のラインと色差を平均する
                float4 pr = lineRefs[ringSlot(s, j - 1)];
                float pa = detected[2 * ((k - 1) * aw + x)];
                float pb = detected[2 * ((k - 1) * aw + x) + 1];
                float2 vu = palDelayLine(float2(v, u), float2(pa * pr.y * pr.z, pb * pr.z));
                v = vu.x;
                u = vu.y;
            }
        }
        else
        {
            u = da * ref.z; // I
            v = db * ref.z; // Q
        }
    }

    float yy = y / lv.span() * P.contrast + P.brightness;
    float3 rgb;
    if (s.pal)
        rgb = palRgbFromUv(yy, u, v);
    else
        rgb = float3(yy + P.mR0 * u + P.mR1 * v, yy + P.mG0 * u + P.mG1 * v, yy + P.mB0 * u + P.mB1 * v);
    // ブラウン管のガンマ: 電圧 → 光 (γ 乗) を、出力先 (sRGB ≒ 2.2 乗) の符号値に直す
    if (abs(P.rxExp - 1.0) > 1e-6)
        rgb = pow(max(rgb, float3(0.0)), float3(P.rxExp));
    rgb = saturate(rgb);
    if (P.outputLinear != 0)
        rgb = pow(rgb, float3(2.2));
    int row = 2 * k + int(state[ST_ROW0]);
    dstImage.Store(uint2(x, row), float4(rgb, 1.0));
}
