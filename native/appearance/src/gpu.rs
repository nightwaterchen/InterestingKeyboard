pub use crate::cap_mesh::{Mesh, Vertex};
use crate::surface;
use keycap_spec::{BaseMaterial, KeycapStyle, SpecialKind};
use windows::{
    Win32::{
        Foundation::{HMODULE, S_OK},
        Graphics::{
            Direct3D::{
                D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN,
                D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            },
            Direct3D11::*,
            Dxgi::{
                Common::*, CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter,
                IDXGIFactory1, IDXGISwapChain1,
            },
        },
    },
    core::{Interface, Result, s},
};

pub mod plate;

pub const FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
pub const MAX_CAPS: usize = 80; // Matches the Caps constant buffer in desktop_cap.hlsl.
const VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vertex"));
const PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pixel"));

const CONTACT_VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/contact_vs"));
const CONTACT_PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/contact_ps"));
pub type CapConstants = [[f32; 4]; 10];

#[derive(Clone, Copy)]
pub struct Finish {
    pub flat: bool,
    pub tint: [f32; 4],
    pub material: [f32; 4],
    pub optics: [f32; 4],
}

fn layered_wool(style: &KeycapStyle<'_>) -> bool {
    style.material.base() == BaseMaterial::Special(SpecialKind::Yarn)
        && !style.crystal
        && (style.source()["spray"]["rgba"].is_string()
            || style.source()["surface_finish"]["image_path"].is_string()
            || style.stamps.iter().any(|s| s.is_pattern))
}

impl Finish {
    pub fn new(style: &KeycapStyle<'_>) -> Self {
        let flat = surface::is_flat(style);
        let mut tint = surface::body_color(style);
        let fog = style.fog_amount.clamp(0., 1.);
        // Material number, perceptual roughness, metalness and fabric sheen.
        let (kind, roughness, metal, sheen) = match style.material.base() {
            _ if style.crystal => {
                let a = tint[3] * style.body_alpha.clamp(0., 1.);
                tint = crate::mix(
                    style.body_tint,
                    tint,
                    style.tint_strength.clamp(0., 1.).sqrt(),
                );
                tint[3] = a;
                (1., 0.105 + 0.32 * fog, 0., 0.)
            }
            BaseMaterial::Frosted => {
                tint[3] *= 0.68;
                (2., 0.68, 0., 0.)
            }
            BaseMaterial::Metal => (3., 0.28, 0.96, 0.),
            BaseMaterial::Ceramic => (4., 0.31, 0., 0.),
            BaseMaterial::Wood => (5., 0.52, 0., 0.),
            BaseMaterial::Special(SpecialKind::Jelly) => {
                tint[3] *= 0.62;
                (6., 0.16, 0., 0.)
            }
            BaseMaterial::Special(SpecialKind::Yarn) => (7., 0.91, 0., 0.60),
            BaseMaterial::Special(SpecialKind::Lace) => (8., 0.75, 0., 0.46),
            _ => (0., 0.47, 0., 0.),
        };
        Self {
            flat,
            tint,
            material: [
                kind,
                if kind == 7. {
                    f32::from(layered_wool(style))
                } else {
                    style.edge_alpha.clamp(0., 1.)
                },
                style.highlight_amount.clamp(0., 1.),
                if flat { 0.422 } else { 0.343 },
            ],
            optics: [roughness, metal, sheen, fog],
        }
    }
}

pub struct Silhouette {
    pub bounds: [f32; 4],
    pub foot_x: f32,
    pub foot_half_width: f32,
    pub reach: f32,
}

