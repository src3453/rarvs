// カメラアプリの GPU 版の入出力 (crates/rarvs-mobile/src/gpu.rs)。
//
// - yuvToRgb: Android の YUV_420_888 を 4:3 に切り抜き・回転・反転して、有効映像の大きさの RGBA32F (表示用の値) にする。
//   session.rs の convert と同じ計算 (画素の選び方・BT.601 フルレンジ・u8 への切り捨て)
// - packRgba8: 受像機の出力 (RGBA32F) を RGBA8 に詰める (pipeline.rs の出力と同じ丸め)
module mobile;

public struct MobileParams
{
    /// カメラ画像の大きさ、回転 (0 / 90 / 180 / 270)、反転
    public uint imgW, imgH, rotation, mirror;
    /// 出力 (有効映像) の大きさ
    public uint outW, outH;
    /// 回転後の画像の大きさと、切り抜く範囲
    public uint uprightW, uprightH;
    public float cropX, cropY, cropW, cropH;
    /// planes の中の Y / U / V の先頭 [バイト]、行の間隔、画素の間隔
    public uint yOffset, yRow, yPixel;
    public uint uOffset, uRow, uPixel;
    public uint vOffset, vRow, vPixel;
    public uint pad0, pad1;
}

StructuredBuffer<MobileParams> mobileParams;
/// Y / U / V の各プレーンを 4 バイト境界に揃えて詰めたもの
StructuredBuffer<uint> planes;
WTexture2D<float4> rgbOut;
Texture2D<float4> decoded;
RWStructuredBuffer<uint> rgba8;

uint planeByte(uint offset)
{
    return (planes[offset >> 2] >> ((offset & 3u) * 8u)) & 0xFFu;
}

/// Rust の `f as u8` (0〜255 に飽和して 0 方向へ切り捨て)
float toU8(float v)
{
    return trunc(clamp(v, 0.0, 255.0));
}

[shader("compute")]
[numthreads(16, 16, 1)]
void yuvToRgb(uint3 tid : SV_DispatchThreadID)
{
    MobileParams p = mobileParams[0];
    uint x = tid.x;
    uint y = tid.y;
    if (x >= p.outW || y >= p.outH)
        return;
    uint uw = p.uprightW;
    uint uh = p.uprightH;
    uint uy = min(uint(p.cropY + (float(y) + 0.5) * p.cropH / float(p.outH)), uh - 1);
    uint ux = min(uint(p.cropX + (float(x) + 0.5) * p.cropW / float(p.outW)), uw - 1);
    if (p.mirror != 0)
        ux = uw - 1 - ux;
    uint sx = ux;
    uint sy = uy;
    uint r = p.rotation % 360u;
    if (r == 90u) { sx = uy; sy = p.imgH - 1 - ux; }
    else if (r == 180u) { sx = p.imgW - 1 - ux; sy = p.imgH - 1 - uy; }
    else if (r == 270u) { sx = p.imgW - 1 - uy; sy = ux; }
    float luma = float(planeByte(p.yOffset + sy * p.yRow + sx * p.yPixel));
    float u = float(planeByte(p.uOffset + (sy / 2) * p.uRow + (sx / 2) * p.uPixel)) - 128.0;
    float v = float(planeByte(p.vOffset + (sy / 2) * p.vRow + (sx / 2) * p.vPixel)) - 128.0;
    float3 rgb = float3(toU8(luma + 1.402 * v), toU8(luma - 0.344 * u - 0.714 * v), toU8(luma + 1.772 * u));
    rgbOut.Store(uint2(x, y), float4(rgb / 255.0, 1.0));
}

[shader("compute")]
[numthreads(16, 16, 1)]
void packRgba8(uint3 tid : SV_DispatchThreadID)
{
    MobileParams p = mobileParams[0];
    if (tid.x >= p.outW || tid.y >= p.outH)
        return;
    float4 c = decoded.Load(int3(int(tid.x), int(tid.y), 0));
    uint4 b = uint4(uint3(clamp(c.rgb * 255.0 + 0.5, 0.0, 255.0)), 255u);
    rgba8[tid.y * p.outW + tid.x] = b.x | (b.y << 8) | (b.z << 16) | (b.w << 24);
}
