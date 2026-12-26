// Writes one row of numbers into the small texture that recam_motion.hlsl reads:
// how one object moves, or the box around it (ps_3_0, for screenspace_general).
// Only red, green and blue, since the engine may not write alpha.
// Build with recamcorder/gmod/build-shader.py.

// w of the first: the row
float4 Texels[4] : register(c0);

float4 main(float2 at : VPOS) : COLOR
{
    clip(0.5 - abs(floor(at.y) - Texels[0].w));
    float4 column = floor(at.x) == float4(0, 1, 2, 3);
    return float4(mul(column, float4x3(Texels[0].xyz, Texels[1].xyz, Texels[2].xyz, Texels[3].xyz)), 1);
}
