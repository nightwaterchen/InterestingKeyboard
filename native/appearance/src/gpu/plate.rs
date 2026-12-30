//! Cached projection compositor for the editor. The plate is the only surface
//! read back during a zoom. A cap's mip chain is generated once per image.
use super::*;

const VS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plate-vertex"));
const PS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plate-pixel"));
const BATCH: usize = MAX_CAPS;
type KeyParams = [[f32; 4]; 2];

pub struct Image(ID3D11ShaderResourceView);

pub struct Key<'a> {
    pub image: Option<&'a Image>,
    pub rect: [f32; 4],
    pub pressure: f32,
    pub transmission: f32,
    pub highlight: f32,
    pub opacity: f32,
}

pub struct Plate {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    layout: ID3D11InputLayout,
    ids: Option<ID3D11Buffer>,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    blend: ID3D11BlendState,
    sampler: ID3D11SamplerState,
    params: ID3D11Buffer,
    background: ID3D11Texture2D,
    output: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    size: [u32; 2],
}

impl Plate {
    pub fn new(size: [u32; 2], backdrop: &[u32], pitch: u32) -> Result<Self> {
        let [w, h] = size;
        assert!(w > 0 && h > 0 && pitch >= w);
        assert!(backdrop.len() >= (h - 1) as usize * pitch as usize + w as usize);
        let (device, ctx, blend, ids) = STUDIO.with_borrow_mut(|studio| {
            let studio = studio
                .get_or_insert_with(Studio::new)
                .as_ref()
                .map_err(|e| e.clone())?;
            Ok::<_, windows::core::Error>((
                studio.device.clone(),
                studio.gpu.context.clone(),
                studio.gpu.blend.clone(),
                studio.gpu.instance_ids.clone(),
            ))
        })?;
        let background = texture(
            &device,
            size,
            FORMAT,
            D3D11_USAGE_IMMUTABLE,
            D3D11_BIND_SHADER_RESOURCE.0 as u32,
            1,
            Some(&D3D11_SUBRESOURCE_DATA {
                pSysMem: backdrop.as_ptr().cast(),
                SysMemPitch: pitch * 4,
                ..Default::default()
            }),
        )?;
        let output = texture(
            &device,
            size,
            FORMAT,
            D3D11_USAGE_DEFAULT,
            D3D11_BIND_RENDER_TARGET.0 as u32,
            1,
            None,
        )?;
        let staging = texture(
            &device,
            size,
            FORMAT,
            D3D11_USAGE_STAGING,
            0,
            1,
            None,
        )?;
        let (mut params, mut target, mut sampler, mut vs, mut ps) = (None, None, None, None, None);
        let mut layout = None;
        unsafe {
            device.CreateInputLayout(
                &[D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("CAPINDEX"),
                    Format: DXGI_FORMAT_R32_UINT,
                    InputSlot: 1,
                    InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                    InstanceDataStepRate: 1,
                    ..Default::default()
                }],
                VS,
                Some(&mut layout),
            )?;
            device.CreateRenderTargetView(&output, None, Some(&mut target))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: (16 + BATCH * size_of::<KeyParams>()) as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut params),
            )?;
            device.CreateVertexShader(VS, None, Some(&mut vs))?;
            device.CreatePixelShader(PS, None, Some(&mut ps))?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: f32::MAX,
                    MipLODBias: -0.28,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
        }
        Ok(Self {
            device,
            ctx,
            ids,
            layout: layout.unwrap(),
            vs: vs.unwrap(),
            ps: ps.unwrap(),
            blend,
            sampler: sampler.unwrap(),
            params: params.unwrap(),
            background,
            output,
            target: target.unwrap(),
            staging,
            size,
        })
    }

    pub fn image(&self, size: [u32; 2], pixels: &[u32]) -> Result<Image> {
        let [w, h] = size;
        assert_eq!(pixels.len(), w as usize * h as usize);
        let bytes = unsafe {
            std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), size_of_val(pixels))
        };
        mip_texture(&self.device, &self.ctx, size, FORMAT, bytes).map(Image)
    }

    pub fn draw(
        &self,
        keys: &[Key<'_>],
        switch: &Image,
        edge: f32,
        frame: &mut [u32],
        pitch: u32,
    ) -> Result<()> {
        let [w, h] = self.size;
        assert!(pitch >= w && frame.len() >= (h - 1) as usize * pitch as usize + w as usize);
        let ctx = &self.ctx;
        let edge_shadow = Key {
            image: None,
            rect: [0., 0., w as f32, h as f32],
            pressure: 0.,
            transmission: -2.,
            highlight: 0.,
            opacity: 1.,
        };
        unsafe {
            ctx.CopyResource(&self.output, &self.background);
            ctx.OMSetRenderTargets(
                Some(&[Some(self.target.clone())]),
                None::<&ID3D11DepthStencilView>,
            );
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: w as f32,
                Height: h as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            ctx.RSSetState(None::<&ID3D11RasterizerState>);
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetVertexBuffers(1, 1, Some(&self.ids), Some(&4), Some(&0));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.OMSetBlendState(&self.blend, None, u32::MAX);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.params.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.PSSetShaderResources(1, Some(&[Some(switch.0.clone())]));
            let lip = keys
                .iter()
                .any(|k| k.pressure > 0.)
                .then_some(std::slice::from_ref(&edge_shadow));
            for batch in keys.chunks(BATCH).chain(lip) {
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(
                    &self.params,
                    0,
                    D3D11_MAP_WRITE_DISCARD,
                    0,
                    Some(&mut mapped),
                )?;
                let base = mapped.pData.cast::<[f32; 4]>();
                base.write([w as f32, h as f32, edge, 0.]);
                for (i, k) in batch.iter().enumerate() {
                    base.add(1 + i * 2).write(k.rect);
                    base.add(2 + i * 2)
                        .write([k.pressure, k.transmission, k.highlight, k.opacity]);
                }
                ctx.Unmap(&self.params, 0);
                for (i, k) in batch.iter().enumerate() {
                    ctx.PSSetShaderResources(0, Some(&[k.image.map(|im| im.0.clone())]));
                    ctx.DrawInstanced(6, 1, 0, i as u32);
                }
            }
            ctx.PSSetShaderResources(0, Some(&[None, None]));
            ctx.OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
            ctx.CopyResource(&self.staging, &self.output);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for (y, row) in frame
                .chunks_mut(pitch as usize)
                .take(h as usize)
                .enumerate()
            {
                let src = mapped.pData.cast::<u8>().add(mapped.RowPitch as usize * y);
                row[..w as usize]
                    .copy_from_slice(std::slice::from_raw_parts(src.cast::<u32>(), w as usize));
            }
            ctx.Unmap(&self.staging, 0);
        }
        Ok(())
    }
}
