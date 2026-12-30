use std::{
    borrow::Cow,
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::SystemTime,
};

use image::{ImageReader, RgbaImage};
use serde::Deserialize;
use serde_json::Value;
use swash::{CacheKey, FontRef};

// Each cache is bounded by decoded bytes. Loading happens outside the lock.
struct FileCache<T> {
    entries: VecDeque<CachedFile<T>>,
    bytes: usize,
}

struct CachedFile<T> {
    path: PathBuf,
    modified: Option<SystemTime>,
    size: u64,
    weight: usize,
    item: Arc<T>,
}

impl<T> FileCache<T> {
    fn empty() -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
        }
    }

    fn load(
        cache: &Mutex<Self>,
        path: PathBuf,
        limit: usize,
        read: impl FnOnce(&Path) -> Option<(T, usize)>,
    ) -> Option<Arc<T>> {
        let metadata = fs::metadata(&path).ok()?;
        let modified = metadata.modified().ok();
        let size = metadata.len();
        {
            let mut cache = cache.lock().ok()?;
            if let Some(index) = cache.entries.iter().position(|entry| entry.path == path) {
                let entry = cache.entries.remove(index)?;
                if entry.modified == modified && entry.size == size {
                    let item = Arc::clone(&entry.item);
                    cache.entries.push_back(entry);
                    return Some(item);
                }
                cache.bytes -= entry.weight;
            }
        }
        let (item, weight) = read(&path)?;
        let item = Arc::new(item);
        if weight <= limit {
            let mut cache = cache.lock().ok()?;
            if let Some(index) = cache.entries.iter().position(|entry| entry.path == path) {
                let entry = cache.entries.remove(index)?;
                cache.bytes -= entry.weight;
            }
            while cache.bytes > limit - weight || cache.entries.len() >= 64 {
                cache.bytes -= cache.entries.pop_front()?.weight;
            }
            cache.entries.push_back(CachedFile {
                path,
                modified,
                size,
                weight,
                item: Arc::clone(&item),
            });
            cache.bytes += weight;
        }
        Some(item)
    }
}

static PATTERNS: LazyLock<Mutex<FileCache<RgbaImage>>> =
    LazyLock::new(|| Mutex::new(FileCache::empty()));
static FONTS: LazyLock<Mutex<FileCache<Font>>> = LazyLock::new(|| Mutex::new(FileCache::empty()));
static LIBRARIES: LazyLock<Mutex<FileCache<Value>>> =
    LazyLock::new(|| Mutex::new(FileCache::empty()));

#[derive(Deserialize)]
struct Pack {
    fonts: Vec<PackFont>,
}

#[derive(Deserialize)]
struct PackFont {
    id: String,
    title: String,
    display: Option<String>,
    file: PathBuf,
}

// The optional font pack lives beside the two executables. Opening the workbench
// reads only the list. Font bytes enter the existing bounded cache on first use.
static PACK: LazyLock<Vec<PackFont>> = LazyLock::new(|| {
    let root = std::env::var_os("KEYCAP_FONT_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("assets/fonts")));
    let Some(root) = root.filter(|p| p.is_dir()) else {
        return vec![];
    };
    let manifest: Pack = serde_json::from_str(include_str!("../assets/font-pack.json"))
        .expect("bundled font manifest");
    manifest
        .fonts
        .into_iter()
        .filter_map(|mut font| {
            font.file = root.join(&font.file);
            (font.file.is_file() && font.file.with_file_name("OFL.txt").is_file()).then_some(font)
        })
        .collect()
});

pub fn bundled_fonts() -> impl Iterator<Item = (&'static str, &'static str)> {
    PACK.iter()
        .map(|f| (f.id.as_str(), f.display.as_deref().unwrap_or(&f.title)))
}

fn user_path(root: &Path, raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let candidate = Path::new(raw.strip_prefix("user://").unwrap_or(raw));
    let root = root.canonicalize().ok()?;
    let resolved = if candidate.is_absolute() {
        candidate.to_owned()
    } else {
        root.join(candidate)
    };
    let resolved = resolved.canonicalize().ok()?;
    resolved.starts_with(root).then_some(resolved)
}

pub(crate) fn pattern(root: &Path, raw: &str) -> Option<Arc<RgbaImage>> {
    const LIMIT: usize = 64 * 1024 * 1024;
    let source = keycap_spec::print_path(raw).or_else(|| user_path(root, raw))?;
    FileCache::load(&PATTERNS, source, LIMIT, |path| {
        let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().ok()?.into_rgba8();
        let size = image.as_raw().len();
        (size > 0).then_some((image, size))
    })
}

pub(crate) fn finish(root: &Path, spec: &Value) -> Option<Arc<RgbaImage>> {
    // Older profiles stored a baked PNG. Keep the exact saved design.
    if let Some(path) = spec["image_path"].as_str() {
        return pattern(root, path);
    }
    let effect = spec["effect"].as_str()?;
    let seed = u32::try_from(spec["seed"].as_u64()?).ok()?;
    // Caps in one batch share the same finish even when their legends differ.
    type Entry = (String, u32, Arc<RgbaImage>);
    static RECENT: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
    if let Some((_, _, image)) = RECENT.lock().unwrap().iter()
        .find(|(name, n, _)| name == effect && *n == seed)
    {
        return Some(image.clone());
    }
    let image = Arc::new(crate::finish::generate(effect, seed));
    let mut recent = RECENT.lock().unwrap();
    recent.push_front((effect.into(), seed, image.clone()));
    recent.truncate(16); // 4 MiB at 256 x 256 RGBA.
    Some(image)
}

pub(crate) struct Font {
    pub bytes: Cow<'static, [u8]>,
    offset: u32,
    key: CacheKey,
}

impl Font {
    fn new(bytes: Cow<'static, [u8]>) -> Option<Self> {
        let font = FontRef::from_index(bytes.as_ref(), 0)?;
        let (offset, key) = (font.offset, font.key);
        Some(Self { bytes, offset, key })
    }

    pub fn as_ref(&self) -> FontRef<'_> {
        FontRef {
            data: &self.bytes,
            offset: self.offset,
            key: self.key,
        }
    }
}

