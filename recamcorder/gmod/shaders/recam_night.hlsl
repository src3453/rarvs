// Night vision of the camcorder (ps_3_0, for screenspace_general): the sensor
// without its infrared filter, turned up until the picture is bright enough.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0);
sampler Average : register(s1); // the picture in 8x8 pixels, smoothed over time

// x: least gain, y: most gain, z: brightness aimed at, w: strength of the noise
float4 Gain : register(c0);
// x, y: change with every field, z: width / height
float4 Screen : register(c1);

// Infrared is mostly seen by the red pixels, but all of them let it through.
static const float3 SENSOR = float3(0.45, 0.4, 0.15);
// Rows of the sensor.
static const float ROWS = 480;

float Random(float2 at)
{
    float3 p = frac(float3(at.xyx) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return frac((p.x + p.y) * p.z);
}

float Sensor(float2 uv) { return dot(tex2Dlod(Picture, float4(uv, 0, 0)).rgb, SENSOR); }

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float average = 0;
    for (int j = 0; j < 16; j++)
        average += dot(tex2Dlod(Average, float4((j % 4 + 0.5) / 4, (floor(j / 4) + 0.5) / 4, 0, 0)).rgb, SENSOR) / 16;
    float gain = clamp(Gain.z / max(average, 0.00001), Gain.x, Gain.y);

    // Bright spots spread in the sensor.
    float2 pixel = floor(uv * float2(ROWS * Screen.z, ROWS));
    float2 seed = Screen.xy * 977;
    float start = Random(pixel + seed + 317) * 6.2831853;
    float glow = 0;
    float2 turn = float2(cos(start), sin(start));
    for (int i = 1; i <= 20; i++)
    {
        turn = float2(turn.x * -0.7373688 - turn.y * 0.6754903, turn.x * 0.6754903 + turn.y * -0.7373688);
        float distance = 0.03 * i / 20.0;
        glow += max(Sensor(uv + turn * float2(distance, distance * Screen.z)) * gain - 0.9, 0);
    }
    float light = Sensor(uv) * gain + min(glow / 20, 2) * 0.25;

    // Noise of the amplifier in pixels of the sensor, two sizes, and of the light itself.
    float noise = Random(pixel + seed) + Random(pixel + seed.yx + 71) - 1;
    noise += (Random(floor(pixel / 2) + seed + 143) - 0.5) * 0.8;
    float loud = Gain.w * (0.012 + 0.075 * gain / Gain.y);
    light = max(light + noise * loud * (1 + 2.5 * sqrt(saturate(light))), 0);

    // A soft shoulder, then the colours of a real recording (measured, as they
    // are on the screen): bluish green, paler only where it burns out.
    float green = 0.06 + 0.94 * pow(1 - exp(-1.2 * light), 1 / 2.2);
    float burnt = smoothstep(0.82, 1, green);
    float3 colour = float3(0.05 + 0.345 * green + 0.17 * burnt, green, 0.04 + 0.66 * green + 0.14 * burnt);
    return float4(pow(colour, 2.2), 1);
}
