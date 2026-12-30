struct Cap {
    float4 x, y, z;
    float4 tone;
    float4 material; // type, edge opacity / layered wool, highlight strength, half-width at shoulder
    float4 geometry; // width and height beyond 1U, depth order, fade
    float4 optics;   // perceptual roughness, metalness, fiber sheen, fog
    float4 elastic;  // normal strain in the collision frame, sin/cos of its spin
    float4 contact; // projected support on the desktop floor, radius and intensity
    float4 textile; // torsion, bending, free yarn tip deflection
};
cbuffer Caps : register(b0) { Cap caps[80]; };
Texture2D crown : register(t0);
Texture2D<float2> coating : register(t1);
Texture2D<float> lattice : register(t2);
SamplerState linearClamp : register(s0);
Texture2D knitTile : register(t3);
Texture2D bodyFinish : register(t4);
SamplerState yarnWrap : register(s1);

struct Fragment {
    float4 position : SV_POSITION;
    float3 normal : NORMAL;
    float3 local : TEXCOORD0;
    float2 uv : TEXCOORD1;
    nointerpolation float part : TEXCOORD2;
    nointerpolation float4 tone : TEXCOORD3;
    nointerpolation float4 material : TEXCOORD4;
    nointerpolation float fade : TEXCOORD5;
    nointerpolation float4 optics : TEXCOORD6;
    float3 tangent : TEXCOORD7;
    float2 mold : TEXCOORD8;
    nointerpolation float seedAndCoat : TEXCOORD9;
    nointerpolation float2 finishScale : TEXCOORD10;
    nointerpolation float3 localY : TEXCOORD11;
};

