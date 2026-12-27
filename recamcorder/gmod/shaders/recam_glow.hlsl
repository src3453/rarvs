// The glare of the lens in 160x120 pixels (ps_3_0, for screenspace_general),
// drawn twice: first the bright spots of the picture, then those spread in the
// shape of the iris. recam_lens.hlsl adds it.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read

// x, y: size of the picture that is drawn, z: 0 = the bright spots, 1 = spread them,
// w: width / height of the screen
float4 Size : register(c0);
// For a polygon, x: number of blades of the iris (2 = a diamond),
// y: 0 = a circle .. 1 = straight sides, z: radius of the corners in rows.
// w: 0 = the picture is cut off at white,
// else what brings the white of the game to 1 in a picture that still has more
float4 Iris : register(c1);
// x: how far below white the glare sets in, 0 = all at once .. 1 = from black on
float4 Knee : register(c2);

static const int TAPS = 6;
// Half the height of the glare in rows of this picture, and height / width.
static const int REACH = 11;
static const float TALL = 1.27;
// Part of the light that the lens scatters, whatever its strength, where the
// picture still has the real one. Lamps and sprites of the game are drawn no
// brighter than its white and stand for more, so from there on all counts.
static const float SCATTER = 0.2;

float4 main(float2 at : VPOS) : COLOR
{
    float3 sum = 0;
    [branch] if (Size.z > 0)
    {
        // A diamond or polygon with round sides and corners, which gets weaker outwards.
        float total = 0;
        float across = Size.x / Size.y / Size.w; // columns for one row
        for (int j = -REACH; j <= REACH; j++)
            for (int i = -REACH; i <= REACH; i++)
            {
                float far;
                [branch] if (Iris.x > 2.5)
                {
                    // Like Edge in recam_focus.hlsl, with 1 at the corners.
                    float2 to = float2(i / across, j);
                    float side = 6.2831853 / Iris.x;
                    float turn = (frac(atan2(to.x, to.y + 0.0001) / side) - 0.5) * side;
                    far = length(to) / Iris.z * lerp(1, cos(turn) / cos(side / 2), Iris.y);
                }
                else
                {
                    float2 apart = pow(abs(float2(i * TALL / across, j) / REACH), 1.25);
                    far = pow(apart.x + apart.y, 0.8);
                }
                float weight = pow(saturate(1 - far), 2);
                float2 there = (at + 0.5 + float2(i, j)) / Size.xy;
                sum += tex2Dlod(Picture, float4(there, 0, 0)).rgb * weight * all(there == saturate(there));
                total += weight;
            }
        return float4(sum / total, 1);
    }
    float white = Iris.w > 0 ? Iris.w : 1;
    float everything = Iris.w > 0 ? SCATTER : 0;
    for (int y = 0; y < TAPS; y++)
        for (int x = 0; x < TAPS; x++)
        {
            float3 light = tex2Dlod(Picture, float4((at + (float2(x, y) + 0.5) / TAPS) / Size.xy, 0, 0)).rgb;
            float level = dot(light, float3(0.2126, 0.7152, 0.0722)) * white;
            sum += light * lerp(smoothstep(1 - max(Knee.x, 0.01), 1, level) / max(level, 1), 1, everything);
        }
    return float4(sum / (TAPS * TAPS), 1);
}
