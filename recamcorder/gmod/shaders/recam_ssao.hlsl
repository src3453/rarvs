// Ambient occlusion and one bounce of light from what the picture shows (ps_3_0, for
// screenspace_general). For some directions around a point the horizon is searched in
// the depth; the light that comes in between the horizons is known exactly (Jimenez et
// al., "Practical Realtime Strategies for Accurate Indirect Occlusion", 2016).
// What raises the horizon also sends its own light, for the part of the sky it hides.
// Entry `main` gives the part of the sky that is seen, `light` the light.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0); // linear when read, only for `light`
sampler Depth : register(s1); // view depth / 4000 units
sampler Normal : register(s2); // from recam_ssao_normal.hlsl

// x, y: size of a pixel of the depth, z, w: right and upper edge of the picture at depth 1
float4 View : register(c0);
// x: how far it looks [units]; near its end things hardly count, y: the same at most on the screen, in picture heights,
// z: what is nearer than this is held in the hands and does not count [units], 0 = nothing is
float4 Reach : register(c1);

static const float PI = 3.14159265;
static const int SLICES = 3;

// The middle of a pixel of the depth, which would else be mixed with its neighbours.
// The middle of a pixel of a smaller target is a corner there; it must not waver.
float2 Snap(float2 uv) { return (floor(uv / View.xy - 0.25) + 0.5) * View.xy; }
float3 Place(float2 uv)
{
    return tex2Dlod(Depth, float4(uv, 0, 0)).r * 4000 * float3(1, (uv.x * 2 - 1) * View.z, (1 - uv.y * 2) * View.w);
}

// Light from the normal's side of the view direction up to the angle `h`.
float Arc(float h, float n) { return (cos(n) + 2 * h * sin(n) - cos(2 * h - n)) / 4; }

float4 Search(float2 uv, float2 pixel, const int STEPS, const bool lit)
{
    uv = Snap(uv);
    float3 here = Place(uv);
    float3 normal = tex2Dlod(Normal, float4(uv, 0, 0)).rgb;
    // How far it reaches on the screen. Close to the camera it gets shorter.
    float2 size = Reach.x / here.x * 0.5 / View.zw;
    float shorter = min(1, Reach.y / size.y);
    size *= shorter;
    float radius = Reach.x * shorter;
    // Nothing can be found within a pixel or two.
    float fine = saturate(size.y / View.y / 3 - 0.5);

    float seen = 0;
    float3 light = 0;
    [branch] if (here.x < 3990 && here.x > Reach.z && fine > 0 && dot(normal, normal) > 0.5)
    {
        // 4 x 4 pixels share the work: recam_ssao_blur.hlsl takes the mean of them.
        float2 cell = floor(fmod(pixel, 4));
        float turn = (fmod(cell.x * 4 + cell.y * 9, 16) + 0.5) / 16;
        float start = (fmod(cell.y * 4 + cell.x * 7 + 3, 16) + 0.5) / 16;
        // Not into the surface itself, as the depth is not exact.
        here *= 0.9995;
        float3 eye = -normalize(here);

        for (int slice = 0; slice < SLICES; slice++)
        {
            float2 way;
            sincos((slice + turn) / SLICES * PI, way.y, way.x);
            float3 flat = float3(0, way);
            float3 across = flat - dot(flat, eye) * eye;
            float3 axis = normalize(cross(across, eye));
            float3 inside = normal - axis * dot(normal, axis);
            float weight = max(length(inside), 1e-4);
            float n = acos(clamp(dot(inside, eye) / weight, -1, 1)) * (dot(across, inside) < 0 ? -1 : 1);

            [unroll] for (int side = 0; side < 2; side++)
            {
                float way1 = side > 0 ? -1 : 1;
                float lowest = cos(n + way1 * PI / 2);
                float horizon = lowest;
                // Others for each direction, or all of them would miss the same things.
                float first = frac(start + slice * 0.618 + side * 0.309);
                float before = Arc(n + way1 * PI / 2, n);
                [loop] for (int i = 0; i < STEPS; i++)
                {
                    float part = (i + first) / STEPS;
                    float2 off = way1 * way * float2(1, -1) * size * part * part;
                    // At least the next pixel.
                    off += way1 * way * float2(1, -1) * View.xy * 1.3;
                    float2 at = Snap(uv + off + View.xy * 0.25);
                    float3 to = Place(at) - here;
                    float distance = max(length(to), 1e-3);
                    to /= distance;
                    // What is further away counts less, so that things in front of a far wall leave no shade there.
                    float counts = saturate((1 - distance / radius) / 0.6) * (all(abs(at - 0.5) < 0.5) ? 1 : 0);
                    counts *= saturate((to.x * distance + here.x - Reach.z) / 4);
                    float height = lerp(lowest, dot(to, eye), counts);
                    if (lit)
                    {
                        [branch] if (height > horizon)
                        {
                            float after = Arc(way1 * acos(clamp(height, -1, 1)), n);
                            // Its back is dark, or at least not in the picture.
                            float faces = smoothstep(0, 0.2, -dot(tex2Dlod(Normal, float4(at, 0, 0)).rgb, to));
                            light += tex2Dlod(Picture, float4(at, 0, 0)).rgb * (max(before - after, 0) * weight * faces);
                            before = after;
                        }
                    }
                    horizon = max(horizon, height);
                }
                seen += Arc(way1 * acos(clamp(horizon, -1, 1)), n) * weight;
            }
        }
        seen /= SLICES;
        light /= SLICES;
    }
    else
        seen = 1;
    return lit ? float4(light * fine, 1) : float4(lerp(1, saturate(seen), fine).xxx, 1);
}

float4 main(float2 uv : TEXCOORD0, float2 pixel : VPOS) : COLOR { return Search(uv, pixel, 8, false); }
float4 light(float2 uv : TEXCOORD0, float2 pixel : VPOS) : COLOR { return Search(uv, pixel, 8, true); }