/// Distances to the four visible extremes in screen space. The active
/// collision projections use the same skirt, shoulder and bulge as the GPU.
pub fn silhouette(
    finish: Finish,
    [w, h]: [f32; 2],
    rows: [[f32; 3]; 3],
    [sx, sy, s, c]: [f32; 4],
    [twist, bend]: [f32; 2],
    [nx, ny]: [f32; 2],
) -> Silhouette {
    // Stretch coefficients belong to the mold, including for a long jelly cap.
    // The only per-frame work is its current dimensions and orientation.
    static PROFILES: std::sync::LazyLock<[Vec<[f32; 5]>; 4]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let flat = i % 2 != 0;
            let shoulder = if flat { 0.422 } else { 0.343 };
            Mesh::hull(flat)
                .into_iter()
                .map(|[x, y, z]| {
                    let sx = 0.5 * (x / shoulder).clamp(-1., 1.);
                    let sy = 0.5 * (y / shoulder).clamp(-1., 1.);
                    if i >= 2 {
                        let t = ((z - 0.09) / 0.10).clamp(0., 1.);
                        let swell = 1. + 0.060 * (1. - (z / 0.24).powi(2));
                        let z = z + t * t * (3. - 2. * t) * (0.04 - 0.36 * x * x - 0.20 * y * y);
                        [x * swell, y * swell, z, sx, sy]
                    } else {
                        [x, y, z, sx, sy]
                    }
                })
                .collect()
        })
    });
    let index = usize::from(finish.flat) + 2 * usize::from(finish.material[0] == 6.);
    let profile = &PROFILES[index];
    let unit = w.min(h);
    let fold = match finish.material[0] as u32 {
        7 => 0.14,
        8 => 0.18,
        _ => 0.,
    } * (sy - 1.).powi(2)
        * unit;
    let mut bounds = [0_f32; 4];
    let mut reach = 0_f32;
    // Two shallow supporting planes measure the width of the contact patch.
    // This keeps its center continuous when two corners touch at once.
    const SLOPE: f32 = 0.12;
    let (mut l, mut r) = (0_f32, 0_f32);
    for &[x, y, z, ex, ey] in profile {
        let z = z + twist * x * y + bend * (x * x - 0.55 * y * y);
        let (x, y, z) = (
            x * unit + ex * (w - unit),
            y * unit + ey * (h - unit),
            z * unit,
        );
        let project = |row: [f32; 3]| row[0] * x + row[1] * y + row[2] * z;
        let (mut u, mut v) = (project(rows[0]), project(rows[1]));
        if sx != 1. || sy != 1. {
            let (a, b) = (c * u - s * v, s * u + c * v);
            let bulge = |scale: f32, t: f32| {
                scale + (scale - 1.).max(0.) * (0.19 - 0.61 * t.abs().min(1.).powi(2))
            };
            let (x, y) = (a * bulge(sx, 2. * b / h), b * bulge(sy, 2. * a / w));
            let y = y + fold * ((a / w.max(h)).powi(2) - 0.10);
            (u, v) = (c * x + s * y, c * y - s * x);
        }
        bounds[0] = bounds[0].max(-u);
        bounds[1] = bounds[1].max(u);
        bounds[2] = bounds[2].max(v);
        bounds[3] = bounds[3].max(-v);
        // The mesh projects upwards in v, while desktop Y grows down.
        reach = reach.max(ny * v - nx * u);
        l = l.max(-v - SLOPE * u);
        r = r.max(-v + SLOPE * u);
    }
    Silhouette {
        bounds,
        reach,
        foot_x: (r - l) / (2. * SLOPE),
        foot_half_width: ((l + r - 2. * bounds[3]) / (2. * SLOPE)).max(0.),
    }
}

pub fn device() -> Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        // Same opt-in hardware selector as crystal_bench. Never change system GPU preferences.
        let adapter = if let Ok(id) = std::env::var("KEYCAP_BENCH_GPU") {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut index = 0;
            loop {
                let candidate = factory.EnumAdapters1(index).map_err(|e| {
                    windows::core::Error::new(e.code(), format!("未找到指定的硬件显卡 {id}"))
                })?;
                let desc = candidate.GetDesc1()?;
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0
                    && id.eq_ignore_ascii_case(&format!(
                        "{:04x}:{:04x}",
                        desc.VendorId, desc.DeviceId
                    ))
                {
                    break Some(candidate.cast::<IDXGIAdapter>()?);
                }
                index += 1;
            }
        } else {
            None
        };
        D3D11CreateDevice(
            adapter.as_ref(),
            if adapter.is_some() {
                D3D_DRIVER_TYPE_UNKNOWN
            } else {
                D3D_DRIVER_TYPE_HARDWARE
            },
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.unwrap())
}

pub struct FaceTexture {
    ink: ID3D11ShaderResourceView,
    coat: Option<ID3D11ShaderResourceView>,
    finish: Option<ID3D11ShaderResourceView>,
    finish_kind: u8,
    variation: f32,
}

pub struct DrawCap<'a> {
    pub constants: CapConstants,
    pub face: &'a FaceTexture,
    pub flat: bool,
}

pub struct Target {
    pub color: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
    pub size: [u32; 2],
}

impl Target {
    pub fn swap(device: &ID3D11Device, chain: &IDXGISwapChain1, size: [u32; 2]) -> Result<Self> {
        let texture = unsafe { chain.GetBuffer(0)? };
        Self::new(device, &texture, size)
    }

