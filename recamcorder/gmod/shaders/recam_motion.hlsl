// How far each point of the picture moves while the shutter is open (ps_3_0, for
// screenspace_general). Red and green: the way, in texture coordinates; blue: depth.
// All that stands still moves with the camera; what moves by itself is known by a
// box around it. The numbers come from recam_motion.lua.
// Build with recamcorder/gmod/build-shader.py.

sampler Depth : register(s0); // view depth / 4000 units
sampler Objects : register(s1); // from recam_motion_data.hlsl, two rows for each

// Where a point was when the shutter opened, less where it is: forward, right and
// up, from (1, right, up, 1 / depth) with the edges of the picture at -1 and 1.
float4 Camera[3] : register(c0);
// x: number of objects, y: longest way in screen widths, z: width / height
float4 Frame : register(c3);

static const int MOST = 8;
static const float2 TEXEL = 1 / float2(4, MOST * 2);

// The four texels are the columns of three rows.
float3 Row(float row, float4 place)
{
    float3 sum = 0;
    for (int i = 0; i < 4; i++)
        sum += tex2Dlod(Objects, float4((float2(i, row) + 0.5) * TEXEL, 0, 0)).rgb * place[i];
    return sum;
}

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float depth = max(tex2Dlod(Depth, float4(uv, 0, 0)).r, 0.0005);
    // The far end counts as infinity.
    float4 place = float4(1, uv.x * 2 - 1, 1 - uv.y * 2, depth < 0.999 ? 1 / depth : 0);
    float3 before = float3(dot(Camera[0], place), dot(Camera[1], place), dot(Camera[2], place));

    float found = 0;
    for (int i = 0; i < MOST; i++)
    {
        float3 box = abs(Row(i * 2 + 1, place));
        float inside = i < Frame.x && place.w > 0 && max(box.x, max(box.y, box.z)) <= place.w;
        before = lerp(before, Row(i * 2, place), inside * (1 - found));
        found = max(found, inside);
    }

    before += place.xyz;
    float2 way = (place.yz - before.yz / max(before.x, 0.1)) * float2(0.5, -0.5);
    float size = length(way * float2(1, 1 / Frame.z));
    way *= min(1, Frame.y / max(size, 1e-6));
    return float4(way, depth, 1);
}
