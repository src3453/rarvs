// The light that the sensor gathers while the shutter is open (ps_3_0, for
// screenspace_general): the mean along the way of each point, in linear light and
// with the same weight from beginning to end, as a video camera has it.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read
sampler Ways : register(s1); // from recam_motion.hlsl
sampler Longest : register(s2); // from recam_motion_tile.hlsl

// x, y: size of a pixel, z: width / height, w: 0 = the picture is cut off at white,
// else what brings the white of the game to 1 in a picture that still has more.
// Below 0, it has only the light for glare and flare, which must not get any stronger.
float4 Screen : register(c0);

static const int PAIRS = 20;
static const float2 TILES = float2(40, 24);
// How much brighter than white a clipped spot is taken for, as in recam_focus.hlsl.
static const float CLIPPED = 2.5;

// Light at a point; what the game has cut off comes back where the spot moves,
// as in recam_focus.hlsl.
float3 Light(float2 uv, float size)
{
    float3 light = tex2Dlod(Picture, float4(uv, 0, 0)).rgb;
    float more = Screen.w < 0 ? 0 : CLIPPED * saturate(size / Screen.x / 8 - 0.25);
    float level = dot(light, float3(0.2126, 0.7152, 0.0722)) * (Screen.w > 0 ? Screen.w : 1);
    return light * max((1 + more * smoothstep(0.7, 1, level)) / max(level, 1), 1);
}

float Covers(float distance, float size) { return smoothstep(-Screen.x, Screen.x, size * 0.5 - distance); }

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float2 square = float2(1, 1 / Screen.z);
    // Each pixel starts elsewhere, so that the points do not show as copies.
    float2 pixel = floor(uv / Screen.xy);
    float start = frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715))));
    float other = frac(52.9829189 * frac(dot(pixel.yx + 31, float2(0.06711056, 0.00583715))));

    float2 longest = tex2Dlod(Longest, float4(uv + (float2(start, other) - 0.5) * 0.5 / TILES, 0, 0)).rg;
    float3 here = tex2Dlod(Ways, float4(uv, 0, 0)).rgb;
    float own = length(here.rg * square);
    float3 centre = Light(uv, own);
    float3 sum = centre;
    float count = 1;

    [branch] if (length(longest * square) > Screen.x)
    {
        sum = 0;
        count = 0;
        for (int i = 0; i < PAIRS; i++)
        {
            // Half of them along the way of this point, if it has one.
            float2 way = (i % 2 > 0 && own > Screen.x) ? here.rg : longest;
            float size = length(way * square);
            float2 along = way * square / size;
            float part = (i + start) / PAIRS * 0.5;
            float distance = size * part;
            float mine = Covers(distance, abs(dot(here.rg * square, along)));

            float3 light[2];
            float covers[2];
            [unroll] for (int side = 0; side < 2; side++)
            {
                float2 at = uv + way * (side > 0 ? part : -part);
                float3 there = tex2Dlod(Ways, float4(at, 0, 0)).rgb;
                light[side] = Light(at, length(there.rg * square));
                // Something nearer gets here by its own way; what is behind shows
                // where this point moves out of the way.
                float behind = saturate((there.b - here.b) / (here.b * 0.05) + 0.5);
                covers[side] = lerp(Covers(distance, abs(dot(there.rg * square, along))), mine, behind);
            }
            // Where something else is in the way, the other side stands for it.
            sum += lerp(lerp(centre, light[1], covers[1] * mine), light[0], covers[0]);
            sum += lerp(lerp(centre, light[0], covers[0] * mine), light[1], covers[1]);
            count += 2;
        }
    }
    return float4(sum / count, 1);
}