    pub fn new(device: &ID3D11Device, color: &ID3D11Texture2D, size: [u32; 2]) -> Result<Self> {
        unsafe {
            let mut view = None;
            device.CreateRenderTargetView(color, None, Some(&mut view))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            color.GetDesc(&mut desc);
            desc.Format = DXGI_FORMAT_D24_UNORM_S8_UINT;
            desc.MipLevels = 1;
            desc.BindFlags = D3D11_BIND_DEPTH_STENCIL.0 as u32;
            desc.MiscFlags = 0;
            let mut depth = None;
            device.CreateTexture2D(&desc, None, Some(&mut depth))?;
            let depth = depth.unwrap();
            let mut depth_view = None;
            device.CreateDepthStencilView(&depth, None, Some(&mut depth_view))?;
            Ok(Self {
                color: view.unwrap(),
                depth: depth_view.unwrap(),
                size,
            })
        }
    }
}

pub struct Geometry {
    vertices: Option<ID3D11Buffer>,
    indices: ID3D11Buffer,
    pub count: u32,
    exterior_start: u32,
}

impl Geometry {
    pub fn bind(&self, ctx: &ID3D11DeviceContext) {
        let stride = size_of::<Vertex>() as u32;
        unsafe {
            ctx.IASetVertexBuffers(0, 1, Some(&self.vertices), Some(&stride), Some(&0));
            ctx.IASetIndexBuffer(&self.indices, DXGI_FORMAT_R16_UINT, 0);
        }
    }

    pub fn new(device: &ID3D11Device, mesh: Mesh) -> Result<Self> {
        let buffer = |data, width, bind: D3D11_BIND_FLAG| -> Result<Option<ID3D11Buffer>> {
            let mut buffer = None;
            unsafe {
                device.CreateBuffer(
                    &D3D11_BUFFER_DESC {
                        ByteWidth: width,
                        Usage: D3D11_USAGE_IMMUTABLE,
                        BindFlags: bind.0 as u32,
                        ..Default::default()
                    },
                    Some(&D3D11_SUBRESOURCE_DATA {
                        pSysMem: data,
                        ..Default::default()
                    }),
                    Some(&mut buffer),
                )?;
            }
            Ok(buffer)
        };
        let count = mesh.indices.len() as u32;
        Ok(Self {
            vertices: buffer(
                mesh.vertices.as_ptr().cast(),
                (mesh.vertices.len() * size_of::<Vertex>()) as u32,
                D3D11_BIND_VERTEX_BUFFER,
            )?,
            indices: buffer(
                mesh.indices.as_ptr().cast(),
                count * size_of::<u16>() as u32,
                D3D11_BIND_INDEX_BUFFER,
            )?
            .unwrap(),
            count,
            exterior_start: mesh.exterior_start,
        })
    }
}

pub struct Gpu {
    pub context: ID3D11DeviceContext,
    meshes: [Geometry; 2],
    knits: [Option<Geometry>; 2],
    wool: Option<(ID3D11ShaderResourceView, ID3D11SamplerState)>,
    instance_ids: Option<ID3D11Buffer>,
    constants: ID3D11Buffer,
    layout: ID3D11InputLayout,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    sampler: ID3D11SamplerState,
    noise: ID3D11ShaderResourceView,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    textile_vs: ID3D11VertexShader,
    contact_vs: ID3D11VertexShader,
    contact_ps: ID3D11PixelShader,
    timers: [Timer; 4],
    sequence: u64,
    pub elapsed_ms: Option<f64>,
}

