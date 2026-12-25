// The camcorder's lens and sensor by day (ps_3_0, for screenspace_general):
// distortion, dark corners, digital zoom, streaks of the CCD, gain and noise.
// The amounts come from recamcorder/core/src/camera.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read

// x: k of the distortion, y: light missing in the corners, z: gain, w: rms of the noise
float4 Lens : register(c0);
// x, y: change with every field, z: strength of the streaks, w: digital zoom
float4 Sensor : register(c1);
// x: filmed part of the screen width, y: width / height of the filmed picture
float4 Frame : register(c2);

static const float ROWS = 480;
static const int TAPS = 40;

float Random(float2 at)
{
    float3 p = frac(float3(at.xyx) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return frac((p.x + p.y) * p.z);
}

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    // -1..1 over the filmed picture, and r = 1 in its corners.
    float2 size = float2(Frame.x, 1) / 2;
    float2 at = (uv - 0.5) / size / Sensor.w;
    float2 weight = float2(Frame.y * Frame.y, 1) / (Frame.y * Frame.y + 1);
    float r2 = dot(at * at, weight);
    float2 from = 0.5 + at * (1 + Lens.x * r2) / (1 + Lens.x) * size;

    float3 light = tex2Dlod(Picture, float4(from, 0, 0)).rgb * (1 - Lens.y * r2);

    // Bright spots run over into the column of the sensor below and above them.
    float streak = 0;
    for (int i = 0; i < TAPS; i++)
    {
        float3 there = tex2Dlod(Picture, float4(from.x, (i + 0.5) / TAPS, 0, 0)).rgb;
        streak += saturate((dot(there, float3(0.2126, 0.7152, 0.0722)) - 0.85) / 0.15);
    }
    light += streak / TAPS * 0.12 * Sensor.z;

    light *= Lens.z;

    // Mostly brightness, a little colour.
    float2 pixel = floor((uv - 0.5) / size * float2(Frame.y, 1) * ROWS / 2) + 1024;
    float2 seed = Sensor.xy * 977;
    float3 own = float3(Random(pixel + seed + 11), Random(pixel + seed + 137), Random(pixel + seed + 251)) - 0.5;
    float common = Random(pixel + seed) + Random(pixel + seed.yx + 71) - 1;
    light += (common * 2 + own * 1.4) * Lens.w * (1 + sqrt(saturate(light)));
    return float4(max(light, 0), 1);
}
