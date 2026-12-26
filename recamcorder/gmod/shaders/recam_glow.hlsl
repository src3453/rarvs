// The glare of the lens in 160x120 pixels (ps_3_0, for screenspace_general),
// drawn twice: first the bright spots of the picture, then those spread in the
// shape of the iris. recam_lens.hlsl adds it.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read

// x, y: size of the picture that is drawn, z: 0 = the bright spots, 1 = spread them,
// w: width / height of the screen
float4 Size : register(c0);

static const int TAPS = 6;
// Half the height of the glare in rows of this picture, and height / width.
static const int REACH = 11;
static const float TALL = 1.27;

float4 main(float2 at : VPOS) : COLOR
{
    float3 sum = 0;
    [branch] if (Size.z > 0)
    {
        // A diamond with round sides and corners, which gets weaker outwards.
        float total = 0;
        float across = Size.x / Size.y / Size.w; // columns for one row
        for (int j = -REACH; j <= REACH; j++)
            for (int i = -REACH; i <= REACH; i++)
            {
                float2 far = pow(abs(float2(i * TALL / across, j) / REACH), 1.25);
                float weight = pow(saturate(1 - pow(far.x + far.y, 0.8)), 2);
                float2 there = (at + 0.5 + float2(i, j)) / Size.xy;
                sum += tex2Dlod(Picture, float4(there, 0, 0)).rgb * weight * all(there == saturate(there));
                total += weight;
            }
        return float4(sum / total, 1);
    }
    for (int y = 0; y < TAPS; y++)
        for (int x = 0; x < TAPS; x++)
        {
            float3 light = tex2Dlod(Picture, float4((at + (float2(x, y) + 0.5) / TAPS) / Size.xy, 0, 0)).rgb;
            sum += light * smoothstep(0.6, 1, dot(light, float3(0.2126, 0.7152, 0.0722)));
        }
    return float4(sum / (TAPS * TAPS), 1);
}