impl Gpu {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        unsafe {
            let context = device.GetImmediateContext()?;
            let mut vertex = None;
            let mut pixel = None;
            device.CreateVertexShader(VS, None, Some(&mut vertex))?;
            device.CreatePixelShader(PS, None, Some(&mut pixel))?;
            let mut textile_vs = None;
            device.CreateVertexShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/textile_vs")),
                None,
                Some(&mut textile_vs),
            )?;
            let mut contact_vs = None;
            let mut contact_ps = None;
            device.CreateVertexShader(CONTACT_VS, None, Some(&mut contact_vs))?;
            device.CreatePixelShader(CONTACT_PS, None, Some(&mut contact_ps))?;
            let mut layout = None;
            let elem = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
                SemanticName: name,
                Format: format,
                AlignedByteOffset: offset,
                ..Default::default()
            };
            device.CreateInputLayout(
                &[
                    elem(s!("POSITION"), DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
                    elem(s!("NORMAL"), DXGI_FORMAT_R32G32B32_FLOAT, 16),
                    D3D11_INPUT_ELEMENT_DESC {
                        InputSlot: 1,
                        InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                        InstanceDataStepRate: 1,
                        ..elem(s!("CAPINDEX"), DXGI_FORMAT_R32_UINT, 0)
                    },
                ],
                VS,
                Some(&mut layout),
            )?;
            let ids: [u32; MAX_CAPS] = std::array::from_fn(|i| i as u32);
            let mut instance_ids = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of_val(&ids) as u32,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                    Usage: D3D11_USAGE_IMMUTABLE,
                    ..Default::default()
                },
                Some(&D3D11_SUBRESOURCE_DATA {
                    pSysMem: ids.as_ptr().cast(),
                    ..Default::default()
                }),
                Some(&mut instance_ids),
            )?;
            let mut constants = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: (MAX_CAPS * size_of::<CapConstants>()) as u32,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            let mut raster = None;
            device.CreateRasterizerState(
                &D3D11_RASTERIZER_DESC {
                    FillMode: D3D11_FILL_SOLID,
                    CullMode: D3D11_CULL_BACK,
                    FrontCounterClockwise: true.into(),
                    DepthClipEnable: true.into(),
                    MultisampleEnable: true.into(),
                    ..Default::default()
                },
                Some(&mut raster),
            )?;
            let mut blend_desc = D3D11_BLEND_DESC::default();
            blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&blend_desc, Some(&mut blend))?;
            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    MipLODBias: -0.43,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            Ok(Self {
                context,
                knits: [None, None],
                wool: None,
                meshes: [
                    Geometry::new(device, Mesh::cap(false))?,
                    Geometry::new(device, Mesh::cap(true))?,
                ],
                instance_ids,
                constants: constants.unwrap(),
                layout: layout.unwrap(),
                blend: blend.unwrap(),
                raster: raster.unwrap(),
                sampler: sampler.unwrap(),
                noise: noise_table(device)?,
                vertex: vertex.unwrap(),
                pixel: pixel.unwrap(),
                textile_vs: textile_vs.unwrap(),
                contact_vs: contact_vs.unwrap(),
                contact_ps: contact_ps.unwrap(),
                timers: [
                    Timer::new(device)?,
                    Timer::new(device)?,
                    Timer::new(device)?,
                    Timer::new(device)?,
                ],
                sequence: 0,
                elapsed_ms: None,
            })
        }
    }

    pub fn draw(&mut self, target: &Target, caps: &[DrawCap<'_>], sample: bool) -> Result<()> {
        self.draw_scene(target, caps, sample, None)
    }

    /// A companion mesh may use the same target and depth without disturbing the
    /// timestamp sequence of the desktop animation.
    pub fn draw_scene(
        &mut self,
        target: &Target,
        caps: &[DrawCap<'_>],
        sample: bool,
        extra: Option<&dyn Fn(&ID3D11DeviceContext)>,
    ) -> Result<()> {
        assert!(caps.len() <= MAX_CAPS);
        unsafe {
            let ctx = &self.context;
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            if !caps.is_empty() {
                ctx.Map(
                    &self.constants,
                    0,
                    D3D11_MAP_WRITE_DISCARD,
                    0,
                    Some(&mut mapped),
                )?;
                for (i, cap) in caps.iter().enumerate() {
                    let mut constants = cap.constants;
                    // Fractional grain seed, bit 0 for spray, upper bits for the finish.
                    constants[2][3] = cap.face.variation
                        + if cap.face.coat.is_some() { 1. } else { 0. }
                        + f32::from(cap.face.finish_kind * 2);
                    mapped.pData.cast::<CapConstants>().add(i).write(constants);
                }
                ctx.Unmap(&self.constants, 0);
            }
            if extra.is_none() {
                self.elapsed_ms = None;
                self.sequence += 1;
                if let Some(query) = self
                    .timers
                    .iter_mut()
                    .filter(|timer| timer.pending.is_some_and(|id| id + 2 <= self.sequence))
                    .min_by_key(|timer| timer.pending)
                {
                    self.elapsed_ms = query.poll(ctx)?;
                }
            }
            let sampling =
                sample && !caps.is_empty() && (caps.len() > 40 || self.sequence % 4 == 0);
            let timer = self
                .timers
                .iter_mut()
                .find(|timer| sampling && timer.pending.is_none());
            let timed = timer.map(|timer| {
                timer.pending = Some(self.sequence);
                ctx.Begin(&timer.clock);
                ctx.End(&timer.start);
                timer
            });
            ctx.OMSetRenderTargets(Some(&[Some(target.color.clone())]), &target.depth);
            ctx.ClearRenderTargetView(&target.color, &[0.; 4]);
            ctx.ClearDepthStencilView(&target.depth, D3D11_CLEAR_DEPTH.0 as u32, 1.0, 0);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: target.size[0] as f32,
                Height: target.size[1] as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            ctx.RSSetState(&self.raster);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetConstantBuffers(0, Some(std::slice::from_ref(&Some(self.constants.clone()))));
            if caps.iter().any(|cap| cap.constants[8][3] > 0.) {
                ctx.IASetInputLayout(None);
                ctx.VSSetShader(&self.contact_vs, None);
                ctx.PSSetShader(&self.contact_ps, None);
                ctx.DrawInstanced(6, caps.len() as u32, 0, 0);
            }
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetVertexBuffers(1, 1, Some(&self.instance_ids), Some(&4), Some(&0));
            if let Some(draw_mesh) = extra {
                draw_mesh(ctx);
                ctx.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            }
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShader(&self.pixel, None);
            ctx.PSSetSamplers(0, Some(std::slice::from_ref(&Some(self.sampler.clone()))));
            ctx.PSSetShaderResources(2, Some(&[Some(self.noise.clone())]));
            let mut previous = None;
            let mut textile = false;
            let mut wool_bound = false;
            // Opaque caps write the nearest depth first. Transparent caps and
            // fading bodies still compose in the original back-to-front order.
            let solid = |c: &DrawCap<'_>| {
                c.constants[3][3] >= 1.
                    && c.constants[5][3] >= 1.
                    && !matches!(c.constants[4][0] as u32, 1 | 2 | 6 | 8)
            };
            let visible = caps
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, c)| solid(c))
                .chain(caps.iter().enumerate().filter(|(_, c)| !solid(c)));
            for (i, cap) in visible {
                let shape = usize::from(cap.flat);
                let use_textile = matches!(cap.constants[4][0] as u32, 7 | 8);
                if use_textile != textile {
                    ctx.VSSetShader(
                        if use_textile {
                            &self.textile_vs
                        } else {
                            &self.vertex
                        },
                        None,
                    );
                    textile = use_textile;
                }
                let knit = cap.constants[4][0] == 7.;
                let mesh = if knit {
                    // Create the common undyed swatch once per device. No wool
                    // textures or extra draws for scenes without yarn caps.
                    if !wool_bound {
                        if self.wool.is_none() {
                            self.wool = Some(wool_tile(ctx)?);
                        }
                        let (tile, wrap) = self.wool.as_ref().unwrap();
                        let view = [Some(tile.clone())];
                        let sampler = [Some(wrap.clone())];
                        ctx.VSSetShaderResources(3, Some(&view));
                        ctx.PSSetShaderResources(3, Some(&view));
                        ctx.VSSetSamplers(1, Some(&sampler));
                        ctx.PSSetSamplers(1, Some(&sampler));
                        wool_bound = true;
                    }
                    if self.knits[shape].is_none() {
                        self.knits[shape] =
                            Some(Geometry::new(&ctx.GetDevice()?, Mesh::knit(cap.flat))?);
                    }
                    self.knits[shape].as_ref().unwrap()
                } else {
                    &self.meshes[shape]
                };
                if previous != Some((shape, knit)) {
                    mesh.bind(ctx);
                    previous = Some((shape, knit));
                }
                ctx.PSSetShaderResources(
                    0,
                    Some(&[Some(cap.face.ink.clone()), cap.face.coat.clone()]),
                );
                if cap.face.finish.is_some() {
                    ctx.PSSetShaderResources(4, Some(std::slice::from_ref(&cap.face.finish)));
                }
                // The closed, opaque shell hides the entire socket when facing us.
                let start = if solid(cap) && cap.constants[2][2] > 0.0 {
                    mesh.exterior_start
                } else {
                    0
                };
                ctx.DrawIndexedInstanced(mesh.count - start, 1, start, 0, i as u32);
            }
            if wool_bound {
                ctx.VSSetShaderResources(3, Some(&[None]));
                ctx.PSSetShaderResources(3, Some(&[None]));
            }
            ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            ctx.PSSetShaderResources(4, Some(&[None]));
            ctx.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
            if let Some(timer) = timed {
                ctx.End(&timer.end);
                ctx.End(&timer.clock);
            }
            Ok(())
        }
    }
}

