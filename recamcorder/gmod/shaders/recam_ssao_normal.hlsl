// Which way each surface faces, from the depth alone (ps_3_0, for screenspace_general).
// Red, green, blue: forward, right and up as the camera sees it; 0 = nothing there.
// Build with recamcorder/gmod/build-shader.py.

sampler Depth : register(s0); // view depth / 4000 units

// x, y: size of a pixel, z, w: right and upper edge of the picture at depth 1
float4 View : register(c0);

float At(float2 uv) { return tex2Dlod(Depth, float4(uv, 0, 0)).r; }
float3 Place(float2 uv, float depth) { return depth * 4000 * float3(1, (uv.x * 2 - 1) * View.z, (1 - uv.y * 2) * View.w); }

// The way to the next pixel on the side that lies on the same surface: the one whose
// depth goes on as it began. 1 / depth is a straight line on a flat surface.
float3 Along(float2 uv, float depth, float2 way)
{
    float4 near = float4(At(uv - way), At(uv + way), At(uv - way * 2), At(uv + way * 2));
    float4 lines = 1 / max(near, 1e-5);
    float2 off = abs(lines.xy * 2 - lines.zw - 1 / depth);
    float3 here = Place(uv, depth);
    return off.x < off.y ? here - Place(uv - way, near.x) : Place(uv + way, near.y) - here;
}

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float depth = max(At(uv), 1e-5);
    float3 right = Along(uv, depth, float2(View.x, 0));
    float3 down = Along(uv, depth, float2(0, View.y));
    float3 normal = cross(right, down);
    normal *= dot(normal, Place(uv, depth)) > 0 ? -1 : 1;
    return float4(depth < 0.999 ? normal / max(length(normal), 1e-9) : 0, 1);
}
