mod pattern_edge;

use keycap_profile::Profile;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const LIBRARY: &str = "keyboard_module_library.json";
pub const PRESETS: &str = "keyboard_layout_presets.json";
pub const PATTERNS: &str = "keycap_patterns.json";

pub fn text<'a>(v: &'a Value, key: &str, default: &'a str) -> &'a str {
    v[key].as_str().unwrap_or(default)
}

pub fn entries(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub fn list(v: &mut Value) -> &mut Vec<Value> {
    if !v.is_array() {
        *v = json!([]);
    }
    v.as_array_mut().unwrap()
}

pub fn number(v: &Value, key: &str, default: f32) -> f32 {
    v[key].as_f64().map_or(default, |value| value as f32)
}

pub fn new_id(prefix: &str) -> String {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{prefix}_{}_{}", std::process::id(), time.as_nanos())
}

pub struct Files {
    pub dir: PathBuf,
    pub library: Value,
    pub presets: Value,
    pub patterns: Value,
}

impl Files {
    pub fn load_in(dir: &Path) -> io::Result<Self> {
        Ok(Self {
            library: read(dir, LIBRARY, json!({"version": 1}))?,
            presets: read(dir, PRESETS, json!({"version": 1, "presets": []}))?,
            patterns: read(dir, PATTERNS, json!({"version": 1, "patterns": []}))?,
            dir: dir.to_path_buf(),
        })
    }

    pub fn save(&self, name: &str) -> io::Result<()> {
        let value = match name {
            LIBRARY => &self.library,
            PRESETS => &self.presets,
            PATTERNS => &self.patterns,
            _ => unreachable!("unknown workbench file"),
        };
        write(&self.dir, name, value)
    }

    pub fn import_image(&mut self, path: &Path) -> Result<String, Box<dyn std::error::Error>> {
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let image = reader.decode()?;
        let id = new_id("pattern");
        let relative = format!("keycap_patterns/{id}.png");
        fs::create_dir_all(self.dir.join("keycap_patterns"))?;
        image.save(self.dir.join(&relative))?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("导入图案");
        let title = format!("{name} · {}", entries(&self.patterns["patterns"]).len() + 1);
        list(&mut self.patterns["patterns"]).push(json!({
            "id": id, "title": title, "source_path": path, "image_path": format!("user://{relative}"),
            "edge_path": "", "width": image.width(), "height": image.height(),
            "edge_width": 0, "edge_height": 0,
            "created_at": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
        }));
        if let Err(err) = self.save(PATTERNS) {
            list(&mut self.patterns["patterns"]).pop();
            let _ = fs::remove_file(self.dir.join(relative));
            return Err(err.into());
        }
        Ok(title)
    }
}

pub(crate) fn read(dir: &Path, name: &str, default: Value) -> io::Result<Value> {
    match fs::read(dir.join(name)) {
        Ok(bytes) => {
            let value: Value =
                serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                    .map_err(|err| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("{name}: {err}"))
                })?;
            if (default.is_object() && value.is_object())
                || (default.is_array() && value.is_array())
            {
                Ok(value)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{name} 的根节点格式不符"),
                ))
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(default),
        Err(err) => Err(err),
    }
}

pub(crate) fn write(dir: &Path, name: &str, value: &Value) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, dir.join(name))
}

pub fn replace_assignments(profile: &mut Profile, layout: &str, assignments: &Value) {
    if let Some(new) = assignments.as_object() {
        profile.data["assignments"][layout] = Value::Object(new.clone());
    }
}