fn wool_tile(ctx: &ID3D11DeviceContext) -> Result<(ID3D11ShaderResourceView, ID3D11SamplerState)> {
    unsafe {
        let device = ctx.GetDevice()?;
        let tile = mip_texture(
            &device,
            ctx,
            [384, 384],
            DXGI_FORMAT_R8G8B8A8_UNORM,
            include_bytes!(concat!(env!("OUT_DIR"), "/knit.rgba")),
        )?;
        let mut wrap = None;
        device.CreateSamplerState(
            &D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_WRAP,
                AddressV: D3D11_TEXTURE_ADDRESS_WRAP,
                AddressW: D3D11_TEXTURE_ADDRESS_WRAP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MipLODBias: -0.30,
                MaxLOD: f32::MAX,
                ..Default::default()
            },
            Some(&mut wrap),
        )?;
        Ok((tile, wrap.unwrap()))
    }
}

/// Prepare the existing face texture on the ink worker. On painted wool
/// RGB stores the dyed ground and lettering, alpha isolates the lettering.
/// No second texture or re-rasterization is needed during flight.
pub fn ink_pixels(
    style: &KeycapStyle<'_>,
    label: &str,
    size: [u32; 2],
    dir: &std::path::Path,
) -> Vec<u8> {
    if !layered_wool(style) {
        return crate::render_ink(style, label, size, dir);
    }
    let [w, h] = size;
    assert!(w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 16_777_216);
    let mut base = crate::face::Canvas::ink(style, w, h);
    base.apply_spray(style);
    base.apply_patterns(style, dir, None);
    let mut letters = crate::face::Canvas::ink(style, w, h);
    crate::legend::draw(&mut letters, style, label, dir);
    base.wool_dye(letters, surface::body_color(style))
}