Fragment cap_vertex(float4 pt, float3 n, uint instance, bool textile) {
    Cap cap = caps[instance];
    float part = pt.w;
    float2 excess = cap.geometry.xy;
    float crownHalf = cap.material.w;
    float2 stretch = sign(pt.xy) * .5 * saturate(abs(pt.xy) / crownHalf);
    if (part >= 2 && part <= 4) {
        stretch = part < 2.5 ? sign(pt.xy) * .5 * saturate((abs(pt.xy) - .16) / .20) : 0;
    }
    float3 local = float3(pt.xy + stretch * excess, pt.z);
    if (cap.material.x == 6) {
        // Rounded meniscus, with the original mounting socket left intact.
        float outside = (part < .5 || part > 4.5) ? 1 : 0;
        float crown = smoothstep(.09,.19,pt.z) * outside;
        float swell = (1 - pow(abs(pt.z/.24),2)) * outside;
        local.xy += pt.xy*.060*swell;
        local.z += crown*(.040-.36*pt.x*pt.x-.20*pt.y*pt.y);
        n.xy += crown*float2(.72,.40)*pt.xy*abs(n.z);
        n.z += (1-crown)*outside * .64*pt.z;
    }
    float2 surfaceCoord = pt.xy;
    float2 inkPlane = local.xy;
    float3 warp = float3(1,0,0);
    if (textile && cap.material.x == 7 && part < 6.) {
        // Unroll a continuous sheet over the shoulder before compression.
        // Vary the origin, not the gauge, between neighbouring keys.
        float2 w = abs(pt.xy);
        w = w / max(.01,max(w.x,w.y));
        w *= w; w *= w; w *= w;
        float2 outward = sign(pt.xy)*w*rsqrt(max(.001,dot(w,w)));
        float drop = max(0., (crownHalf > .4 ? .085 : .197) - local.z);
        float2 cloth = local.xy + .84*drop*outward;
        float seed = frac(cap.z.w);
        surfaceCoord = cloth * float2(2.50,2.50) + float2(.17*seed,.11*seed);
        // Slightly uneven tension travels continuously over the outer edge.
        surfaceCoord += .016 * sin(surfaceCoord.yx * 6.2 + surfaceCoord * 3.1);
        n = normalize(n);
        if (part < .5 || part > 4.5) {
            float loft = knitTile.SampleLevel(yarnWrap, surfaceCoord, 2.35).w;
            float edge = smoothstep(-.235,-.184,pt.z);
            local += n * ((loft - .60)*.061 + .004)*edge;
            // Parallel-transport the horizontal tangent over the shoulder.
            warp -= n.x * (n + float3(0,0,1)) / max(1+n.z,.10);
        }
    }
    if (textile) {
        // Bend the crown, skirt, socket and underside together, preserving
        // the thickness of the mold. The two modes are torsion and bending.
        float2 bend = cap.textile.xy;
        local.z += bend.x*pt.x*pt.y + bend.y*(pt.x*pt.x - .55*pt.y*pt.y);
        float2 slope = bend.x*pt.yx + bend.y*pt.xy*float2(2,-1.1);
        n.xy -= n.z*slope / (1 + excess);
        if (part >= 6.) {
            // The first ring stays sewn into the rim while free ends trail
            // the motion. Vary the response along each side of the cap.
            float t = part - 6.;
            float2 drift = cap.textile.zw * t * t;
            local.xy += drift * (.7 + .6 * pt.yx);
            local.z += dot(drift,pt.xy);
        }
        // Knit gathers into soft ridges across the compressed sidewall.
        if (cap.material.x == 7 && part < .5) {
            float squeeze = saturate(1-min(cap.elastic.x,cap.elastic.y));
            n.z += squeeze * sin(31*pt.z + 4*pt.x - 2*pt.y) * (1-abs(n.z));
        }
    }
    float4 homogeneous = float4(local, 1);
    float3x3 basis = float3x3(normalize(cap.x.xyz), normalize(cap.y.xyz), cap.z.xyz);
    Fragment v;
    float depth = dot(cap.z.xyz, local) / (1 + max(excess.x, excess.y));
    v.position = float4(dot(cap.x, homogeneous), dot(cap.y, homogeneous),
                        cap.geometry.z - depth * .007, 1);
    v.normal = mul(basis, n);
    v.tangent = mul(basis, warp);
    v.localY = mul(basis, float3(0,1,0));
    // Roll in 3D first. The solver measures impact in its two screen-plane
    // collision axes. A sideways cap must still squash vertically on landing.
    [branch] if (any(cap.elastic.xy != 1)) {
        float s=cap.elastic.z, c=cap.elastic.w;
        float2x2 unspin=float2x2(c,-s,s,c);
        float2 box=mul(unspin,mul(basis,local).xy);
        float2 strain=cap.elastic.xy-1;
        float2 distance=saturate(2*abs(box.yx)/(1+excess.yx));
        float2 bulge=max(strain,0)*(.19-.61*distance*distance);
        float2 stretchXY=cap.elastic.xy+bulge;
        // Loose ends hang a little below the middle of the compressed
        // weave. The first axis runs along the contact, the second across it.
        float2 pressed=box*stretchXY;
        float slope=0;
        if (textile) {
            float span=1+max(excess.x,excess.y);
            float t=box.x/span;
            float fold=(cap.material.x==7 ? .14 : .18)*strain.y*strain.y;
            pressed.y+=fold*(t*t-.10);
            slope=2*fold*t/span;
        }
        float2 center=float2(cap.x.w,cap.y.w);
        v.position.xy=center+mul(pressed,unspin)*float2(length(cap.x.xyz),length(cap.y.xyz));
        // Transform the normal as an inverse transpose, including the curve
        // of the two flanks. Ink UVs stay in the original undeformed mold.
        float2 tilt=-4.88*max(strain,0)*box*box.yx/((1+excess.yx)*(1+excess.yx));
        tilt.y+=slope;
        float2 normal=mul(unspin,v.normal.xy);
        normal=(normal*stretchXY.yx-normal.yx*tilt.yx)/max(.35,stretchXY.x*stretchXY.y);
        v.normal.xy=mul(normal,unspin);
        v.normal.z*=cap.elastic.x*cap.elastic.y;
    }
    v.local = local;
    v.mold = surfaceCoord;
    v.seedAndCoat = cap.z.w;
    // The straight-alpha ink canvas uses the original workbench's projected face coordinates.
    float2 span = 1 + excess;
    v.finishScale = float2(1, -1) / (span + (crownHalf > .4 ? .22 : .50));
    float2 inset = crownHalf > .4 ? float2(.053,.0795) : float2(.112,.13);
    float2 origin = float2(.5,.5) + (crownHalf > .4 ? float2(-.001,-.0375) : float2(0,-.085)) / span;
    v.uv = origin + (cap.material.x == 7 ? inkPlane : local.xy) * float2(1,-1) / (crownHalf + .5*excess) * (.5 - inset/span);
    v.part = part;
    v.tone = cap.tone;
    v.material = cap.material;
    // A stitch occupies the same physical width on a space bar and a 1U.
    if (textile && cap.material.x == 7) v.material.zw = 1/span;
    v.optics = cap.optics;
    v.fade = cap.geometry.w;
    return v;
}

