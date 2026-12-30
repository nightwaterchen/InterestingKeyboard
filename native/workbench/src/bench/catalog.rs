use super::{BenchState, Cap, Profile, Rect, Value, json, new_id, number, text};
use crate::{Modal, Tab};

impl BenchState {
    pub(super) fn custom_catalog_action(&mut self, delete: bool) {
        self.modal = Modal::Hidden;
        let Some((id, _, _)) = self.context_style.take() else {
            return;
        };
        let result = if delete {
            self.profile.delete_global_style(&id)
        } else {
            self.profile
                .duplicate_global_style(&id, &new_id("custom_copy"))
        };
        if let Err(error) = result {
            self.status = format!("自定义键帽操作失败 · {error}");
            return;
        }
        if delete {
            self.hand.face_changed = true;
            for cap in self
                .prepare_box
                .cells
                .iter_mut()
                .chain([&mut self.hand.held])
            {
                if cap.as_ref().is_some_and(|cap| cap.style["id"] == id) {
                    *cap = None;
                }
            }
        }
        self.catalog.cache_key = None;
        self.board_state.refresh_images = true;
    }

    pub(super) fn collect(&mut self) {
        let cap = self.processing.pattern_cap();
        let Some(mut cap) = cap.cloned() else { return };
        keycap_spec::SpecialKind::preserve(&mut cap.style);
        let source = text(&cap.style, "id", "").to_owned();
        let material = text(
            &cap.style,
            "base_material",
            text(&cap.style, "material", "opaque"),
        )
        .to_owned();
        let title = text(&cap.style, "title", "手动收藏").to_owned();
        let preview_ratio = cap.ratio.clamp(0.45, 7.);
        let fields = cap.style.as_object_mut().unwrap();
        for key in [
            "layout_local",
            "layout_id",
            "edit_scope",
            "single_keycap",
            "origin_layout_id",
            "origin_key_id",
            "origin_slot_id",
            "origin_key_legend",
            "origin_key_width_units",
            "origin_key_height_units",
            "width_units",
            "height_units",
            "workbench_reuse_id",
        ] {
            fields.remove(key);
        }
        fields.insert("id".into(), json!(new_id("manual_custom")));
        fields.insert("title".into(), json!(title));
        fields.insert("preview_ratio".into(), json!(preview_ratio));
        fields.insert("source_id".into(), json!(source));
        fields.insert("base_material".into(), json!(material));
        fields.insert("material".into(), json!("custom"));
        fields.insert("custom_scope".into(), json!("category"));
        fields.insert("custom".into(), json!(true));
        fields.insert("manual_saved".into(), json!(true));
        fields.insert("workbench_editing".into(), json!(false));
        fields.entry("font").or_insert(json!("Custom"));
        match self.profile.save_global_style(cap.style) {
            Ok(()) => {
                self.catalog.cache_key = None;
            }
            Err(error) => self.status = format!("收藏失败 · {error}"),
        }
    }
}

pub enum CatalogEntry {
    Label(Rect, String),
    Cap(usize, f32, f32),
}

impl BenchState {
    pub fn catalog_page(&mut self) -> Vec<CatalogEntry> {
        let board = self.board_state.board();
        self.catalog
            .page_for(board, self.tab, &self.layout, &self.profile)
    }
}

impl Catalog {
    pub(super) fn cap(&self, index: usize, layout: &str) -> Option<Cap> {
        let style = self.styles.get(index)?.clone();
        let fallback_ratio = number(
            &style,
            "origin_key_width_units",
            number(&style, "width_units", 1.),
        ) / number(
            &style,
            "origin_key_height_units",
            number(&style, "height_units", 1.),
        )
        .max(0.25);
        let ratio = number(&style, "preview_ratio", fallback_ratio).clamp(0.45, 7.);
        // A missing sample is a preview placeholder. It must never become two
        // real glyphs when the cap is opened in the text station.
        let legend = text(&style, "sample", "A").to_owned();
        Some(Cap {
            style,
            layout: layout.to_owned(),
            legend,
            origin: None,
            home: None,
            ratio,
            edited: false,
            tag: None,
        })
    }

    pub(super) fn turn_page(&mut self, next: i32) {
        self.page =
            (self.page as i32 + next).clamp(0, self.pages.saturating_sub(1) as i32) as usize;
    }

