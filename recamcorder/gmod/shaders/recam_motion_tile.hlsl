// The longest way of recam_motion.hlsl around each part of the picture (ps_3_0, for
// screenspace_general), drawn twice: first the longest in each of 40x24 tiles, then
// the longest of the tiles from which something can get here.
// Build with recamcorder/gmod/build-shader.py.

sampler Ways : register(s0);

// x: 0 = first, 1 = second pass, y: width / height of the screen
float4 Mode : register(c0);

static const float2 TILES = float2(40, 24);
static const int TAPS = 12;
static const int REACH = 5;

float4 main(float2 at : VPOS) : COLOR
{
    float2 best = 0;
    float most = 0;
    float2 square = float2(1, 1 / Mode.y);
    [branch] if (Mode.x > 0)
    {
        for (int j = -REACH; j <= REACH; j++)
            for (int i = -REACH; i <= REACH; i++)
            {
                float2 there = (floor(at) + 0.5 + float2(i, j)) / TILES;
                float2 way = tex2Dlod(Ways, float4(there, 0, 0)).rg;
                float size = length(way * square);
                // It moves half its way to each side; the tiles are not points.
                float2 gap = max(abs(float2(i, j)) - 1, 0) / TILES * square;
                if (size > most && size * 0.5 >= length(gap) && all(there == saturate(there)))
                {
                    best = way;
                    most = size;
                }
            }
    }
    else
    {
        for (int j = 0; j < TAPS; j++)
            for (int i = 0; i < TAPS; i++)
            {
                float2 way = tex2Dlod(Ways, float4((floor(at) + (float2(i, j) + 0.5) / TAPS) / TILES, 0, 0)).rg;
                float size = length(way * square);
                if (size > most)
                {
                    best = way;
                    most = size;
                }
            }
    }
    return float4(best, 0, 1);
}
