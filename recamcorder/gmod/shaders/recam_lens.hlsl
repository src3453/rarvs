// The camcorder's lens and sensor by day (ps_3_0, for screenspace_general):
// distortion, dark corners, digital zoom, glare, streaks of the CCD and gain. The
// noise comes after it, in recam_noise.hlsl.
// The amounts come from recamcorder/core/src/camera.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read
sampler Glow : register(s1); // the glare, from recam_glow.hlsl

// x: k of the distortion, y: light missing in the corners, z: gain
float4 Lens : register(c0);
// x: strength of the glare, y: how far the streaks reach up and down in picture
// heights, z: their strength, w: digital zoom
float4 Sensor : register(c1);
// x: filmed part of the screen width, y: width / height of the filmed picture,
// z: light from which there are streaks, w: 0 = the picture is cut off at white,
// else what brings it up to the exposure of the recording (then the gain is 1)
float4 Frame : register(c2);

static const int TAPS = 64;

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    // -1..1 over the filmed picture, and r = 1 in its corners.
    float2 size = float2(Frame.x, 1) / 2;
    float2 at = (uv - 0.5) / size / Sensor.w;
    float2 weight = float2(Frame.y * Frame.y, 1) / (Frame.y * Frame.y + 1);
    float r2 = dot(at * at, weight);
    float2 from = 0.5 + at * (1 + Lens.x * r2) / (1 + Lens.x) * size;

    float up = Frame.w > 0 ? Frame.w : 1;
    float3 light = tex2Dlod(Picture, float4(from, 0, 0)).rgb * up * (1 - Lens.y * r2);

    light += tex2Dlod(Glow, float4(from, 0, 0)).rgb * up * 0.3 * Sensor.x;

    // Bright spots run over into the column of the sensor below and above them.
    float streak = 0;
    // White gives a whole streak where all that is brighter was cut off.
    float strength = Frame.w > 0 ? 0.25 : 1 / (1 - Frame.z);
    [branch] if (Sensor.z > 0)
    {
        // The same rows for every pixel, so that small spots do not give dotted lines.
        float pace = 2 * Sensor.y / TAPS;
        float first = (floor((from.y - Sensor.y) / pace) + 0.5) * pace;
        for (int i = 0; i <= TAPS; i++)
        {
            float y = first + i * pace;
            float fade = saturate(1 - abs(y - from.y) / Sensor.y) * (y == saturate(y));
            float3 there = tex2Dlod(Picture, float4(from.x, y, 0, 0)).rgb * up;
            streak += max(dot(there, float3(0.2126, 0.7152, 0.0722)) - Frame.z, 0) * strength * fade;
        }
        streak *= pace;
    }
    light += streak * 0.12 * Sensor.z;

    return float4(max(light * Lens.z, 0), 1);
}
