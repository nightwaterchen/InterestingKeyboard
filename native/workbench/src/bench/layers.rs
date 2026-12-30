//! Panel rows follow the same fallback rule as the face renderer. Opening a
//! key must not turn its device-specific legend into a fixed string.
use super::{Cap, Value, entries, json, list, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextRow {
    Legend,
    Text(usize),
    Group(i64),
}

pub(super) fn set_font(record: &mut Value, (id, title): &(String, String)) {
    record["font"] = json!(title);
    record["font_id"] = json!(id);
    record["font_model"] = json!(id);
}

pub(super) fn group_id(mark: &Value) -> i64 {
    mark["sequence_group_id"].as_f64().unwrap_or(0.) as i64
}

pub(super) fn mark_key(style: &Value) -> &'static str {
    if entries(&style["arrange_marks"]).is_empty() && !entries(&style["type_marks"]).is_empty() {
        "type_marks"
    } else {
        "arrange_marks"
    }
}

pub(super) fn marks(style: &Value) -> &[Value] {
    entries(&style[mark_key(style)])
}

pub(super) fn group_ids(style: &Value) -> Vec<i64> {
    let mut ids = Vec::new();
    for mark in marks(style).iter().filter(|m| m.is_object()) {
        let id = group_id(mark);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

impl Cap {
    pub(super) fn text_rows(&self) -> Vec<TextRow> {
        let s = &self.style;
        let mut rows = Vec::new();
        if s["blank"] == true {
            return rows;
        }
        if s["font_mode"] != "unique" {
            rows.extend(
                entries(&s["text_layers"])
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.is_object())
                    .map(|(i, _)| TextRow::Text(i)),
            );
            rows.extend(group_ids(s).into_iter().map(TextRow::Group));
        }
        if rows.is_empty()
            && (!text(s, "font_text", "").is_empty()
                || (!self.legend.is_empty() && entries(&s["stamps"]).is_empty()))
        {
            rows.push(TextRow::Legend);
        }
        rows
    }

    pub(super) fn text_record(&self, row: TextRow) -> &Value {
        match row {
            TextRow::Legend => &self.style,
            TextRow::Text(i) => &self.style["text_layers"][i],
            TextRow::Group(id) => marks(&self.style)
                .iter()
                .find(|m| group_id(m) == id)
                .unwrap(),
        }
    }

    pub(super) fn edit_text_row(&mut self, row: TextRow, mut edit: impl FnMut(&mut Value)) {
        let s = &mut self.style;
        match row {
            TextRow::Legend => edit(s),
            TextRow::Text(i) => edit(&mut s["text_layers"][i]),
            TextRow::Group(id) => {
                let key = mark_key(s);
                for m in list(&mut s[key]).iter_mut().filter(|m| group_id(m) == id) {
                    edit(m);
                }
            }
        }
        self.edited = true;
        s.as_object_mut().unwrap().remove("workbench_reuse_id");
    }

    pub(super) fn remove_text_row(&mut self, row: TextRow) {
        let s = &mut self.style;
        match row {
            TextRow::Legend => {}
            TextRow::Text(i) => {
                list(&mut s["text_layers"]).remove(i);
            }
            TextRow::Group(id) => {
                let key = mark_key(s);
                list(&mut s[key]).retain(|m| group_id(m) != id);
            }
        }
        if row == TextRow::Legend || (entries(&s["text_layers"]).is_empty() && marks(s).is_empty())
        {
            s["blank"] = json!(true);
        }
        self.edited = true;
        s.as_object_mut().unwrap().remove("workbench_reuse_id");
    }
}
