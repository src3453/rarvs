// Dirt on the front of the lens (ps_3_0, for screenspace_general), as the sensor
// sees it: far out of focus. Red is the light that it keeps out, green how much of
// the light that falls on it is scattered into the picture.
// Build with recamcorder/gmod/build-shader.py.

sampler Dirt : register(s0); // red: grease, green: dust and scratches

// x: amount, y: width / height of the screen, z: width of the picture on the lens,
// 1 = at the wide end, w: radius of the blur on the lens in half picture heights
float4 Lens : register(c0);
// x, y: middle of the lens in the picture, in half picture heights to the right and down
float4 Axis : register(c1);

static const int TAPS = 32;
// Half picture heights that the texture covers, and its size in pixels.
static const float TILE = 3.6;
static const float SIZE = 512;
static const float2 TURN = float2(-0.7373688, 0.6754903); // golden angle

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float2 at = ((uv - 0.5) * 2 * float2(Lens.y, 1) - Axis.xy) * Lens.z;
    float level = log2(max(Lens.w / TILE * SIZE * 0.4, 1));
    float2 turn = float2(1, 0), sum = 0;
    for (int i = 0; i < TAPS; i++)
    {
        turn = float2(turn.x * TURN.x - turn.y * TURN.y, turn.x * TURN.y + turn.y * TURN.x);
        float2 there = at + turn * sqrt((i + 0.5) / TAPS) * Lens.w;
        sum += tex2Dlod(Dirt, float4(there / TILE + 0.5, 0, level)).rg;
    }
    sum *= Lens.x / TAPS;
    return float4(saturate(dot(sum, float2(0.12, 0.8))), saturate(dot(sum, float2(0.45, 1))), 0, 1);
}