    pub(super) fn page_for(
        &mut self,
        board: Rect,
        tab: Tab,
        layout: &str,
        profile: &Profile,
    ) -> Vec<CatalogEntry> {
        self.visible.clear();
        let mut entries = Vec::new();
        if self.cache_key != Some((tab, self.material, layout.to_owned())) {
            let material = profile
                .materials()
                .iter()
                .filter(|m| !matches!(text(m, "id", ""), "custom" | "icon"))
                .nth(self.material.saturating_sub(1))
                .map_or("", |m| text(m, "id", ""));
            self.styles = profile
                .iter_styles(layout)
                .filter(|style| {
                    // Existing assignments can still resolve the retired blank and symbol IDs.
                    if !keycap_profile::catalog_visible(style) {
                        return false;
                    }
                    let category = text(style, "material", "opaque");
                    let custom = style["custom"] == true || category == "custom";
                    match tab {
                        Tab::Icons => category == "icon" && !custom,
                        Tab::Custom => {
                            custom
                                && (style["manual_saved"] == true || style["single_keycap"] != true)
                        }
                        _ => {
                            category != "icon"
                                && style["preset_only"] != true
                                && !custom
                                && (self.material == 0 || material == category)
                        }
                    }
                })
                .cloned()
                .collect();
            self.cache_key = Some((tab, self.material, layout.to_owned()));
        }
        if self.styles.is_empty() {
            entries.push(CatalogEntry::Label(
                Rect::new(board.x + 18., board.y + 16., board.w - 36., 30.),
                "可在加工台将编辑好的键帽收进自定义。".into(),
            ));
            self.pages = 1;
            self.page = 0;
            return entries;
        }
        if tab == Tab::Caps && self.material == 0 {
            // Use 2 balanced columns on wide boards so all 7 material groups fit on page 1 without wrapping.
            let two_col = board.w >= 760.;
            let pitch = if two_col { 66. } else { 78. };
            let row_h = 78.;
            let col_w = if two_col {
                (board.w - 22.) * 0.5
            } else {
                board.w - 20.
            };
            let label_w = if two_col { 62. } else { 90. };
            let count = ((col_w - label_w - 2.) / pitch).floor().max(1.) as usize;
            let rows_per_col = ((board.h - 18.) / row_h).floor().max(1.) as usize;
            let mut rows = Vec::new();
            for material in profile.materials() {
                let id = text(material, "id", "");
                let indexes: Vec<_> = self
                    .styles
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| (s["material"] == id).then_some(i))
                    .collect();
                for row in indexes.chunks(count) {
                    rows.push((text(material, "title", id).to_owned(), row.to_vec()));
                }
            }
            let per_page = rows_per_col * if two_col { 2 } else { 1 };
            self.pages = rows.len().div_ceil(per_page).max(1);
            self.page = self.page.min(self.pages - 1);
            let page_rows: Vec<_> = rows
                .into_iter()
                .skip(self.page * per_page)
                .take(per_page)
                .collect();
            let split = if two_col {
                let mut split = page_rows.len().div_ceil(2).min(rows_per_col);
                // Keep a multi-row material together if the first column has room.
                while split < page_rows.len() && split < rows_per_col
                    && page_rows[split - 1].0 == page_rows[split].0
                {
                    split += 1;
                }
                split
            } else {
                page_rows.len()
            };
            let mut last_title = String::new();
            for (idx, (title, indices)) in page_rows.into_iter().enumerate() {
                let (col, r) = if two_col && idx >= split {
                    (1, idx - split)
                } else {
                    (0, idx)
                };
                let origin_x = board.x + 8. + col as f32 * (col_w + 6.);
                let y = board.y + 12. + r as f32 * row_h;
                if r == 0 || title != last_title {
                    last_title = title.clone();
                    entries.push(CatalogEntry::Label(
                        Rect::new(origin_x, y, label_w, 54.),
                        title,
                    ));
                }
                for (i, index) in indices.into_iter().enumerate() {
                    let cx = origin_x + label_w + i as f32 * pitch;
                    entries.push(CatalogEntry::Cap(index, cx, y));
                    self.visible.push((index, Rect::new(cx, y, pitch, 74.)));
                }
            }
            return entries;
        } else if tab == Tab::Custom {
            // Preserve horizontal aspect ratio for collected wide keycaps without clipping legends.
            let cell_h = 78.;
            let mut x = board.x + 14.;
            let mut y = board.y + 10.;
            let max_x = board.x + board.w - 14.;
            let max_y = board.y + board.h - 10.;
            let mut pages: Vec<Vec<(usize, f32, f32, f32)>> = vec![Vec::new()];
            for index in 0..self.styles.len() {
                let ratio = number(&self.styles[index], "preview_ratio", 1.).clamp(0.5, 6.5);
                let cell_w = if ratio > 1.35 {
                    (58. * ratio).min(168.).max(96.)
                } else {
                    78.
                };
                if x + cell_w > max_x && !pages.last().unwrap().is_empty() {
                    x = board.x + 14.;
                    y += cell_h;
                }
                if y + cell_h > max_y && !pages.last().unwrap().is_empty() {
                    pages.push(Vec::new());
                    x = board.x + 14.;
                    y = board.y + 10.;
                }
                pages.last_mut().unwrap().push((index, x, y, cell_w));
                x += cell_w + 8.;
            }
            self.pages = pages.len().max(1);
            self.page = self.page.min(self.pages - 1);
            for (index, cx, cy, cw) in pages.remove(self.page) {
                entries.push(CatalogEntry::Cap(index, cx, cy));
                self.visible.push((index, Rect::new(cx, cy, cw, 75.)));
            }
            return entries;
        } else {
            let columns = ((board.w - 28.) / 78.).floor().max(1.) as usize;
            let rows = ((board.h - 20.) / 78.).floor().max(1.) as usize;
            let page_size = columns * rows;
            self.pages = self.styles.len().div_ceil(page_size).max(1);
            self.page = self.page.min(self.pages - 1);
            let start = self.page * page_size;
            for (i, index) in (start..(start + page_size).min(self.styles.len())).enumerate() {
                entries.push(CatalogEntry::Cap(
                    index,
                    board.x + 14. + (i % columns) as f32 * 78.,
                    board.y + 10. + (i / columns) as f32 * 78.,
                ));
            }
        }

        self.visible
            .extend(entries.iter().filter_map(|entry| match *entry {
                CatalogEntry::Cap(index, x, y) => Some((index, Rect::new(x, y, 78., 75.))),
                CatalogEntry::Label(..) => None,
            }));
        entries
    }
}

pub(super) struct Catalog {
    pub(super) material: usize,
    pub(super) page: usize,
    pub(super) pages: usize,
    pub(super) styles: Vec<Value>,
    pub(super) cache_key: Option<(Tab, usize, String)>,
    pub(super) visible: Vec<(usize, Rect)>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            material: 0,
            page: 0,
            pages: 1,
            styles: vec![],
            cache_key: None,
            visible: vec![],
        }
    }
}
