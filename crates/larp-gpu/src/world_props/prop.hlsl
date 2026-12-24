// Compute-only command lists cannot use an RTV or an index-buffer draw.
// Rasterize one bounded opaque mesh on the upscaler's actual GPU resources.
cbuffer Params : register(b0) {
    uint2 origin;
    uint2 display;
    uint2 render;
    uint2 textureSize;
    uint indexOffset;
    uint textureOffset;
    uint count;
    uint flags;
}
Texture2D<float> scene : register(t0);
ByteAddressBuffer mesh : register(t1);
RWTexture2D<float4> color : register(u0);

float3 texel(uint2 p) {
    uint rgba = mesh.Load(textureOffset + 4 * (p.y * textureSize.x + p.x));
    float3 rgb = float3(rgba & 255, (rgba >> 8) & 255, (rgba >> 16) & 255) / 255.;
    return pow(rgb, 2.2);
}
float3 bilinear(float2 uv) {
    float2 p = saturate(uv) * (textureSize - 1);
    uint2 a = (uint2)p;
    uint2 b = min(a + 1, textureSize - 1);
    float2 f = frac(p);
    return lerp(lerp(texel(a),texel(uint2(b.x,a.y)),f.x),
                lerp(texel(uint2(a.x,b.y)),texel(b),f.x),f.y);
}
float area(float2 a, float2 b) { return a.x*b.y-a.y*b.x; }
groupshared uint visible;
// The host caps the complete scene at 512 triangles. One thread can
// contribute two ids. Resolve all objects against the same scene sample.
groupshared uint ids[512];

[numthreads(16,16,1)]
void main(uint3 tile : SV_GroupID, uint3 tid : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
    if (lane == 0) visible = 0;
    GroupMemoryBarrierWithGroupSync();
    for (uint face = lane; face < count; face += 256) {
        uint3 tri = mesh.Load3(indexOffset + 16*face);
        float2 a = asfloat(mesh.Load2(32*tri.x));
        float2 b = asfloat(mesh.Load2(32*tri.y));
        float2 c = asfloat(mesh.Load2(32*tri.z));
        float2 lo = origin + 16*tile.xy;
        if (all(max(a,max(b,c)) >= lo) && all(min(a,min(b,c)) < lo+16)) {
            uint n;
            InterlockedAdd(visible,1,n);
            ids[n]=face;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    uint2 pixel = origin + tid.xy;
    if (any(pixel >= display) || visible==0) return;
    float2 p = float2(pixel) + 0.5;
    uint2 coord = min(uint2(p * render / display), render - 1);
    float front = scene.Load(int3(coord,0));
    if (!(front>=0 && front<=1)) return;
    uint best = count;
    float2 uv = 0;
    float shade = 0;
    [loop] for (uint i=0;i<visible;++i) {
        uint id = ids[i];
        uint4 tri = mesh.Load4(indexOffset + 16*id);
        float4 a = asfloat(mesh.Load4(32*tri.x));
        float4 b = asfloat(mesh.Load4(32*tri.y));
        float4 c = asfloat(mesh.Load4(32*tri.z));
        float det = area(b.xy-a.xy,c.xy-a.xy);
        if (abs(det)<1.e-6) continue;
        float3 w = float3(area(b.xy-p,c.xy-p),area(c.xy-p,a.xy-p),area(a.xy-p,b.xy-p))/det;
        if (any(w < -1.e-6)) continue;
        float z = dot(w,float3(a.z,b.z,c.z));
        if ((flags&1) ? z < front : z > front) continue;
        if (z==front && id>=best) continue;
        float2 t = w.x*asfloat(mesh.Load2(32*tri.x+16))
                 + w.y*asfloat(mesh.Load2(32*tri.y+16))
                 + w.z*asfloat(mesh.Load2(32*tri.z+16));
        uv = t / dot(w,float3(a.w,b.w,c.w));
        shade = asfloat(tri.w);
        front = z;
        best = id;
    }
    if (best<count) {
        float3 rgb = bilinear(uv)*shade;
        if ((flags&2)==0) rgb=pow(saturate(rgb),1./2.2);
        color[pixel]=float4(rgb,1);
    }
}