Fragment vertex(float4 pt : POSITION, float3 n : NORMAL, uint instance : CAPINDEX) {
    return cap_vertex(pt, n, instance, false);
}

Fragment textile_vs(float4 pt : POSITION, float3 n : NORMAL, uint instance : CAPINDEX) {
    return cap_vertex(pt, n, instance, true);
}

float hash(float2 p) {
    float3 q = frac(p.xyx * float3(.1031,.1030,.0973));
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}
float noise(float2 p) {
    float2 a = floor(p), t = frac(p);
    t = t*t*(3-2*t);
    float2 uv = (frac(a/256.+.5)*256.+t+.5)/257.;
    return lattice.SampleLevel(linearClamp,uv,0);
}
float fifth(float x) { float x2 = x*x; return x2*x2*x; }
float band(float d, float width, float blur) {
    return 1 - smoothstep(width-blur, width+blur, abs(d));
}

// Studio ceiling, two softboxes and a dark horizon. Directions stay in view space.
float3 studio(float3 r, float rough) {
    float blur = .018 + rough*rough*.69;
    float sky = smoothstep(-.43-blur,.13+blur,r.y);
    float3 c = lerp(float3(.31,.255,.21),float3(.78,.87,1.02),sky);
    c *= 1 - .86*band(r.y + .16*r.x + .27,.14,blur);
    float u = r.x + .34*r.y;
    float panel = band(u+.15,.144,blur) * smoothstep(.08,.42,r.y);
    float strip = band(u-.39,.028,blur) * smoothstep(-.35,.0,r.y);
    float bounce = band(r.y-.26*r.x+.58,.051,blur);
    return c + float3(1.06,1.01,.94) * (panel*2.55 + strip*3.8 + bounce*1.65) / (1+5*rough*rough);
}

// Isotropic GGX microfacets with Smith visibility and Schlick Fresnel.
float3 highlight(float3 n, float3 l, float rough, float3 f0) {
    float3 h = normalize(l+float3(0,0,1));
    float nl = saturate(dot(n,l)), nv = max(abs(n.z),.025);
    float nh = saturate(dot(n,h));
    float a = max(.10,rough*rough), a2 = a*a;
    float d = nh*nh*(a2-1)+1;
    float visibility = .5 / max(.0001,nl*sqrt(nv*nv*(1-a2)+a2)+nv*sqrt(nl*nl*(1-a2)+a2));
    return (f0+(1-f0)*fifth(1-h.z)) * (a2 * visibility * nl / (3.14159*d*d));
}