fn premultiply(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for c in &mut pixel[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
    }
}

pub fn face_texture(
    device: &ID3D11Device,
    size: [u32; 2],
    rgba: &mut [u8],
    style: &KeycapStyle<'_>,
    legend: &str,
    dir: &std::path::Path,
) -> Result<FaceTexture> {
    assert_eq!(rgba.len(), size[0] as usize * size[1] as usize * 4);
    if !layered_wool(style) {
        premultiply(rgba);
    }
    let ctx = unsafe { device.GetImmediateContext()? };
    let ink = mip_texture(device, &ctx, size, DXGI_FORMAT_R8G8B8A8_UNORM, rgba)?;
    let spec = &style.source()["surface_finish"];
    let mut finish_kind = 0;
    let finish = if let Some(image) = crate::assets::finish(dir, spec) {
        finish_kind = match spec["effect"].as_str() {
            _ if spec["image_path"].is_string() => 1, // legacy baked PNG
            Some("metal_blue") => 2,
            Some("metal_anodized") => 3,
            Some("metal_hammer") => 4,
            Some("wood_carve") => 5,
            Some("electro_etch") => 6,
            _ => 1,
        };
        let mut pixels = image.as_raw().clone();
        if finish_kind >= 4 {
            crate::finish::pack_relief(&image, &mut pixels);
        } else if finish_kind == 1 {
            premultiply(&mut pixels);
        }
        Some(mip_texture(
            device, &ctx, [image.width(), image.height()], DXGI_FORMAT_R8G8B8A8_UNORM, &pixels,
        )?)
    } else {
        None
    };
    let mut coat = None;
    if let Some(([w, h], bytes)) = crate::face::spray_pixels(&style.source()["spray"], "finish", 2)
    {
        let tex = texture(
            device,
            [w, h],
            DXGI_FORMAT_R8G8_UNORM,
            D3D11_USAGE_IMMUTABLE,
            D3D11_BIND_SHADER_RESOURCE.0 as u32,
            1,
            Some(&D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr().cast(),
                SysMemPitch: w * 2,
                ..Default::default()
            }),
        )?;
        unsafe { device.CreateShaderResourceView(&tex, None, Some(&mut coat))? };
    }
    // Offset natural grain without reshuffling it when the user zooms or edits.
    let seed = legend
        .bytes()
        .fold(17_u32, |s, b| s.wrapping_mul(16777619) ^ u32::from(b));
    let variation = (seed.wrapping_mul(2654435769) >> 16) as f32 / 65536.;
    Ok(FaceTexture {
        ink,
        coat,
        finish,
        finish_kind,
        variation,
    })
}

/// Immutable 64 KiB lattice for coherent material noise. The last row and
/// column wrap, so all octaves can use the existing bilinear clamp sampler.
fn noise_table(device: &ID3D11Device) -> Result<ID3D11ShaderResourceView> {
    let mut field = Vec::<u8>::with_capacity(257 * 257);
    let wrap = |v: i32| (v % 256 - 128) as f32;
    let frac = |v: f32| v - v.floor();
    for row in 0..257 {
        for col in 0..257 {
            let x = frac(wrap(col) * 0.1031);
            let y = frac(wrap(row) * 0.1030);
            let z = frac(wrap(col) * 0.0973);
            let d = x * (y + 33.33) + y * (z + 33.33) + z * (x + 33.33);
            let v = frac((x + d + y + d) * (z + d));
            field.push((v * 255.).round() as u8);
        }
    }
    let tex = texture(
        device,
        [257, 257],
        DXGI_FORMAT_R8_UNORM,
        D3D11_USAGE_IMMUTABLE,
        D3D11_BIND_SHADER_RESOURCE.0 as u32,
        1,
        Some(&D3D11_SUBRESOURCE_DATA {
            pSysMem: field.as_ptr().cast(),
            SysMemPitch: 257,
            ..Default::default()
        }),
    )?;
    let mut srv = None;
    unsafe {
        device.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
    }
    Ok(srv.unwrap())
}

