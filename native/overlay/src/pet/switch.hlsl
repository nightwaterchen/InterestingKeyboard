// Same vertex layout and linear, premultiplied blending as the flying caps.
// mat 0..12 matches pet/model.rs. Positions are in switch model units.
cbuffer Switch : register(b0) {
    float4 screen;    // scale x/y, center x, floor y
    float4 view;      // yaw sin/cos, camera elevation sin/cos
    float4 shoulders; // left sin/cos, right sin/cos
    float4 cover;     // contact shade, shared depth interval, socket clearance, stem lift
    float4 attitude;  // roll sin/cos, sitting, visible floor shadow
    float4 legs;      // hip angles in the frontal plane
    float4 pitch;     // forward swing at each hip
    float4 fingers;   // left/right grip, wrist sin/cos
};

struct Varying {
    float4 position : SV_POSITION;
    float3 n : NORMAL;
    float3 local : TEXCOORD0;
    nointerpolation uint material : TEXCOORD1;
    nointerpolation float shade : TEXCOORD2;
};

float2 rotate2(float2 p, float2 angle) {
    return p * angle.y + float2(-p.y,p.x) * angle.x;
}

float3 camera(float3 p) {
    p.xz = rotate2(p.xz, float2(-view.x, view.y));
    p.yz = rotate2(p.yz, view.zw);
    p.xy = rotate2(p.xy, attitude.xy);
    return p;
}

Varying vertex(float4 pt : POSITION, float3 normal : NORMAL) {
    uint id = (uint)pt.w;
    float3 p = pt.xyz;
    // A low-profile socket has less clearance inside the skirt. The housing
    // and limb pivots stay fixed, even when typing through an idle gesture.
    if (id == 6 && p.y > 172.) p.y = 172. + (p.y - 172.) * cover.z;
    // The cross stem and the original orange cap move in switch-local space.
    // The housing and both feet stay still on any edge.
    if (id == 6 || id == 11 || id == 12) p.y += cover.w;
    uint joint = id >> 5;
    if (joint == 3 || joint == 4) {
        bool right = joint == 4;
        float3 hip = float3(right ? 26. : -26., 60., 0.);
        float2 bend = right ? pitch.zw : pitch.xy;
        float2 swing = right ? legs.zw : legs.xy;
        p -= hip;
        p.yz = rotate2(p.yz, bend);
        normal.yz = rotate2(normal.yz, bend);
        p.xy = rotate2(p.xy, swing);
        normal.xy = rotate2(normal.xy, swing);
        p += hip + float3(0., -7., 49.)*attitude.z;
    } else if (joint > 0) {
        bool right = (joint & 1) == 0;
        float2 hinge = float2(right ? 72 : -72, 124);
        float2 angle = right ? shoulders.zw : shoulders.xy;
        if (joint >= 5) {
            p = lerp(float3(hinge.x,45.,0.),p,right ? fingers.y : fingers.x);
            // The pad turns about the cuff independently of the rigid rod.
            float2 wrist = float2(hinge.x,45.);
            float2 undo = float2(-angle.x,angle.y);
            p.xy = rotate2(rotate2(p.xy - wrist,undo),fingers.zw) + wrist;
            normal.xy = rotate2(rotate2(normal.xy,undo),fingers.zw);
        }
        p.xy = rotate2(p.xy - hinge, angle) + hinge;
        normal.xy = rotate2(normal.xy, angle);
    }
    Varying v;
    v.local = p;
    v.material = id & 31;
    v.shade = cover.x;
    p = camera(p);
    v.n = camera(normal);
    v.position = float4(p.xy * screen.xy + screen.zw, .5 - p.z * cover.y, 1);
    return v;
}

float strip(float x, float width) {
    return 1 - smoothstep(width * .54, width, abs(x));
}

