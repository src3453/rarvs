// Puts the shade and the light of recam_ssao.hlsl into the picture (ps_3_0, for
// screenspace_general). Both follow the brightness of the picture, so it does not
// matter how bright the game draws it.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read
sampler Seen : register(s1);
sampler Light : register(s2);
sampler Depth : register(s3); // view depth / 4000 units

// x: strength of the shade, y: of the light, z: 1 shows only the shade, 2 only the light
float4 Strength : register(c0);
// x: where the fog begins, y: where nothing else is seen, as depth; 0, 0 = none
float4 Fog : register(c1);

float4 main(float2 uv : TEXCOORD0, float2 pixel : VPOS) : COLOR
{
    float3 picture = tex2Dlod(Picture, float4(uv, 0, 0)).rgb;
    float depth = tex2Dlod(Depth, float4(uv, 0, 0)).r;
    // The fog is in front of the surface, and the depth ends at 1.
    float clear = 1 - smoothstep(0.7, 0.95, depth);
    if (Fog.y > Fog.x)
        clear *= 1 - saturate((depth - Fog.x) / (Fog.y - Fog.x));
    float seen = lerp(1, pow(max(tex2Dlod(Seen, float4(uv, 0, 0)).r, 1e-3), Strength.x), clear);
    float3 light = 0;
    [branch] if (Strength.y > 0)
        light = tex2Dlod(Light, float4(uv, 0, 0)).rgb * Strength.y * clear;

    // The colour of the surface is not known, only how it looks. Where it is much darker
    // than what shines on it, it is part shadow and part paint.
    float most = max(picture.r, max(picture.g, picture.b));
    float shines = dot(light, float3(0.2126, 0.7152, 0.0722));
    float3 paint = 0.8 * picture / sqrt(most * (most + shines) + 1e-8);
    float3 result = picture * seen + paint * light;

    // Dark parts have few steps left in 8 bits.
    float noise = frac(52.9829189 * frac(dot(pixel, float2(0.06711056, 0.00583715)))) - 0.5;
    float changed = saturate(abs(dot(result - picture, 1)) * 20 / max(most, 1e-4));
    result += noise * changed / 255 * 2.2 * pow(max(result, 1e-5), 0.545);

    if (Strength.z > 1.5)
        result = light;
    else if (Strength.z > 0.5)
        result = seen;
    return float4(result, 1);
}
