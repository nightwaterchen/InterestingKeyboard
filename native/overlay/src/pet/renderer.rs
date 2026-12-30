//! The small layered HWND accepts premultiplied BGRA and provides pixel-accurate
//! click-through. Reuse both the D3D device and the existing cap GPU pipeline.
use crate::gpu::{DrawCap, FORMAT, Geometry, Gpu, Target, texture};
use crate::{
    pet::{ELEVATION, Head, Pose, View, model},
    sprites::Pixels,
};
use std::collections::VecDeque;
use windows::{
    Win32::Graphics::{
        Direct3D11::*,
        Dxgi::{Common::DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_ERROR_WAS_STILL_DRAWING},
    },
    core::Result,
};

const PET_VERTEX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pet_vertex"));
const PET_PIXEL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pet_pixel"));
const CACHE_PIXELS: usize = 4 * 1024 * 1024 / size_of::<u32>();

struct Surface {
    target: Target,
    color: ID3D11Texture2D,
    resolved: Option<ID3D11Texture2D>,
    readbacks: [ID3D11Texture2D; 2],
}

impl Surface {
    fn new(device: &ID3D11Device, size: [u32; 2], samples: u32) -> Result<Self> {
        let color = texture(
            device,
            size,
            FORMAT,
            D3D11_USAGE_DEFAULT,
            D3D11_BIND_RENDER_TARGET.0 as u32,
            samples,
            None,
        )?;
        let resolved = (samples > 1)
            .then(|| texture(device, size, FORMAT, D3D11_USAGE_DEFAULT, 0, 1, None))
            .transpose()?;
        let target = Target::new(device, &color, size)?;
        let readbacks = [
            texture(device, size, FORMAT, D3D11_USAGE_STAGING, 0, 1, None)?,
            texture(device, size, FORMAT, D3D11_USAGE_STAGING, 0, 1, None)?,
        ];
        Ok(Self {
            target,
            color,
            resolved,
            readbacks,
        })
    }

    fn copy(&self, ctx: &ID3D11DeviceContext, slot: usize) {
        unsafe {
            if let Some(single) = &self.resolved {
                ctx.ResolveSubresource(single, 0, &self.color, 0, FORMAT);
                ctx.CopyResource(&self.readbacks[slot], single);
            } else {
                ctx.CopyResource(&self.readbacks[slot], &self.color);
            }
        }
    }

    fn collect(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        dst: &mut Pixels,
        wait: bool,
    ) -> Result<bool> {
        let [w, h] = self.target.size;
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let flags = if wait {
                0
            } else {
                D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32
            };
            if let Err(error) =
                ctx.Map(&self.readbacks[slot], 0, D3D11_MAP_READ, flags, Some(&mut mapped))
            {
                if error.code() == DXGI_ERROR_WAS_STILL_DRAWING {
                    return Ok(false);
                }
                return Err(error);
            }
            dst.width = w;
            dst.height = h;
            dst.data.resize((w * h) as usize, 0);
            for (y, line) in dst.data.chunks_exact_mut(w as usize).enumerate() {
                let src = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                std::ptr::copy_nonoverlapping(src.cast::<u32>(), line.as_mut_ptr(), line.len());
            }
            ctx.Unmap(&self.readbacks[slot], 0);
        }
        Ok(true)
    }
}

pub(crate) struct PetGpu {
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    model: Geometry,
    bare_count: u32,
    count: u32,
    constants: ID3D11Buffer,
    samples: u32,
    // One small target and a separate long-key target. A space must not inflate
    // the cost of every subsequent idle pose.
    surfaces: [Option<Surface>; 2],
    pending: Option<(View, usize)>,
    next_readback: usize,
    scratch: Pixels,
    scale: f32,
    cache: VecDeque<((Head, Pose), Pixels)>,
    pub draws: u64,
    pub hits: u64,
}