// Shade a bundle of matte fibres. The glyph supplies yarn dye before
// lighting, so every coloured stitch keeps its own normals and shadows.
float4 wool(Fragment v, float3 n, float3 light, float3 tint, float alpha) {
    float2 du = ddx(v.mold), dv = ddy(v.mold);
    float2 dx = ddx(v.uv), dy = ddy(v.uv);
    float4 knit = knitTile.SampleGrad(yarnWrap, v.mold, du, dv);
    float2 across = knit.rg * 2 - 1;
    float3 t = normalize(v.tangent);
    float3 b = cross(n,t);
    float3 strand = normalize(n + (across.x*t+across.y*b)*.87);
    float rim = 1 - saturate(abs(n.z));
    float wrap = saturate(.38+.62*dot(strand, light));
    float nap = (.028 + .15*rim*rim) * (.68+.32*knit.a);
    nap += .11*saturate(2.9*(knit.b-knit.a*.73-.15));
    float shade = (.72+.40*wrap) * (.083+1.14*knit.b);
    float2 coat = 0;
    bool face = v.part > 4.5;
    [branch] if (face) {
        // The dye wraps a little way around the curved strands. A finer
        // over-stitch preserves thin strokes without snapping text to a grid.
        float4 stitch = knitTile.SampleGrad(yarnWrap, v.mold*2.38, du*2.38, dv*2.38);
        float2 yarnNormal = stitch.xy * 2 - 1;
        float2 aspect = v.material.zw;
        float2 uv = v.uv + (across*.003 + yarnNormal*.005)*float2(-1,1)*aspect;
        float4 dye = crown.SampleGrad(linearClamp,uv,dx,dy);
        float cover = smoothstep(.015,.83,dye.a);
        // The raised colour thread casts a shallow contact shadow into
        // the larger loops beneath. Fade below one visible thread.
        float2 offset = float2(.005,.006)*aspect;
        float under = crown.SampleGrad(linearClamp,uv-offset,dx*1.5,dy*1.5).a;
        float close = 1-smoothstep(.006,.020,max(length(dx),length(dy)));
        shade *= 1 - .46*under*(1-cover)*close;
        float3 woolDye = dye.rgb/max(.001,dye.a);
        float fiberLight = saturate(.50 + .52*dot(yarnNormal, float2(-.6,.8)));
        float thread = .04 + .98*stitch.b + .26*fiberLight;
        tint = v.material.y > 0 ? dye.rgb : lerp(tint,woolDye,cover);
        shade = lerp(shade,thread*(.80+.20*shade), cover);
        float darkDye = saturate(1.-dot(tint,float3(.35,.45,.20)));
        nap += cover * darkDye * (.035 + .65*stitch.b*stitch.b*fiberLight);
        if (v.seedAndCoat >= 1) coat = coating.SampleLevel(linearClamp,v.uv,0);
    }
    float ao = v.part < .5 || face ? .78+.22*smoothstep(-.235,.20,v.local.z)
                                       : (v.part>3.5 ? .44 : v.part>2.5 ? .91 : .68);
    float3 color = (tint*shade + nap*(.57 + .43*tint))*ao;
    if (v.seedAndCoat >= 1) {
        float3 glossy = highlight(strand,light,.32,.048) + .085*studio(reflect(float3(0,0,-1),strand),.3);
        color = lerp(color,color*.92+.058,coat.y) + coat.x*glossy;
    }
    return float4(saturate(color)*alpha,alpha)*v.fade;
}

