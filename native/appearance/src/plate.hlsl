// Premultiplied orthographic views of the 3D caps. One cached surface per design and legend.
// Coordinates in physical pixels. The switch stays on the plate throughout the stroke.
struct Key { float4 rect; float4 press; };
cbuffer Plate : register(b0) {
    float4 frame;  // width, height, bevel width, reserved
    Key keys[80];
};
Texture2D cap : register(t0);
Texture2D stem : register(t1);
SamplerState trilinear : register(s0);
struct Fragment {
    float4 position : SV_POSITION;
    float2 at : TEXCOORD0;
    nointerpolation float2 size : TEXCOORD1;
    nointerpolation float4 press : TEXCOORD2;
};
Fragment vertex(uint id : SV_VertexID, uint instance : CAPINDEX) {
    Key k = keys[instance];
    uint i = id % 6;
    float2 uv = float2(i == 1 || i == 2 || i == 4, i == 2 || i == 4 || i == 5);
    Fragment v;
    // Margins allow the contact penumbra to extend below the foot.
    v.at = (uv*1.20-.10) * k.rect.zw;
    v.size = k.rect.zw;
    v.position = float4((k.rect.xy + v.at) / frame.xy * float2(2,-2) + float2(-1,1), 0, 1);
    v.press = k.press;
    return v;
}
float box(float2 p, float2 h, float radius) {
    float2 q = abs(p)-h+radius;
    return min(0,max(q.x,q.y)) + length(max(q,0)) - radius;
}
float4 over(float4 a, float4 b) { return a + b * (1-a.a); }
float4 pixel(Fragment v) : SV_TARGET {
    float2 edge = min(v.position.xy, frame.xy - v.position.xy);
    float2 halfSize = v.size*.5;
    float u = min(v.size.x,v.size.y);
    float2 p = v.at - halfSize;
    // Rounded frame corners cover both keycaps and the board shadow.
    clip(-box(v.position.xy-frame.xy*.5, frame.xy*.5, frame.z));
    if (v.press.y < -1.5) {
        float d = min(edge.x,edge.y) / frame.z;
        float a = .33*pow(saturate(1-d),2) + .08*saturate(1-d*.38);
        return float4(float3(.056,.09,.12)*a,a);
    }
    float travel = v.press.x;
    float lift = 1-saturate(travel);
    float glass = v.press.y;
    float descent = u*.117*travel;
    float2 crown = p - float2(0, descent);
    float2 uv = crown/v.size + .5;
    // Move the legend rigidly, shortening only the wall. Keep its lower
    // edge at the stationary seat, including on a two-row key.
    float foot = v.size.y-.012*u;
    float skirt = .20*u;
    float wall = saturate(1.-(foot-v.at.y)/(skirt-descent));
    uv.y += max(0.,descent)*wall/v.size.y;
    float mask = saturate(.5+min(min(uv.x,1-uv.x)*v.size.x,min(uv.y,1-uv.y)*v.size.y));
    float4 top = cap.Sample(trilinear, uv) * mask;
    float4 layers = 0;
    if (glass >= 0) {
        float rise = max(0.,descent)*.5;
        float d = box(p - u*float2(.012,.012+.035*lift) - float2(0,rise),
                      halfSize - u*float2(.022,.039) - float2(0,rise),u*.11);
        float penumbra = max(1.,u*(.011+.052*lift));
        float a = (1-smoothstep(-penumbra,penumbra,d)) * (.27+.20*lift);
        a += .15*(1-smoothstep(-1,1,d));
        a *= (glass > 0 ? .32 : 1) * (.4+.6*lift);
        layers = float4(float3(.072,.082,.096)*a,a);
    }
    [branch] if (glass != 0) {
        float2 st = p/(u*.78);
        float r = max(abs(st.x),abs(st.y));
        float2 refracted = st * (glass > 0 ? .90+.65*dot(st,st) : 1.);
        float4 sw = stem.SampleLevel(trilinear, refracted+.5,
                       glass < 0 ? max(0,log2(192./(.78*u))) : glass>.35 ? 2.4 : 3.9);
        sw *= (1-smoothstep(.49,.50,r)) * (glass < 0 ? 1 : glass);
        layers = over(sw,layers);
    }
    if (glass >= 0) {
        top.rgb = lerp(top.rgb, top.aaa, v.press.z);
        layers = over(top,layers);
    } else {
        layers.rgb = lerp(layers.rgb, layers.aaa, v.press.z);
    }
    return layers*v.press.w;
}