impl PetGpu {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let (mesh, bare_count) = model::build();
        let model = Geometry::new(device, mesh)?;
        let mut vertex = None;
        let mut pixel = None;
        let mut constants = None;
        unsafe {
            device.CreateVertexShader(PET_VERTEX, None, Some(&mut vertex))?;
            device.CreatePixelShader(PET_PIXEL, None, Some(&mut pixel))?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: 128,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
        }
        let samples = [4, 2]
            .into_iter()
            .find(|&n| {
                [FORMAT, DXGI_FORMAT_D24_UNORM_S8_UINT]
                    .into_iter()
                    .all(|fmt| unsafe {
                        device.CheckMultisampleQualityLevels(fmt, n).unwrap_or(0) > 0
                    })
            })
            .unwrap_or(1);
        Ok(Self {
            vertex: vertex.unwrap(),
            pixel: pixel.unwrap(),
            model,
            bare_count,
            count: 0,
            constants: constants.unwrap(),
            samples,
            surfaces: [None, None],
            pending: None,
            next_readback: 0,
            scratch: Pixels {
                width: 0,
                height: 0,
                data: Vec::new(),
            },
            scale: 0.,
            cache: VecDeque::new(),
            draws: 0,
            hits: 0,
        })
    }

    fn submit(
        &mut self,
        device: &ID3D11Device,
        gpu: &mut Gpu,
        view: View,
        cap: &[DrawCap<'_>],
        readback_slot: usize,
    ) -> Result<()> {
        let [width, height] = view.size.map(|x| x as f32);
        let (s, c) = view.pose.yaw.sin_cos();
        let (a, b) = ELEVATION.sin_cos();
        let (l, lc) = view.pose.left.sin_cos();
        let (r, rc) = view.pose.right.sin_cos();
        let (roll, turn) = view.pose.roll.sin_cos();
        let pairs = |[x, y]: [f32; 2]| [x.sin(), x.cos(), y.sin(), y.cos()];
        let constants = [
            [
                view.px * 2. / width,
                view.px * 2. / height,
                view.origin.x * 2. / width - 1.,
                1. - view.origin.y * 2. / height,
            ],
            [s, c, a, b],
            [l, lc, r, rc],
            [
                f32::from(view.head != Head::Bare),
                view.depth_unit(),
                if cap.first().is_some_and(|c| c.flat) {
                    0.36
                } else {
                    1.
                },
                view.lift,
            ],
            [
                roll,
                turn,
                view.pose.sit,
                (1. - view.pose.sit)
                    * (1. - view.pose.grip[0].max(view.pose.grip[1]))
                    * (1. - view.pose.roll.abs() * 5.).max(0.),
            ],
            pairs(view.pose.legs),
            pairs(view.pose.kick.map(|v| -v)),
            [
                view.pose.grip[0],
                view.pose.grip[1],
                view.pose.wrist.sin(),
                view.pose.wrist.cos(),
            ],
        ];
        self.count = if view.head == Head::Orange {
            self.model.count
        } else {
            self.bare_count
        };
        let slot = usize::from(view.expanded);
        if self.surfaces[slot]
            .as_ref()
            .is_none_or(|s| s.target.size != view.size)
        {
            self.surfaces[slot] = Some(Surface::new(device, view.size, self.samples)?);
        }
        let surface = self.surfaces[slot].as_ref().unwrap();
        unsafe {
            gpu.context.UpdateSubresource(
                &self.constants,
                0,
                None,
                constants.as_ptr().cast(),
                0,
                0,
            );
        }
        gpu.draw_scene(
            &surface.target,
            cap,
            false,
            Some(&|ctx| self.draw(ctx)),
        )?;
        self.draws += 1;
        surface.copy(&gpu.context, readback_slot);
        Ok(())
    }

    #[cfg(test)]
    pub fn render(
        &mut self,
        device: &ID3D11Device,
        gpu: &mut Gpu,
        view: View,
        cap: Option<DrawCap<'_>>,
    ) -> Result<&Pixels> {
        Ok(self.frame(device, gpu, view, cap, true)?.unwrap().1)
    }

    // One in-flight readback and one latest request (held by Hud). Old heads
    // can never pop back onto the stem. A moving limb may complete while the
    // next pose is already requested, so continuous dragging cannot starve it.
    pub fn frame(
        &mut self,
        device: &ID3D11Device,
        gpu: &mut Gpu,
        wanted: View,
        cap: Option<DrawCap<'_>>,
        wait: bool,
    ) -> Result<Option<(Pose, &Pixels)>> {
        if self.scale != wanted.px {
            self.scale = wanted.px;
            self.cache.clear();
            self.pending = None;
            self.surfaces = [None, None];
        }
        if wanted.pose.resting()
            && let Some(i) = self
                .cache
                .iter()
                .position(|(key, _)| *key == (wanted.head, wanted.pose))
        {
            self.pending = None;
            self.hits += 1;
            let entry = self.cache.remove(i).unwrap();
            self.cache.push_front(entry);
            return Ok(Some((wanted.pose, &self.cache[0].1)));
        }
        let cap = cap.as_slice();
        let (view, readback_slot) = if let Some((view, slot)) = self.pending
            && !wait
            && view.head == wanted.head
            && view.size == wanted.size
        {
            (view, slot)
        } else {
            let slot = self.next_readback;
            self.next_readback ^= 1;
            self.submit(device, gpu, wanted, cap, slot)?;
            self.pending = Some((wanted, slot));
            if !wait {
                unsafe { gpu.context.Flush() };
                return Ok(None);
            }
            (wanted, slot)
        };
        let surface = self.surfaces[usize::from(view.expanded)].as_ref().unwrap();
        if !surface.collect(&gpu.context, readback_slot, &mut self.scratch, wait)? {
            return Ok(None);
        }
        self.pending = None;
        // Pipeline the newer pose immediately onto the opposite staging slot so the
        // GPU draws it while Windows presents the pixels we just collected.
        if !wait && view.pose != wanted.pose {
            let next_slot = readback_slot ^ 1;
            self.next_readback = readback_slot;
            self.submit(device, gpu, wanted, cap, next_slot)?;
            self.pending = Some((wanted, next_slot));
            unsafe { gpu.context.Flush() };
        }
        let still = view.pose.resting();
        let needed = self.scratch.data.capacity();
        if still && needed <= CACHE_PIXELS / 3 {
            // A normal-size alphabet fits in 4 MiB. A long key consumes its
            // actual area. Prefer the blank cap and bare stem over rare keys.
            let mut pixels = Pixels {
                width: 0,
                height: 0,
                data: Vec::new(),
            };
            let mut used = self.cache_pixels();
            while used + needed > CACHE_PIXELS {
                let i = self
                    .cache
                    .iter()
                    .rposition(|((head, _), _)| matches!(head, Head::Key(_)))
                    .unwrap_or(self.cache.len() - 1);
                let old = self.cache.remove(i).unwrap().1;
                used -= old.data.capacity();
                if old.data.capacity() == needed {
                    pixels = old;
                }
            }
            std::mem::swap(&mut self.scratch, &mut pixels);
            self.cache.push_front(((view.head, view.pose), pixels));
            Ok(Some((view.pose, &self.cache[0].1)))
        } else {
            Ok(Some((view.pose, &self.scratch)))
        }
    }

    pub fn cache_pixels(&self) -> usize {
        self.cache
            .iter()
            .map(|(_, pixels)| pixels.data.capacity())
            .sum()
    }

    pub fn idle(&mut self) {
        if self.pending.is_some() {
            return;
        }
        self.surfaces[1] = None;
        if let Some(small) = &self.surfaces[0] {
            let [w, h] = small.target.size;
            if self.scratch.data.capacity() > (w * h) as usize {
                self.scratch.data = Vec::new();
            }
        }
    }

    fn draw(&self, ctx: &ID3D11DeviceContext) {
        unsafe {
            ctx.VSSetShader(&self.vertex, None);
            ctx.PSSetShader(&self.pixel, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            self.model.bind(ctx);
            ctx.DrawIndexed(self.count, 0, 0);
        }
    }
}