fn mip_texture(
    device: &ID3D11Device,
    ctx: &ID3D11DeviceContext,
    [w, h]: [u32; 2],
    format: DXGI_FORMAT,
    pixels: &[u8],
) -> Result<ID3D11ShaderResourceView> {
    assert_eq!(pixels.len(), w as usize * h as usize * 4);
    let (mut tex, mut view) = (None, None);
    unsafe {
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 0,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET).0 as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..Default::default()
            },
            None,
            Some(&mut tex),
        )?;
        let tex = tex.unwrap();
        ctx.UpdateSubresource(&tex, 0, None, pixels.as_ptr().cast(), w * 4, 0);
        device.CreateShaderResourceView(&tex, None, Some(&mut view))?;
        let view = view.unwrap();
        ctx.GenerateMips(&view);
        Ok(view)
    }
}

pub fn texture(
    device: &ID3D11Device,
    size: [u32; 2],
    format: DXGI_FORMAT,
    usage: D3D11_USAGE,
    bind: u32,
    samples: u32,
    data: Option<&D3D11_SUBRESOURCE_DATA>,
) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    unsafe {
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: size[0],
                Height: size[1],
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: samples,
                    Quality: 0,
                },
                Usage: usage,
                BindFlags: bind,
                CPUAccessFlags: if usage == D3D11_USAGE_STAGING {
                    D3D11_CPU_ACCESS_READ.0 as u32
                } else {
                    0
                },
                ..Default::default()
            },
            data.map(std::ptr::from_ref),
            Some(&mut texture),
        )?;
    }
    Ok(texture.unwrap())
}

struct Timer {
    clock: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
    pending: Option<u64>,
}

impl Timer {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let query = |kind| -> Result<ID3D11Query> {
            let mut query = None;
            unsafe {
                device.CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: kind,
                        MiscFlags: 0,
                    },
                    Some(&mut query),
                )?;
            }
            Ok(query.unwrap())
        };
        Ok(Self {
            clock: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: query(D3D11_QUERY_TIMESTAMP)?,
            end: query(D3D11_QUERY_TIMESTAMP)?,
            pending: None,
        })
    }

    fn poll(&mut self, ctx: &ID3D11DeviceContext) -> Result<Option<f64>> {
        fn read<T: Default>(ctx: &ID3D11DeviceContext, query: &ID3D11Query) -> Result<Option<T>> {
            let mut value = T::default();
            let hr = unsafe {
                (ctx.vtable().GetData)(
                    ctx.as_raw(),
                    query.as_raw(),
                    (&raw mut value).cast(),
                    size_of::<T>() as u32,
                    D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
                )
            };
            hr.ok()?;
            Ok((hr == S_OK).then_some(value))
        }
        let Some(clock) = read::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(ctx, &self.clock)? else {
            return Ok(None);
        };
        let (Some(start), Some(end)) =
            (read::<u64>(ctx, &self.start)?, read::<u64>(ctx, &self.end)?)
        else {
            return Ok(None);
        };
        self.pending = None;
        if clock.Disjoint.as_bool() || clock.Frequency == 0 {
            return Ok(None);
        }
        Ok(end
            .checked_sub(start)
            .map(|ticks| ticks as f64 * 1000.0 / clock.Frequency as f64))
    }
}

