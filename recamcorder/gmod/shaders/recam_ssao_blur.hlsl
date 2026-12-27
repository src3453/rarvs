// The mean of the 4 x 4 pixels that recam_ssao.hlsl shares its work among, only on the
// same surface (ps_3_0, for screenspace_general). Also brings a smaller picture to
// full size.
// Build with recamcorder/gmod/build-shader.py.

sampler Source : register(s0);
sampler Depth : register(s1); // view depth / 4000 units
sampler Normal : register(s2); // from recam_ssao_normal.hlsl

// x, y: size of a pixel of the depth, z, w: right and upper edge of the picture at depth 1
float4 View : register(c0);
// x, y: size of a pixel of the source, z: how many of them from one point to the next
float4 Grid : register(c1);

// As in recam_ssao.hlsl.
float2 Snap(float2 uv) { return (floor(uv / View.xy - 0.25) + 0.5) * View.xy; }
float3 Place(float2 uv)
{
    return tex2Dlod(Depth, float4(uv, 0, 0)).r * 4000 * float3(1, (uv.x * 2 - 1) * View.z, (1 - uv.y * 2) * View.w);
}

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float3 here = Place(uv);
    float3 normal = tex2Dlod(Normal, float4(uv, 0, 0)).rgb;
    float2 texel = uv / Grid.xy;
    float2 middle = floor(texel) + 0.5;
    float3 sum = 0;
    float count = 0;
    for (int y = -2; y <= 2; y++)
        for (int x = -2; x <= 2; x++)
        {
            float2 tap = middle + float2(x, y) * Grid.z;
            // Each of the 4 x 4 weighs the same, wherever the pixel lies between them.
            float2 window = saturate(2.5 - abs(tap - texel) / Grid.z);
            float2 at = tap * Grid.xy;
            float2 real = Snap(at);
            float off = abs(dot(Place(real) - here, normal));
            float same = saturate(1.5 - off / (here.x * 0.004 + 0.4))
                * saturate(dot(tex2Dlod(Normal, float4(real, 0, 0)).rgb, normal) * 2 - 0.6);
            // Never nothing at all: a small thing may be missing in the smaller picture.
            float weight = window.x * window.y * (same + 1e-4);
            sum += tex2Dlod(Source, float4(at, 0, 0)).rgb * weight;
            count += weight;
        }
    return float4(sum / count, 1);
}
