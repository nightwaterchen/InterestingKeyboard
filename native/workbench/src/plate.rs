use crate::{
    Rect,
    bench::CapTile,
    canvas::{Bitmap, GdiRuntime, IconId},
};
use keycap_appearance::gpu::plate::{Image, Key, Plate};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

/// The GDI housing is fixed. Retain its exact interior, including the four
/// bolts, as the clear texture for wheel frames. Popups are painted later.
pub(crate) struct BoardLayer {
    bounds: [u32; 4],
    scale: f32,
    plate: Plate,
    switch: Image,
    images: HashMap<*const Bitmap, (Weak<Bitmap>, Image)>,
    snapshots: Vec<Snapshot>,
}

// Two states cover the intact board and the exposed switch. Only retain
// final pixels, never a GPU fence on the path back to an unchanged board.
struct Snapshot {
    keys: Vec<CapTile>,
    pixels: Vec<u32>,
}

impl Snapshot {
    fn matches(&self, caps: &[CapTile]) -> bool {
        let mut current = caps.iter().filter(|c| c.on_board && !c.hiding);
        self.keys.iter().all(|prev| {
            current.next().is_some_and(|c| {
                prev.bare_switch == c.bare_switch
                    && prev.selected == c.selected
                    && [
                        prev.x,
                        prev.y,
                        prev.w,
                        prev.h,
                        prev.pressure,
                        prev.transmission,
                        prev.opacity,
                    ] == [c.x, c.y, c.w, c.h, c.pressure, c.transmission, c.opacity]
                    && prev.bitmap.as_ref().map(Arc::as_ptr) == c.bitmap.as_ref().map(Arc::as_ptr)
            })
        }) && current.next().is_none()
    }
}

impl BoardLayer {
    pub fn render(
        slot: &mut Option<Self>,
        rt: &mut GdiRuntime,
        dst: &mut Bitmap,
        scale: f32,
        board: Rect,
        caps: &[CapTile],
        full: bool,
    ) -> bool {
        let x = (board.x * scale).round().max(0.) as u32;
        let y = (board.y * scale).round().max(0.) as u32;
        let w = ((board.x + board.w) * scale).round() as u32;
        let h = ((board.y + board.h) * scale).round() as u32;
        if x >= w || y >= h || w > dst.width || h > dst.height {
            return false;
        }
        let bounds = [x, y, w - x, h - y];
        let pitch = dst.width;
        let frame = &mut dst.data[(y * pitch + x) as usize..];
        if slot
            .as_ref()
            .is_none_or(|s| s.bounds != bounds || s.scale != scale)
        {
            // Never seed the background from an already composed wheel frame.
            if !full {
                return false;
            }
            let Ok(plate) = Plate::new([w - x, h - y], frame, pitch) else {
                return false;
            };
            let icon = rt.icon(IconId::Switch, 192, None);
            let Ok(switch) = plate.image([icon.width, icon.height], &icon.data) else {
                return false;
            };
            *slot = Some(Self {
                bounds,
                scale,
                plate,
                switch,
                images: HashMap::new(),
                snapshots: Vec::with_capacity(2),
            });
        }
        let layer = slot.as_mut().unwrap();
        if full {
            if let Some(hit) = layer.snapshots.iter().position(|s| s.matches(caps)) {
                layer.snapshots.swap(0, hit);
                for (row, src) in frame
                    .chunks_mut(pitch as usize)
                    .zip(layer.snapshots[0].pixels.chunks_exact(bounds[2] as usize))
                {
                    row[..src.len()].copy_from_slice(src);
                }
                return true;
            }
            layer.images.retain(|_, (old, _)| old.strong_count() != 0);
            for c in caps.iter().filter(|c| c.on_board) {
                if let Some(im) = &c.bitmap {
                    let id = Arc::as_ptr(im);
                    if let std::collections::hash_map::Entry::Vacant(entry) = layer.images.entry(id)
                    {
                        let Ok(texture) = layer.plate.image([im.width, im.height], &im.data) else {
                            return false;
                        };
                        entry.insert((Arc::downgrade(im), texture));
                    }
                }
            }
        }
        let mut keys = Vec::with_capacity(caps.len());
        for c in caps.iter().filter(|c| c.on_board && !c.hiding) {
            let boundary = Rect::new(c.x, c.y, c.w, c.h);
            if !boundary.overlaps(board) {
                continue;
            }
            let image = c
                .bitmap
                .as_ref()
                .and_then(|im| layer.images.get(&Arc::as_ptr(im)))
                .map(|(_, v)| v);
            if image.is_none() && !c.bare_switch {
                return false;
            }
            keys.push(Key {
                image,
                rect: [
                    c.x * scale - x as f32,
                    c.y * scale - y as f32,
                    c.w * scale,
                    c.h * scale,
                ],
                pressure: if c.bare_switch { 0. } else { c.pressure },
                transmission: if c.bare_switch { -1. } else { c.transmission },
                highlight: if c.selected { 0.17 } else { 0. },
                opacity: c.opacity,
            });
        }
        if layer
            .plate
            .draw(&keys, &layer.switch, 7. * scale, frame, pitch)
            .is_err()
        {
            return false;
        }
        if full {
            let mut pixels = if layer.snapshots.len() == 2 {
                layer.snapshots.pop().unwrap().pixels
            } else {
                Vec::with_capacity(bounds[2] as usize * bounds[3] as usize)
            };
            pixels.clear();
            for row in frame.chunks(pitch as usize).take(bounds[3] as usize) {
                pixels.extend_from_slice(&row[..bounds[2] as usize]);
            }
            let keys = caps
                .iter()
                .filter(|c| c.on_board && !c.hiding)
                .cloned()
                .collect();
            layer.snapshots.insert(0, Snapshot { keys, pixels });
        }
        true
    }
}
