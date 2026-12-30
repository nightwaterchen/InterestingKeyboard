use super::*;
use keycap_profile::{Device, DeviceKind, template};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Page {
    #[default]
    Devices,
    Add,
    Templates(usize),
}

pub(super) fn title(device: &Device, en: bool, detailed: bool, split: bool) -> String {
    let kind = match device.kind {
        DeviceKind::Keyboard => tr(en, "键盘", "Keyboard"),
        DeviceKind::Mouse => tr(en, "鼠标", "Mouse"),
        DeviceKind::Gamepad => tr(en, "手柄", "Gamepad"),
    };
    if device.source == 0 {
        if split {
            return if en {
                format!("Other {kind}s")
            } else {
                format!("其他{kind}")
            };
        }
        return kind.into();
    }
    if detailed {
        format!("{kind} · {}", device.name)
    } else {
        device.name.clone()
    }
}

fn layout_name(id: &str, en: bool) -> &'static str {
    match template(id) {
        "mouse_device" => tr(en, "鼠标", "Mouse"),
        "full_104" => tr(en, "104 键", "104 keys"),
        "tkl_87" => tr(en, "87 键", "87 keys"),
        id => crate::layout::LAYOUTS
            .iter()
            .find(|(base, _)| id == *base)
            .map_or("", |(_, name)| name),
    }
}

impl WorkbenchView {
    pub(super) fn device_title(&self, d: &Device, en: bool, detailed: bool) -> String {
        title(
            d,
            en,
            detailed,
            self.bench
                .devices
                .iter()
                .any(|other| other.kind == d.kind && other.source != 0),
        )
    }

    pub(super) fn draw_device_menu(&mut self, p: &mut PaintSurface<'_>, x: f32, en: bool) {
        let live = crate::CONNECTED.lock().unwrap().clone();
        let mut choices = live.clone();
        for kind in [DeviceKind::Keyboard, DeviceKind::Mouse] {
            choices.push(Device::new(kind, "*".into(), String::new()));
        }
        choices.retain(|d| {
            !self
                .bench
                .devices
                .iter()
                .any(|row| row.kind == d.kind && row.id == d.id)
        });
        let page = self.device_page;
        let templates = if let Page::Templates(i) = page {
            self.bench
                .devices
                .get(i)
                .map(|d| d.kind.templates())
                .unwrap_or_default()
        } else {
            &[]
        };
        let len = match page {
            Page::Devices => self.bench.devices.len(),
            Page::Add => choices.len(),
            Page::Templates(_) => templates.len(),
        };
        let y = TOOLBAR_Y + 34.;
        let w = (self.width - x - 24.).min(460.);
        let max = ((self.height - y - 72.) / 36.).floor().max(1.) as usize;
        let count = len.min(max);
        self.device_offset = self.device_offset.min(len.saturating_sub(count));
        let offset = self.device_offset;
        let empty = len == 0 && page == Page::Add;
        let footer_y = y + 8. + (count + usize::from(empty)) as f32 * 36.;
        let panel = Rect::new(x, y, w, footer_y - y + 39.);
        self.push_click(
            Rect::new(0., 0., self.width, self.height),
            ClickOp::CloseMenus,
            true,
        );
        p.paper_sheet(panel, 10., p.colors.sheet, 4.5);
        self.push_click(panel, ClickOp::Noop, true);
        let mut button = |r: Rect, label: &str, selected: bool, enabled: bool, op: ClickOp| {
            self.draw_button(
                p, r, label, None, selected, enabled, false, false, false, op,
            );
        };
        // Keep the footer fixed while scrolling through longer lists.
        let main = page == Page::Devices;
        let label = if main {
            tr(en, "＋ 新增设备", "+ Add device")
        } else {
            tr(en, "返回设备列表", "Back to devices")
        };
        button(
            Rect::new(
                x + 8.,
                footer_y,
                w - 16. - if len > count { 126. } else { 0. },
                30.,
            ),
            label,
            false,
            true,
            ClickOp::DevicePage(if main { Page::Add } else { Page::Devices }),
        );
        if len > count {
            button(
                Rect::new(x + w - 128., footer_y, 56., 30.),
                tr(en, "上页", "Prev"),
                false,
                offset > 0,
                ClickOp::DeviceScroll(-(count as isize)),
            );
            button(
                Rect::new(x + w - 68., footer_y, 60., 30.),
                tr(en, "下页", "Next"),
                false,
                offset + count < len,
                ClickOp::DeviceScroll(count as isize),
            );
        }
        if empty {
            p.draw_text(
                Rect::new(x + 8., y + 8., w - 16., 30.),
                tr(en, "没有可添加的设备", "No other devices connected"),
                12.,
                false,
                p.colors.ink,
                Align::Center,
                Align::Center,
                false,
            );
        }
        for i in offset..offset + count {
            let top = y + 7. + (i - offset) as f32 * 36.;
            let r = Rect::new(x + 8., top, w - 16., 30.);
            match page {
                Page::Devices => {
                    let d = &self.bench.devices[i];
                    let shared_name = d.source != 0
                        && self
                            .bench
                            .devices
                            .iter()
                            .any(|other| other.kind != d.kind && other.name == d.name);
                    let mut label = self.device_title(d, en, shared_name);
                    if d.source != 0 && !live.iter().any(|l| l.id == d.id && l.kind == d.kind) {
                        label = format!("{} · {label}", tr(en, "已断开", "Offline"));
                    }
                    let base = layout_name(&d.layout, en);
                    let editable = d.kind.templates().len() > 1;
                    let name = Rect::new(r.x, top, r.w - 202., 30.);
                    let active = self.bench.layout == d.layout;
                    self.draw_button(
                        p,
                        name,
                        &label,
                        None,
                        active,
                        true,
                        false,
                        false,
                        false,
                        ClickOp::SelectLayout(i),
                    );
                    let bx = name.x + name.w + 5.;
                    if editable {
                        self.draw_button(
                            p,
                            Rect::new(bx, top, 82., 30.),
                            &format!("{base} ▾"),
                            None,
                            false,
                            true,
                            false,
                            false,
                            false,
                            ClickOp::DevicePage(Page::Templates(i)),
                        );
                    } else {
                        p.draw_text(
                            Rect::new(bx, top, 82., 30.),
                            tr(en, "标准", "Standard"),
                            12.,
                            false,
                            p.colors.ink,
                            Align::Center,
                            Align::Center,
                            false,
                        );
                    }
                    for (k, (symbol, enabled, op)) in [
                        ("↑", i > 0, ClickOp::MoveDevice(i, -1)),
                        ("↓", i + 1 < len, ClickOp::MoveDevice(i, 1)),
                        ("×", true, ClickOp::RemoveDevice(i)),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        self.draw_button(
                            p,
                            Rect::new(bx + 88. + k as f32 * 38., top, 33., 30.),
                            symbol,
                            None,
                            false,
                            enabled,
                            false,
                            false,
                            false,
                            op,
                        );
                    }
                }
                Page::Add => {
                    let d = &choices[i];
                    self.draw_button(
                        p,
                        r,
                        &self.device_title(d, en, true),
                        None,
                        false,
                        true,
                        false,
                        false,
                        false,
                        ClickOp::AddDevice(d.clone()),
                    );
                }
                Page::Templates(index) => {
                    let base = templates[i];
                    let active = template(&self.bench.devices[index].layout) == base;
                    self.draw_button(
                        p,
                        r,
                        layout_name(base, en),
                        None,
                        active,
                        true,
                        false,
                        false,
                        false,
                        ClickOp::DeviceTemplate(index, base),
                    );
                }
            }
        }
    }
}
