// Depth of field of the camcorder's lens (ps_3_0, for screenspace_general).
// What is out of focus gets the shape of the iris. Two L-shaped blades leave a
// diamond. It is the one of a Sony DCR-TRV20, measured on a photo: higher than
// wide, and blunt on the right. More blades leave a regular polygon.
// Build with recamcorder/gmod/build-shader.py.

sampler Picture : register(s0);
sampler Depth : register(s1); // view depth / 4000 units

// x: radius of the blur, in screen widths per dioptre out of focus
// y: focus of the lens in dioptres, z: largest radius, w: 1 / (4000 units in metres)
float4 Lens : register(c0);
// x: width / height, y: width of a pixel, z: 1 shows the depth (for tests),
// w: radius at which the round lens cuts the corners (of the diamond the upper and lower one)
float4 Screen : register(c1);

// x: size of the iris that lets as much light in as a circle of 1, y: number of blades,
// z: 0 = the picture is cut off at white,
// else what brings the white of the game to 1 in a picture that still has more
float4 Iris : register(c2);

static const int TAPS = 96;
// How much brighter than white a clipped spot is taken for.
static const float CLIPPED = 2.5;
// That counts for small spots only: the larger the part of the iris that sees something
// bright, the more it is a wall or a sky, which must not get brighter out of focus. This
// is how fast it fades with that part. Edges stay smooth, as the sum still grows steadily.
static const float FADE = 6;
// Height / width of the iris, and the part of its width that is left on the blunt side.
static const float TALL = 1.27;
static const float BLUNT = 0.8;
static const int PROBES = 16;
// Golden angle
static const float2 TURN = float2(-0.7373688, 0.6754903);

float2 Rotate(float2 v) { return float2(v.x * TURN.x - v.y * TURN.y, v.x * TURN.y + v.y * TURN.x); }

// How far the edge of the iris is in a direction. A spot appears as its mirror image.
float Edge(float2 direction)
{
    float edge;
    [branch] if (Iris.y > 2.5)
    {
        // One corner is at the top; the middle of the nearest side is 1 away.
        float side = 6.2831853 / Iris.y;
        edge = 1 / cos((frac(atan2(direction.x, direction.y) / side) - 0.5) * side);
    }
    else
        edge = min(1 / (abs(direction.x) + abs(direction.y) / TALL), BLUNT / max(-direction.x, 0.001));
    return min(edge, Screen.w) * Iris.x;
}

// What the game has cut off comes back: its white stands for more than that. Light
// that the picture has above white makes up for a part of it. Returns what is
// missing, and in w whether the point is bright.
float4 Missing(float3 light, float more)
{
    float level = dot(light, float3(0.2126, 0.7152, 0.0722)) * (Iris.z > 0 ? Iris.z : 1);
    return float4(light * max((1 + more * smoothstep(0.7, 1, level)) / max(level, 1) - 1, 0), smoothstep(0.4, 0.7, level));
}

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

    // Each pixel starts elsewhere, so that small spots do not fall apart into dots.
    float start = frac(52.9829189 * frac(dot(floor(uv / float2(Screen.y, Screen.y * Screen.x)), float2(0.06711056, 0.00583715))));
    float2 first;
    sincos(start * 6.2831853, first.y, first.x);

    // The blur of something nearer reaches over this point.
    float reach = here.y;
    float2 turn = first;
    for (int p = 1; p <= PROBES; p++)
    {
        turn = Rotate(turn);
        float distance = Lens.z * sqrt(p / (float)PROBES);
        float2 there = Lookup(uv + turn * Edge(turn) * float2(distance, distance * Screen.x));
        if (there.x < here.x && there.y > distance * 0.7)
            reach = max(reach, there.y);
    }

    float3 sum = centre.rgb;
    float count = 1;
    if (reach > Screen.y * 0.5)
    {
        float edge = max(reach * 0.12, Screen.y);
        turn = first;
        // The brightness that the game has cut off comes back as the blur grows.
        float more = CLIPPED * saturate(reach / Screen.y / 4 - 0.25);
        float4 missing = Missing(sum, more);
        for (int i = 0; i < TAPS; i++)
        {
            turn = Rotate(turn);
            float distance = reach * sqrt((i + 0.5) / TAPS);
            float reached = Edge(turn);
            float2 at = uv + turn * reached * float2(distance, distance * Screen.x);
            float2 there = Lookup(at);
            // What is behind must not spread over something sharp in front.
            float size = there.x > here.x ? min(there.y, here.y * 1.5) : there.y;
            float covers = smoothstep(distance - edge, distance + edge, size);
            float3 light = tex2Dlod(Picture, float4(at, 0, 0)).rgb;
            // The points lie further apart towards the corners and stand for more.
            float weight = reached * reached;
            sum += lerp(sum / count, light, covers) * weight;
            missing += lerp(missing / count, Missing(light, more), covers) * weight;
            count += weight;
        }
        sum += missing.rgb * pow(saturate(1 - missing.w / count), FADE);
    }
    return float4(sum / count, 1);
}