float4 pixel(Varying v) : SV_TARGET {
    uint m = v.material;
    float3 p = v.local;
    if (m == 10) {
        float2 d = p.xz / float2(73., 49.);
        float a = .16 * pow(saturate(1 - dot(d,d)), 2);
        d = float2(abs(p.x)-26.,p.z) / float2(15.,16.);
        a += .30 * pow(saturate(1 - dot(d,d)), 2);
        return float4(.19,.135,.10,1)*a*attitude.w;
    }
    float3 n = normalize(v.n);
    float3 r = reflect(float3(0,0,-1),n);
    float key = saturate(dot(n,float3(-.48,.65,.59)));
    float fill = saturate(dot(n,float3(.79,.35,.48)));
    float rim = pow(1-saturate(abs(n.z)),3);
    float l = .57 + .37*key + .17*fill + .09*n.y;
    float band = r.x + .24*r.y;
    float window = strip(band+.59,.26)*saturate(.74 + .86*r.y)
                 + strip(r.y-.16*r.x-.76,.14)*.78;
    float glint = pow(saturate(dot(r,float3(-.44,.56,.70))),20);
    float3 c;
    if (m >= 11) {
        // Satin orange plastic. Keep the rolled edge bright and the underside warm.
        float h = saturate((p.y-166.)/88.);
        c = float3(1.,.504,.286) * (.69 + .29*key + .18*fill + .095*h + .015*n.y);
        c += float3(.015,.045,.047)*h + .11*window + .17*glint + .082*rim;
        c += .04*strip(p.x+35.,55.)*saturate(n.y);
        if (m==12) c*=.58;
    } else if (m==8 || m==9) {
        // Smoked clear plastic with a denser edge. The gold slider and contacts
        // draw first and stay visible through the translucent bevels.
        float edge = m==9 ? .20 : 0;
        float pane = strip(p.x + 47 + .14*(p.y-143),4.6) + strip(p.x - 39,2.9)
                   + .42*strip(p.x+33,12.);
        float spec = saturate(.24*window + .52*glint + .42*rim + .43*pane
                   + .46*strip(band+.34,.08) + .15*strip(r.y+.05,.13));
        float seam = strip(p.y-126.,.9) + strip(p.y-161.,.8);
        float shade = v.shade*smoothstep(138.,162.,p.y);
        float a = saturate(.21 + edge + .28*rim + .42*spec + .18*seam + .14*shade);
        c = lerp(float3(.47,.49,.52)*(.71+.40*l) - shade*.30, 1, spec);
        c += seam*.15;
        return float4(saturate(c)*a,a);
    } else if (m==4 || m==5 || m==7) {
        // Two soft boxes, a narrow kicker and a dark studio flag reflected in metal.
        float stripe = strip(r.x-.38-.06*r.y,.15);
        float env = .24 + .22*key + .17*r.y + .42*strip(r.x+.44,.41)
                   + .35*strip(r.x-.85,.26) + .41*stripe + .31*window
                   - .18*strip(r.x+.05,.19);
        float3 alloy = m==7 ? float3(.96,.65,.22) : float3(.96,.85,.70);
        c = alloy*max(.12,env) + .22*glint + .13*rim;
        if (m==5) c*=.42;
        if (m==7) c += float3(.12,.065,.01);
    } else if (m==6) {
        float a = v.shade*smoothstep(119.,164.,p.y);
        c = float3(1.,.666,.195)*(l-.21*a) + .09*glint + .07*rim;
        c *= 1 - .23*(1-saturate(n.y))*smoothstep(171.,176.,p.y);
        c += .12*saturate(n.y)*smoothstep(193.,198.,p.y);
        c += float3(.015,.076,.065)*smoothstep(174.,199.,p.y);
    } else {
        float3 resin = float3(.67,.652,.634);
        if (m==1) resin += .095;
        if (m==2) resin *= .40;
        if (m==3) resin *= .74;
        float ao = .18*smoothstep(90.,108.,p.y)*(1-smoothstep(107.,110.,p.y));
        ao += .12*(1-smoothstep(57.,63.,p.y));
        ao += .12*strip(p.y-117.,1.3);
        ao += .053*strip(abs(p.x)-32.,9.)*saturate(n.z);
        c = resin*(l-ao+.04*strip(p.x+43.,70.)) + .075*window + .055*glint + .06*rim;
    }
    return float4(saturate(c),1);
}