static BUILTIN: LazyLock<Arc<Font>> = LazyLock::new(|| {
    Arc::new(
        Font::new(Cow::Borrowed(include_bytes!(
            "../assets/OpenSans-SemiBold.ttf"
        )))
        .expect("bundled Open Sans"),
    )
});

pub(crate) fn builtin_font() -> Arc<Font> {
    Arc::clone(&BUILTIN)
}

fn load_font(path: PathBuf) -> Option<Arc<Font>> {
    FileCache::load(&FONTS, path, 64 * 1024 * 1024, |path| {
        let data = fs::read(path).ok()?;
        let len = data.len();
        Some((Font::new(Cow::Owned(data))?, len))
    })
}

pub(crate) fn user_font(root: &Path, name: &str) -> Option<Arc<Font>> {
    let name = name.trim();
    if matches!(
        name,
        "" | "builtin_glass_mono"
            | "Glass Mono"
            | "铅字黑体"
            | "铅字宋体"
            | "铅字圆体"
            | "铅字等宽"
    ) {
        return None;
    }
    if name.starts_with("gf_")
        && let Some(font) = PACK.iter().find(|f| f.id == name)
    {
        return load_font(font.file.clone());
    }
    let path = user_path(root, "keycap_font_library.json")?;
    let library = FileCache::load(&LIBRARIES, path, 2 * 1024 * 1024, |path| {
        let data = fs::read(path).ok()?;
        Some((serde_json::from_slice(&data).ok()?, data.len()))
    })?;
    let entry = library["fonts"].as_array()?.iter().find(|entry| {
        ["id", "title", "path"]
            .iter()
            .any(|key| entry[key].as_str() == Some(name))
    })?;
    load_font(user_path(root, entry["path"].as_str()?)?)
}

pub(crate) fn system_fallback(ch: char) -> Option<Arc<Font>> {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;

        const NAMES: [&str; 7] = [
            "seguisym.ttf",
            "msyh.ttc",
            "msjh.ttc",
            "YuGothR.ttc",
            "malgun.ttf",
            "segoeui.ttf",
            "seguiemj.ttf",
        ];
        static FALLBACKS: [OnceLock<Option<Arc<Font>>>; NAMES.len()] =
            [const { OnceLock::new() }; NAMES.len()];
        let directory = PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts");
        // Each file stays loaded. Go straight to the Korean one for Hangul
        // instead of keeping every Chinese and Japanese font on the way.
        let first = matches!(ch, '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7a3}')
            .then(|| NAMES.iter().position(|name| *name == "malgun.ttf"))
            .flatten();
        first.into_iter().chain(0..NAMES.len()).find_map(|i| {
            let font = FALLBACKS[i]
                .get_or_init(|| load_font(directory.join(NAMES[i])))
                .as_ref()?;
            (font.as_ref().as_ref().charmap().map(ch) != 0).then(|| Arc::clone(font))
        })
    }
    #[cfg(not(windows))]
    {
        let _ = ch;
        None
    }
}
