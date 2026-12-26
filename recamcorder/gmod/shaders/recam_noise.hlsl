// Noise of the camcorder's sensor and amplifier (ps_3_0, for screenspace_general).
// It is drawn into the picture for the tape, one value for each of its pixels:
// noise that is still scaled afterwards comes out weaker in some rows than in
// others, which shows as stripes.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read
sampler Average : register(s1); // night vision: the picture in 8x8 pixels (see recam_night.hlsl)

// x, y: change with every field, z: rms of the noise by day,
// w: strength of the noise of night vision, 0 = day
float4 Noise : register(c0);
// x, y: size of the picture that is drawn; z, w: filmed part of the source, left and right
float4 Frame : register(c1);
// Night vision, x: least gain, y: most gain, z: brightness aimed at
float4 Gain : register(c2);

static const float3 SENSOR = float3(0.45, 0.4, 0.15);

float Random(float2 at)
{
    float3 p = frac(float3(at.xyx) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return frac((p.x + p.y) * p.z);
}

// The end of recam_night.hlsl: what a brightness looks like there.
float Green(float light) { return 0.06 + 0.94 * pow(1 - exp(-1.2 * light), 1 / 2.2); }
float Light(float green) { return -log(max(1 - pow(saturate((green - 0.06) / 0.94), 2.2), 0.01)) / 1.2; }

float3 Colour(float light)
{
    float green = Green(light);
    float burnt = smoothstep(0.82, 1, green);
    return float3(0.05 + 0.345 * green + 0.17 * burnt, green, 0.04 + 0.66 * green + 0.14 * burnt);
}

float4 main(float2 at : VPOS) : COLOR
{
    float2 uv = (at + 0.5) / Frame.xy;
    float3 light = tex2Dlod(Picture, float4(lerp(Frame.z, Frame.w, uv.x), uv.y, 0, 0)).rgb;

    float2 pixel = at + 1024;
    float2 seed = Noise.xy * 977;
    float common = Random(pixel + seed) + Random(pixel + seed.yx + 71) - 1;

    // Mostly brightness, a little colour.
    float3 own = float3(Random(pixel + seed + 11), Random(pixel + seed + 137), Random(pixel + seed + 251)) - 0.5;
    float3 day = max(light + (common * 2 + own * 1.4) * Noise.z * (1 + sqrt(saturate(light))), 0);

    // One colour, in two sizes. Only the difference is added, so that the HUD keeps its colours.
    float average = 0;
    for (int i = 0; i < 16; i++)
        average += dot(tex2Dlod(Average, float4((i % 4 + 0.5) / 4, (floor(i / 4) + 0.5) / 4, 0, 0)).rgb, SENSOR) / 16;
    float gain = clamp(Gain.z / max(average, 0.00001), Gain.x, Gain.y);
    float noise = common + (Random(floor(pixel / 2) + seed + 143) - 0.5) * 0.8;
    float loud = Noise.w * (0.012 + 0.075 * gain / max(Gain.y, 1));
    float3 shown = pow(max(light, 0), 1 / 2.2);
    float before = Light(shown.g);
    float after = max(before + noise * loud * (1 + 2.5 * sqrt(saturate(before))), 0);
    float3 night = pow(saturate(shown + Colour(after) - Colour(before)), 2.2);

    return float4(Noise.w > 0 ? night : day, 1);
}