float4 pixel(Fragment v) : SV_TARGET {
    float3 n = normalize(v.normal);
    float3 l = normalize(float3(-.52,.72,.79));
    float3 tint = v.tone.rgb;
    float alpha = v.tone.a;
    float rough = v.optics.x;
    float metal = v.optics.y;
    float fog = v.optics.w;
    int kind = (int)v.material.x;
    [branch] if (v.part >= 6.) {
        float rim = 1-abs(n.z);
        float fiber = .90 + .18*saturate(dot(n,l)) + .12*rim;
        float a = alpha * v.fade * lerp(.67,.21,saturate(v.part - 6.));
        return float4(saturate(tint*fiber)*a,a);
    }
    [branch] if (kind == 7) return wool(v,n,l,tint,alpha);
    bool face = v.part > 4.5;
    bool outer = v.part < .5 || face;
    bool clear = kind == 1;
    bool gel = kind == 6;
    bool frosted = kind == 2;
    float height = smoothstep(-.235,.20,v.local.z);
    float2 p = v.local.xy;
    float seed=frac(v.seedAndCoat);
    if(kind==4 || kind==5) p+=float2(seed*.81,frac(5.7*seed)*1.5);
    // Unfold the textile and wood along the side walls, in physical 1U units.
    float2 sideWeight = smoothstep(.33,.415,abs(v.mold));
    p += sideWeight * sign(v.mold) * max(0,.19-v.local.z) * .68;
    float footprint = max(length(ddx(p)),length(ddy(p)));
    float micro = hash(floor(p*231.0))-.5;
    float grain = micro * (1-smoothstep(.006,.021,footprint));
    float2 bump = 0;
    float relief = 1;
    float holes = 0;
    float2 coat = 0;
    bool sprayed = face && (uint(v.seedAndCoat) & 1) != 0;
    [branch] if (sprayed) {
        coat=coating.SampleLevel(linearClamp,v.uv,0);
    }
    float gloss=coat.x, matte=coat.y;
    float3 tangent = normalize(v.tangent);
    float3 bitangent = cross(n,tangent);
    [branch] if (kind == 3) {
        float brush = noise(p*float2(8,305))-.5;
        brush *= 1-smoothstep(.004,.019,footprint);
        bump.y = .092 * brush;
        tint *= 1+.13*brush+.045*grain;
        rough += .10*brush;
    } else if (kind == 4) {
        float warp = noise(p*3.2) + .50*noise(p*7.6+11) + .15*noise(p*29) + .062*noise(p*74.);
        float fault = abs(sin(5.7*p.x - 4.3*p.y + 4.6*warp));
        float veins = exp2(-fault*10) * (.42+.58*noise(p*16));
        tint = lerp(tint*(.851+.205*warp+.065*grain),lerp(.83,.36,step(.54,tint.g)),veins*.62);
        tint += .083*band(fault-.13,.032,.07)*warp;
        rough += veins*.21;
        bump.y = veins*.052;
    } else if (kind == 5) {
        float axial = p.y + .095*noise(p*float2(2,4)) + .033*noise(p*float2(4,11)) + .052*p.x;
        float radial = length(float2(.52*p.x+.25,axial+1.2));
        float ring = frac(radial*15. + .81*noise(p*float2(2,7)));
        float fibers = noise(float2(p.x*10,axial*174));
        float grooves = smoothstep(.42,.93,ring)*(1-smoothstep(.93,1.,ring));
        tint *= 1.08 - grooves*.27 + (fibers-.5)*.34 + .08*grain;
        rough += (fibers-.5)*.17;
        bump.y = .095*(fibers-.5) - grooves*.065;
    } else if (kind == 8) {
        // Raised cord outlines looped petals. The connecting bobbin threads
        // are finer and more translucent than the embroidered outlines.
        float2 st=p*4.50;
        float2 f=frac(st)-.5;
        float r=length(f);
        float a=atan2(f.y,f.x+.00001);
        float angle=frac(a*.95492966+.5)*1.04719755-.52359878;
        float2 petal=r*float2(cos(angle),sin(angle))-float2(.285,0);
        float flower=abs(length(petal*float2(.64,1))-.093);
        float ring=abs(r-.11);
        float arch=abs(r-.452-.029*cos(6*a));
        float stitch=min(flower,min(ring,arch));
        float mesh=min(abs(f.x-f.y),abs(f.x+f.y));
        float net=min(mesh,abs(frac((f.x+f.y)*3. + .5)-.5)*.236);
        float aa=max(.005,footprint*1.98);
        float thread=1-smoothstep(.018-aa,.031+aa,stitch);
        float web=1-smoothstep(.004-aa,.012+aa,net);
        float knot=1-smoothstep(.024-aa,.043+aa,abs(r-.069));
        thread=max(knot,thread);
        // The bound hem and collar remain dense even where the net is open.
        float edge = max(abs(v.mold.x), abs(v.mold.y));
        float border = max(1-smoothstep(.009,.024,abs(v.local.z+.206)),
                           1-smoothstep(.007,.020,abs(edge-v.material.w)));
        holes=(1-thread)*(1-.59*web)*(1-.84*border);
        float braid=cos(78*a+32*r)*saturate(1-64*footprint);
        relief=.64+.39*thread+.17*knot-.13*saturate(stitch*17)+.14*grain+.11*braid;
        bump=normalize(f+.0001)*(.62*cos(stitch*67)+.16*braid);
    } else if (kind == 0 || frosted) {
        tint *= 1 + grain*(frosted ? .122 : .053);
        bump = float2(grain,hash(floor(p*219))-.5)*(frosted ? .070 : .025);
    }
    // Wrap the process around the shoulder and down the skirt in cap space.
    // Only lettering, images and local spray use the crown mask.
    uint process = uint(v.seedAndCoat) >> 1;
    float cavity = 1, film = 0;
    [branch] if (process > 0) {
        float drop = max(0., (v.material.w > .4 ? .085 : .197) - v.local.z);
        float2 fold = sideWeight * sign(v.mold) * .58;
        float2 sheet = v.local.xy + fold * drop;
        float4 finish = bodyFinish.Sample(linearClamp, .5 + sheet * v.finishScale);
        if (process == 1) {
            tint = finish.rgb + tint * (1. - finish.a);
        } else if (process < 4) {
            // The oxide follows the cap. Shift its hue towards shorter
            // wavelengths at grazing angles, under a clear specular layer.
            bool blue = process == 2;
            float thickness = saturate((finish.a - (blue ? .86 : .84)) / (blue ? .13 : .15));
            float edge = 1 - saturate(abs(n.z));
            float shift = edge * (blue ? .64 : 1.12) * (.55 + .45*thickness);
            float3 axis = float3(.57735,.57735,.57735);
            float3 oxide = finish.rgb*cos(shift) + cross(axis, finish.rgb)*sin(shift)
                + axis*dot(axis,finish.rgb)*(1-cos(shift));
            tint = lerp(tint, saturate(oxide), blue ? .91 : .93);
            rough = (blue ? .235 : .29) + (.5-thickness)*.095 + .055*grain;
            film = blue ? .056 : .087;
        } else {
            // Slopes are attached to the unfolded shell, including the
            // vertical component where the surface turns down the skirt.
            float depth = finish.a;
            float2 slope = (finish.rg - 128./255.) * float2(1,-1);
            float3 localZ = cross(tangent, v.localY);
            float3 gradient = tangent*slope.x + v.localY*slope.y - localZ*dot(fold,slope);
            float lip = saturate(length(slope)*3.2);
            float strength;
            if (process == 4) {
                // Polished blows reflect the two softboxes at different angles.
                strength = 1.04;
                rough = .305 + .07*depth - .11*lip + .035*grain;
                tint = lerp(tint, float3(.84,.83,.81), .26);
                cavity = 1 - .18*depth;
            } else if (process == 5) {
                strength = .88;
                rough = lerp(rough, .79, depth) - .14*lip;
                tint *= 1 + .18*lip - .25*depth;
                cavity = 1 - .76*depth;
            } else {
                strength = .52;
                rough = lerp(rough, .88, saturate(1.35*depth)) - .065*lip;
                metal *= 1 - .7*depth;
                tint = lerp(tint, float3(.21,.18,.16) + .16*finish.b, depth);
                tint += .13*lip*(1-depth);
                cavity = 1 - .60*depth;
            }
            n = normalize(n + (gradient - n*dot(n,gradient)) * strength * (1-.84*gloss));
            rough = clamp(rough, .12, .94);
        }
    }
    // The sprayed clearcoat levels the underlying grain. Etched areas scatter
    // the environment, including through transparent shells.
    [branch] if (sprayed) {
        rough = lerp(lerp(rough,.085,gloss),.89,matte);
        bump *= 1 - .84*gloss;
        bump += float2(grain,hash(floor(p*225))-.5)*matte*.17;
    }
    n = normalize(n + bump.x*tangent + bump.y*bitangent);
    float nv = saturate(abs(n.z));
    float3 r = reflect(float3(0,0,-1),n);
    float nl = saturate(dot(n,l));
    float3 albedo = tint*tint;
    float3 f0 = lerp(float3(.038,.038,.038),albedo,metal);
    f0 = lerp(f0,max(f0,.087),gloss);
    float3 spec = highlight(n,l,rough,f0);
    float3 env = studio(r,rough);
    float3 F = f0 + (1-f0)*fifth(1-nv);
    float occlusion = outer ? .68+.32*height : (v.part>3.5 ? .21 : v.part>2.5 ? .91 : .49);
    float3 irradiance = float3(.425,.441,.457) + .041*n.y + nl*float3(.643,.602,.565);
    irradiance += saturate(dot(n,float3(.85,-.12,.21))) * float3(.085,.102,.122);
    float3 lit = albedo*(1-metal)*irradiance*relief + (env*F*(1-.58*rough) + spec*.78);
    [branch] if (metal > .5) {
        lit = lit / (1 + .51 * lit);
        lit += .064*albedo;
    }
    if (film > 0) lit += film * (env + highlight(n,l,rough,.045));
    lit *= occlusion * cavity;
    [branch] if (v.optics.z > 0) {
        lit += tint * v.optics.z * (.072+.51*(1-nv)*(1-nv)) * relief;
        alpha *= 1-holes*.80;
        if (!outer && kind == 8) alpha *= .24;
    }
    [branch] if (clear || gel || frosted) {
        float edge = 1-nv;
        float thickness = (face ? .205 : .57) + edge*edge*.87 + (1-height)*.31;
        float3 transmission = exp2(-max(0,1-tint)*thickness*(gel ? 3.4 : 2.3));
        float3 internal = refract(float3(0,0,-1),n,gel ? .73 : .67);
        float caustic = band(internal.x-.45*internal.y + .42*v.mold.x + .03,.025,.04);
        float lip = band(v.local.z+.209,.008,.008);
        float scatter = lerp((frosted ? .79 : gel ? .46 : fog)*(1-.77*gloss),.98,matte);
        alpha=lerp(alpha, .91, matte);
        alpha*= 1-(frosted?.39:.095)*gloss;
        float fresnel = .036 + .964*fifth(edge);
        float3 body = transmission*albedo*(.34 + .42*nl + .16*height);
        body += scatter*(.05+.14*nl) * tint + .10*caustic*tint*(1-scatter);
        [branch] if (gel) {
            float2 q=abs(v.mold)-float2(.29,.29);
            float dEdge=length(max(0,q))+min(max(q.x,q.y),0);
            float inner=band(dEdge+.036,.021,.089);
            float rimGlow=saturate(.41-.63*n.y+.16*n.x);
            body += tint*tint*tint*(.16+.23*rimGlow)*inner;
            body += tint*(.19 + rimGlow*.28)*(1-height);
            body *= 1 - .235*band(dEdge-.049,.024,.032);
            alpha += (1-alpha) * (.10+.27*inner);
        }
        float3 reflection = (env*fresnel + spec*1.4) * (v.material.z*1.72) * (1-.47*scatter);
        float2 reflectedPanel=r.xy+float2(.145,.125);
        reflection += (.24*band(reflectedPanel.x+.28*r.y,.098,.069)*saturate(r.y*1.86+.36)
            + .63*band(r.x-.37*r.y+.38,.021,.040)*saturate(.5+.66*r.y))*(1-scatter)*(face?1:.31);
        float glint = saturate(dot(reflection,float3(.28,.58,.14)));
        float rim = saturate(edge*.70+thickness*.20+.19*lip);
        alpha = lerp(alpha,v.material.y,rim);
        alpha = saturate(alpha + (1-alpha)*glint + lip*.145);
        float d = max(abs(v.mold.x), abs(v.mold.y));
        float shoulder = band(d - v.material.w - .014, .005, .008);
        float edgeLight = (shoulder + band(d-.455,.006,.009)*.62 + lip*.7) * (1-scatter);
        float internalRim = band(d - v.material.w - .048,.011,.013);
        lit = body*occlusion*(1-.45*internalRim) + reflection/max(alpha,.16) + edgeLight*.60;
        alpha = saturate(alpha + .44*edgeLight + .21*internalRim);
        if (!outer) {
            lit *= v.part>3.5 ? .52 : .89;
            float lookingIn = smoothstep(-.25,.12,v.normal.z);
            float throughTop = saturate(v.tangent.z*v.tangent.z + .018);
            alpha *= (gel ? .24 : frosted ? .19 : .52) * (v.part > 1.5 ?
                (.06 + .52*throughTop + .21*lookingIn) : 1.);
            // Looking into the open underside reveals the tenon and webs.
            if (v.part>2.5) alpha=max(alpha, .64*smoothstep(.12,.9,v.normal.z));
            if (clear && v.part>1.5) {
                lit += tint*.30*band(abs(v.normal.z)-.13,.08,.18);
            }
        }
    }
    float3 glaze = 0;
    [branch] if (sprayed) {
        glaze = (env*.095 + spec*.35) * gloss;
        lit = lerp(lit, lit*.80+float3(.26,.268,.274)*(.92+.18*grain), matte*.79) + glaze;
    }
    // Printed pigment covers the substrate but still catches the studio light.
    float2 dx = ddx(v.uv), dy = ddy(v.uv);
    float3 color = sqrt(saturate(lit));
    [branch] if (!face) return float4(color * alpha, alpha) * v.fade;
    float4 ink = crown.SampleGrad(linearClamp,v.uv,dx,dy);
    float3 mark = ink.rgb * sqrt(saturate(.57 + .60*nl)) + ink.a * saturate(spec*.16 + .012*env + glaze + .082*matte);
    return float4(min(1,mark + color*alpha*(1-ink.a)),ink.a + alpha*(1-ink.a)) * v.fade;
}

// One instanced strip of occlusion where the tilted skirt meets the floor.
// Its width follows the support interval, shortening as the key lands on a corner.
struct ContactShade {
    float4 position : SV_POSITION;
    float2 offset : TEXCOORD0;
    nointerpolation float strength : TEXCOORD1;
};
ContactShade contact_vs(uint id : SV_VertexID, uint instance : SV_InstanceID) {
    Cap k = caps[instance];
    float2 p = float2((id==1 || id==2 || id==4) ? 1 : -1, id==2 || id==4 || id==5);
    ContactShade v;
    v.position = float4(k.contact.xy + p*float2(k.contact.z, length(k.y.xyz)*.079),.999,1);
    v.offset = p;
    v.strength = k.contact.w * k.geometry.w;
    return v;
}
float4 contact_ps(ContactShade v) : SV_TARGET {
    float2 p = v.offset;
    float halo = exp2(-5*p.x*p.x - 6*p.y*p.y);
    float penumbra = .48*halo + .52*exp2(-4*p.x*p.x - 29*p.y*p.y);
    float a = v.strength * penumbra;
    return float4(float3(.046,.052,.072)*a,a);
}
