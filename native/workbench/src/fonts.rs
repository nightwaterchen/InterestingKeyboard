use crate::storage::{new_id, read, write};
use serde_json::{Value, json};
use std::{fs, io, path::Path};

pub(crate) const LIBRARY: &str = "keycap_font_library.json";

pub(crate) fn library(root: &Path) -> io::Result<Value> {
    let value = read(root, LIBRARY, json!({"version":1,"fonts":[]}))?;
    if value["fonts"].is_array() {
        Ok(value)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "旧字体库的 fonts 字段格式不符",
        ))
    }
}

pub fn titles_in(root: &Path) -> io::Result<Vec<(String, String)>> {
    let data = library(root)?;
    let mut result = vec![("builtin_glass_mono".to_owned(), "Glass Mono".to_owned())];
    for record in data["fonts"].as_array().unwrap() {
        let (Some(id), Some(title), Some(path)) = (
            record["id"].as_str(),
            record["title"].as_str(),
            record["path"].as_str(),
        ) else {
            continue;
        };
        if !id.is_empty()
            && !title.is_empty()
            && !path.is_empty()
            && !result.iter().any(|(known, _)| known == id)
        {
            result.push((id.to_owned(), title.to_owned()));
        }
    }
    #[cfg(feature = "ui")]
    result.extend(keycap_appearance::bundled_fonts().map(|(id, title)| (id.into(), title.into())));
    Ok(result)
}

pub fn import(dir: &Path, path: &Path) -> io::Result<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "ttf" | "otf" | "ttc") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "请选择 TTF、OTF 或 TTC 字体。",
        ));
    }
    let bytes = fs::read(path)?;
    if !matches!(
        bytes.get(..4),
        Some(b"\x00\x01\x00\x00" | b"OTTO" | b"ttcf" | b"true" | b"typ1")
    ) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "无法识别字体文件。",
        ));
    }
    let mut data = library(dir)?;
    let id = new_id("user_font");
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Font");
    let relative = format!("keycap_fonts/{id}.{ext}");
    fs::create_dir_all(dir.join("keycap_fonts"))?;
    let destination = dir.join(&relative);
    fs::write(&destination, bytes)?;
    data["fonts"].as_array_mut().unwrap().push(json!({
        "id":id,"title":title,"path":format!("user://{relative}"),
        "preview":format!("Ag{}",title.trim().chars().next().unwrap_or(' ')), "builtin":false
    }));
    if let Err(error) = write(dir, LIBRARY, &data) {
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    Ok(id)
}
