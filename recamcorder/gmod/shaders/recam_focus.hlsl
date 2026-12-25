// Depth of field of the camcorder's lens (ps_3_0, for screenspace_general).
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0);
sampler Depth : register(s1); // view depth / 4000 units

// x: radius of the blur, in screen widths per dioptre out of focus
// y: focus of the lens in dioptres, z: largest radius, w: 1 / (4000 units in metres)
float4 Lens : register(c0);
// x: width / height, y: width of a pixel, z: 1 shows the depth (for tests)
float4 Screen : register(c1);

static const int TAPS = 72;
static const int PROBES = 16;
// Golden angle
static const float2 TURN = float2(-0.7373688, 0.6754903);

float2 Rotate(float2 v) { return float2(v.x * TURN.x - v.y * TURN.y, v.x * TURN.y + v.y * TURN.x); }

// Depth, and the radius of the blur at that depth. The far end counts as infinity.
float2 Lookup(float2 uv)
{
    float depth = max(tex2Dlod(Depth, float4(uv, 0, 0)).r, 0.0005);
    float dioptres = max(1 / depth - 1, 0) * Lens.w;
    return float2(depth, min(abs(dioptres - Lens.y) * Lens.x, Lens.z));
}

// For $model and $vertextransform; the engine puts the matrix there.
row_major float4x4 ModelViewProjection : register(c4);

void vertex(float4 at : POSITION, float2 uvIn : TEXCOORD0, out float4 position : POSITION, out float2 uv : TEXCOORD0)
{
    position = mul(ModelViewProjection, float4(at.xyz, 1));
    uv = uvIn;
}

float4 main(float2 uv : TEXCOORD0) : COLOR
{
    float4 centre = tex2Dlod(Picture, float4(uv, 0, 0));
    float2 here = Lookup(uv);
    if (Screen.z > 0)
        return float4(here.x, here.x, here.x, 1);

    // The blur of something nearer reaches over this point.
    float reach = here.y;
    float2 turn = float2(1, 0);
    for (int p = 1; p <= PROBES; p++)
    {
        turn = Rotate(turn);
        float distance = Lens.z * sqrt(p / (float)PROBES);
        float2 there = Lookup(uv + turn * float2(distance, distance * Screen.x));
        if (there.x < here.x && there.y > distance * 0.7)
            reach = max(reach, there.y);
    }

    float3 sum = centre.rgb;
    float count = 1;
    if (reach > Screen.y * 0.5)
    {
        float edge = max(reach * 0.12, Screen.y);
        turn = float2(1, 0);
        for (int i = 0; i < TAPS; i++)
        {
            turn = Rotate(turn);
            float distance = reach * sqrt((i + 0.5) / TAPS);
            float2 at = uv + turn * float2(distance, distance * Screen.x);
            float2 there = Lookup(at);
            // What is behind must not spread over something sharp in front.
            float size = there.x > here.x ? min(there.y, here.y * 1.5) : there.y;
            float covers = smoothstep(distance - edge, distance + edge, size);
            sum += lerp(sum / count, tex2Dlod(Picture, float4(at, 0, 0)).rgb, covers);
            count += 1;
        }
    }
    return float4(sum / count, 1);
}
