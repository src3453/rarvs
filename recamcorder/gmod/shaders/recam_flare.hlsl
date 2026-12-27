// Light that goes astray in the lens (ps_3_0, for screenspace_general): the ghosts of
// bright spots, which the surfaces of the lens throw back and forth, and what the
// dirt on its front scatters. Drawn three times: the bright spots of the picture,
// then those in the shape of the iris, then the light itself. recam_lens.hlsl adds it.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read; the result of the pass before
sampler Dirt : register(s1);    // from recam_dirt.hlsl

// x, y: size of the picture that is drawn, z: pass 0, 1 or 2, w: width / height of the screen
float4 Size : register(c0);
// The iris. x: number of blades, y: where the round lens cuts its corners, z: radius
// in rows of the small picture. w: what brings the white of the game to 1
float4 Iris : register(c1);
// x, y: middle of the lens in half picture heights to the right and down,
// z: strength of the ghosts, w: 1 = there is dirt
float4 Lens : register(c2);
// The sun. x, y: its place like that of the lens, z: strength, 0 = not in sight.
// w: how far below white the flare sets in, 0 = all at once .. 1
float4 Sun : register(c3);

static const int TAPS = 6;
// It sets in later than the glare, since a little light is enough for the dirt.
static const float LATER = 0.75;
static const int REACH = 11;
static const float TALL = 1.27;
static const float BLUNT = 0.8;
static const float ROWS = 120; // of the small picture
static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// The ghosts: place and size as a part of the way from the middle to the light
// (negative on the other side), strength, and the colour that the coating leaves.
static const int GHOSTS = 7;
static const float2 GHOST[GHOSTS] = {
    float2(-0.28, 0.5), float2(-0.52, 1), float2(-0.85, 0.45), float2(-1.35, 0.35), float2(-2.1, 0.25), float2(0.38, 0.5), float2(0.62, 0.3) };
static const float3 TINT[GHOSTS] = {
    float3(0.5, 0.9, 0.6), float3(0.45, 0.8, 1), float3(1, 0.7, 0.35), float3(0.75, 0.45, 1), float3(0.35, 0.9, 0.7), float3(1, 0.5, 0.35), float3(0.5, 0.6, 1) };

// Like Edge in recam_focus.hlsl, without its size.
float Edge(float2 to)
{
    float edge;
    [branch] if (Iris.x > 2.5)
    {
        float side = 6.2831853 / Iris.x;
        edge = 1 / cos((frac(atan2(to.x, to.y + 0.00001) / side) - 0.5) * side);
    }
    else
        edge = min(1 / (abs(to.x) + abs(to.y) / TALL), BLUNT / max(-to.x, 0.001));
    return min(edge, Iris.y);
}

float4 main(float2 uv : TEXCOORD0, float2 pixel : VPOS) : COLOR
{
    float3 sum = 0;
    [branch] if (Size.z < 0.5)
    {
        for (int y = 0; y < TAPS; y++)
            for (int x = 0; x < TAPS; x++)
            {
                float3 light = tex2Dlod(Picture, float4((pixel + (float2(x, y) + 0.5) / TAPS) / Size.xy, 0, 0)).rgb;
                sum += light * smoothstep(1 - max(Sun.w * LATER, 0.01), 1, dot(light, LUMA) * Iris.w);
            }
        return float4(sum / (TAPS * TAPS), 1);
    }
    [branch] if (Size.z < 1.5)
    {
        float total = 0;
        float across = Size.x / Size.y / Size.w; // columns for one row
        for (int j = -REACH; j <= REACH; j++)
            for (int i = -REACH; i <= REACH; i++)
            {
                float2 to = float2(i / across, j);
                float far = length(to) / Iris.z;
                float weight = saturate((Edge(to / max(length(to), 0.001)) - far) * Iris.z + 0.5);
                float2 there = (pixel + 0.5 + float2(i, j)) / Size.xy;
                sum += tex2Dlod(Picture, float4(there, 0, 0)).rgb * weight * all(there == saturate(there));
                total += weight;
            }
        return float4(sum / total, 1);
    }

    float2 half_ = float2(Size.w, 1);
    float2 at = (uv - 0.5) * 2 * half_ - Lens.xy;
    [loop] for (int g = 0; g < GHOSTS; g++)
    {
        float part = GHOST[g].x;
        float3 light = 0;
        // Red and blue are refracted by different amounts.
        for (int c = 0; c < 3; c++)
        {
            float2 from = (at / (part * (1 + (c - 1) * 0.025)) + Lens.xy) / half_ / 2 + 0.5;
            float2 inside = saturate((0.5 - abs(from - 0.5)) * 12);
            light[c] = tex2Dlod(Picture, float4(from, 0, 0))[c] * inside.x * inside.y;
        }
        // The sun is far brighter than the game can draw it, and small: its ghosts are sharp.
        float2 to = at - (Sun.xy - Lens.xy) * part;
        float distance = length(to);
        float size = abs(part) * Iris.z / ROWS * 2 * Edge(to / max(distance, 0.001) * (part < 0 ? -1 : 1));
        float far = distance / max(size, 0.001);
        light += Sun.z * 0.05 / Iris.w * smoothstep(1.04, 0.94, far) * (0.55 + 0.45 * far * far);
        sum += light * TINT[g] * GHOST[g].y;
    }
    sum *= Lens.z * 0.5;

    [branch] if (Lens.w > 0)
    {
        // Light that falls on this part of the dirt, most from what is close by in the
        // picture. The eye sees dirt in any lamp, and a lamp of the game is not as
        // bright as a real one, so little light already does much.
        float3 falls = 0;
        for (int y = 0; y < 12; y++)
            for (int x = 0; x < 16; x++)
            {
                float2 there = (float2(x, y) + 0.5) / float2(16, 12);
                float2 away = (there - uv) * 2 * half_;
                falls += tex2Dlod(Picture, float4(there, 0, 0)).rgb / (1 + dot(away, away) * 5);
            }
        float2 away = at - (Sun.xy - Lens.xy);
        falls = falls / 192 * Iris.w + Sun.z * 0.03 / (1 + dot(away, away) * 2.5);
        falls /= dot(falls, LUMA) + 0.006;
        sum += falls * 0.5 / Iris.w * tex2Dlod(Dirt, float4(uv, 0, 0)).g;
    }
    return float4(sum, 1);
}
