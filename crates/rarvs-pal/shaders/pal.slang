// PAL の色処理・バースト・アイデント (crates/rarvs-pal の移植)。
//
// PAL のタイミング表 (palStandard) は当面 timing.slang に残す。
// ここにはコンポジットのエンコーダ / 受像機が使う PAL 固有の計算だけを置く。
module pal;

import timing;

/// ラインくし形の相手 (PAL は V の符号も揃う 2H 前)
public static const int PAL_COMB_LAG = 2;
/// PAL の色副搬送波は U/V 軸のまま (NTSC の 33° 回転はない)
public static const float PAL_CHROMA_ROTATION = 0.0;

/// PAL の V, U。V は PAL スイッチを掛ける前の値。`span` は 100 IRE
public float2 palVuFromRgb(float3 rgb, float span)
{
    float v = span * dot(rgb, float3(0.615, -0.515, -0.100));
    float u = span * dot(rgb, float3(-0.147, -0.289, 0.436));
    return float2(v, u);
}

/// U/V → RGB (U, V は Y と同じ尺度)
public float3 palRgbFromUv(float yy, float u, float v)
{
    return float3(yy + 1.140 * v, yy - 0.395 * u - 0.581 * v, yy + 2.032 * u);
}

/// スウィンギングバーストの搬送波 (振幅を除く)
public float palBurstWave(float sv, int k)
{
    return sv * cos4(k) - sin4(k);
}

/// バースト相関の位相 μ → 副搬送波位相 φ (μ = φ - 45°·sV)
public float palBurstPhase(float mu, float sv)
{
    return mu + FRAC_PI_4 * sv;
}

/// PAL スイッチ (通算ラインの偶奇とアイデントの向き s0)
public float palSwitchFromS0(int line, float s0)
{
    return ((line & 1) == 0) ? s0 : -s0;
}

/// 1 ラインぶんの PAL アイデント投票。バーストが弱いラインは 0
public float palIdentVote(float mu, float prevMu, float prevAmp, float amp, float step, int line)
{
    if (prevAmp < 3.0 || amp < 3.0)
        return 0.0;
    float d = wrapAngle(mu - prevMu - step);
    if (abs(d) > FRAC_PI_4 && abs(d) < 3.0 * FRAC_PI_4)
    {
        float sv = -sign(d);
        return ((line & 1) == 0) ? sv : -sv;
    }
    return 0.0;
}

/// 1H 遅延線で前のラインと色差を平均する
public float2 palDelayLine(float2 current, float2 previous)
{
    return 0.5 * (current + previous);
}

/// PAL の検波位相 (U/V 軸のまま。NTSC の +33° はない)
public float palDemodHue(float hueDeg)
{
    return hueDeg * PI / 180.0;
}