pub fn capture(device: &ID3D11Device, size: [u32; 2], caps: &[DrawCap<'_>]) -> Result<Vec<u8>> {
    let mut gpu = Gpu::new(device)?;
    Readback::new(device, size)?.capture(&mut gpu, caps)
}

pub struct Readback {
    color: ID3D11Texture2D,
    downsample: Option<ID3D11ShaderResourceView>,
    size: [u32; 2],
    copy: ID3D11Texture2D,
    target: Target,
}

impl Readback {
    pub fn new(device: &ID3D11Device, size: [u32; 2]) -> Result<Self> {
        Self::build(device, size, false)
    }

    fn build(device: &ID3D11Device, size: [u32; 2], antialias: bool) -> Result<Self> {
        // Shade a 2x2 grid per texel on the small cached views only. Averaging
        // a premultiplied mip keeps ink, relief and the transparent rim smooth.
        // The desktop swap chain and GPU-to-CPU transfer stay at native size.
        let supersample = antialias
            && size[0].max(size[1]) <= 8192
            && u64::from(size[0]) * u64::from(size[1]) <= 1_048_576;
        let mut downsample = None;
        let render_size = if supersample {
            size.map(|v| 2 * v)
        } else {
            size
        };
        let color = if supersample {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: render_size[0],
                Height: render_size[1],
                MipLevels: 2,
                ArraySize: 1,
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
                ..Default::default()
            };
            unsafe {
                let mut output = None;
                device.CreateTexture2D(&desc, None, Some(&mut output))?;
                let tex = output.unwrap();
                device.CreateShaderResourceView(&tex, None, Some(&mut downsample))?;
                tex
            }
        } else {
            texture(
                device,
                size,
                FORMAT,
                D3D11_USAGE_DEFAULT,
                D3D11_BIND_RENDER_TARGET.0 as u32,
                1,
                None,
            )?
        };
        let copy = texture(device, size, FORMAT, D3D11_USAGE_STAGING, 0, 1, None)?;
        let target = Target::new(device, &color, render_size)?;
        Ok(Self {
            color,
            downsample,
            size,
            copy,
            target,
        })
    }

    pub fn capture(&self, gpu: &mut Gpu, caps: &[DrawCap<'_>]) -> Result<Vec<u8>> {
        let Self {
            color,
            downsample,
            copy,
            target,
            size,
        } = self;
        gpu.draw(target, caps, false)?;
        unsafe {
            if let Some(view) = downsample {
                gpu.context.GenerateMips(view);
                gpu.context
                    .CopySubresourceRegion(copy, 0, 0, 0, 0, color, 1, None);
            } else {
                gpu.context.CopyResource(copy, color);
            }
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.context
                .Map(copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let stride = size[0] as usize * 4;
            let mut result = Vec::with_capacity(stride * size[1] as usize);
            for y in 0..size[1] as usize {
                result.extend_from_slice(std::slice::from_raw_parts(
                    mapped.pData.cast::<u8>().add(mapped.RowPitch as usize * y),
                    stride,
                ));
            }
            gpu.context.Unmap(copy, 0);
            Ok(result)
        }
    }
}

struct Studio {
    device: ID3D11Device,
    gpu: Gpu,
    buffer: Option<Readback>,
}

impl Studio {
    fn new() -> Result<Self> {
        let device = device()?;
        let gpu = Gpu::new(&device)?;
        Ok(Self {
            device,
            gpu,
            buffer: None,
        })
    }
}

thread_local! {
    static STUDIO: std::cell::RefCell<Option<Result<Studio>>> = const { std::cell::RefCell::new(None) };
}

/// Drop D3D resources on the editor thread before Windows runs TLS destructors
/// under the loader lock. DXGI may raise 0x87a during late device teardown.
pub fn release_studio() {
    STUDIO.take();
}

/// One near-orthographic view for the plate, tray, catalog and tool station.
/// The editor caches this projection. Wheel ticks only composite cached views.
pub fn still(
    style: &KeycapStyle<'_>,
    legend: &str,
    size: [u32; 2],
    dir: &std::path::Path,
) -> Result<Vec<u8>> {
    STUDIO.with_borrow_mut(|studio| {
        let studio = studio
            .get_or_insert_with(Studio::new)
            .as_mut()
            .map_err(|e| e.clone())?;
        if studio.buffer.as_ref().is_none_or(|buf| buf.size != size) {
            studio.buffer = Some(Readback::build(&studio.device, size, true)?);
        }
        let mut ink = ink_pixels(style, legend, size, dir);
        let face = face_texture(&studio.device, size, &mut ink, style, legend, dir)?;
        let finish = Finish::new(style);
        let [w, h] = size.map(|s| s as f32);
        let unit = w.min(h);
        let (sin, cos) = crate::STUDIO_TILT.sin_cos();
        let scale = crate::studio_scale(style);
        let x = scale[0] * unit / w;
        let y = scale[1] * unit / h;
        let cap = DrawCap {
            flat: finish.flat,
            face: &face,
            constants: [
                [x, 0., 0., 0.],
                [
                    0.,
                    cos * y,
                    -sin * y,
                    if finish.flat { 0.015 } else { 0.045 } * y,
                ],
                [0., sin, cos, 0.],
                finish.tint,
                finish.material,
                [w / unit - 1., h / unit - 1., 0.5, 1.0],
                finish.optics,
                [1., 1., 0., 1.],
                [0.; 4],
                [0.; 4],
            ],
        };
        let mut pixels = studio
            .buffer
            .as_ref()
            .unwrap()
            .capture(&mut studio.gpu, &[cap])?;
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            let a = p[3] as u32;
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
        Ok(pixels)
    })
}
