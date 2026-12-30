//! Platform-independent specifications shared by the editor and falling keycaps.
pub mod layout;
pub mod text_path;
mod style;

pub use style::{KeycapStyle, Mark};

/// Printable top insets, in units of the cap's short side (left, top, right, bottom).
pub fn face_insets(flat: bool) -> [f32; 4] {
    if flat {
        [0.052, 0.042, 0.054, 0.117]
    } else {
        [0.112, 0.045, 0.112, 0.215]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpecialKind {
    Jelly,
    Yarn,
    Lace,
    #[default]
    Other,
}

impl SpecialKind {
    fn parse(name: &str) -> Self {
        match name {
            "jelly" => Self::Jelly,
            "yarn" => Self::Yarn,
            "lace" => Self::Lace,
            _ => Self::Other,
        }
    }

    /// Save the subtype before an edit replaces the identifiers of an older cap.
    pub fn preserve(style: &mut serde_json::Value) {
        if style["special_kind"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        {
            return;
        }
        let BaseMaterial::Special(kind) = Material::from(&*style).base() else {
            return;
        };
        style["special_kind"] = match kind {
            Self::Jelly => "jelly",
            Self::Yarn => "yarn",
            Self::Lace => "lace",
            Self::Other => "other",
        }
        .into();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseMaterial {
    Opaque,
    Frosted,
    Ice,
    Metal,
    Ceramic,
    Wood,
    Special(SpecialKind),
    Icon,
}

impl BaseMaterial {
    fn parse(name: &str, style: &serde_json::Value) -> Self {
        match name {
            "frosted" => Self::Frosted,
            "ice" => Self::Ice,
            "metal" => Self::Metal,
            "ceramic" | "stone" => Self::Ceramic,
            "wood" => Self::Wood,
            "special" => {
                let kind = style["special_kind"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(SpecialKind::parse)
                    .or_else(|| {
                        ["id", "source_id", "copied_from"]
                            .into_iter()
                            .filter_map(|key| style[key].as_str()?.strip_prefix("special_"))
                            .map(SpecialKind::parse)
                            .find(|kind| *kind != SpecialKind::Other)
                    });
                Self::Special(kind.unwrap_or(SpecialKind::Other))
            }
            "icon" => Self::Icon,
            _ => Self::Opaque,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Self::Opaque => "opaque",
            Self::Frosted => "frosted",
            Self::Ice => "ice",
            Self::Metal => "metal",
            Self::Ceramic => "ceramic",
            Self::Wood => "wood",
            Self::Special(_) => "special",
            Self::Icon => "icon",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Standard(BaseMaterial),
    Custom { base: BaseMaterial },
}

impl From<&serde_json::Value> for Material {
    fn from(style: &serde_json::Value) -> Self {
        let material = style["material"].as_str().unwrap_or_default();
        if material == "custom" {
            Self::Custom {
                base: BaseMaterial::parse(
                    style["base_material"].as_str().unwrap_or_default(),
                    style,
                ),
            }
        } else {
            Self::Standard(BaseMaterial::parse(material, style))
        }
    }
}

/// Bundled print paths are single filenames relative to the portable app.
pub fn print_path(raw: &str) -> Option<std::path::PathBuf> {
    let name = raw.strip_prefix("print://")?;
    let stem = name.strip_suffix(".png")?;
    if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let dir = std::env::var_os("KEYCAP_PRINT_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.join("assets/prints")))?;
    Some(dir.join(name))
}

impl Material {
    pub fn base(self) -> BaseMaterial {
        match self {
            Self::Standard(base) | Self::Custom { base } => base,
        }
    }
    pub fn physics(self) -> PhysicsMaterial {
        static FINISHES: std::sync::LazyLock<std::collections::BTreeMap<String, PhysicsMaterial>> =
            std::sync::LazyLock::new(|| {
                serde_json::from_str(include_str!("../data/physics_materials.json"))
                    .expect("valid bundled physics materials")
            });
        let base = self.base();
        let name = match base {
            BaseMaterial::Special(SpecialKind::Jelly) => "special_jelly",
            BaseMaterial::Special(SpecialKind::Yarn) => "special_yarn",
            BaseMaterial::Special(SpecialKind::Lace) => "special_lace",
            other => other.id(),
        };
        let mut response = FINISHES[name];
        if let BaseMaterial::Special(kind) = base {
            response.kind = kind;
        }
        response
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
pub struct PhysicsMaterial {
    pub density: f32,
    pub restitution: f32,
    pub friction: f32,
    pub softness: f32,
    #[serde(skip)]
    pub kind: SpecialKind,
}

impl PhysicsMaterial {
    pub fn pair_restitution(self, other: Self) -> f32 {
        use SpecialKind::*;
        match (self.kind, other.kind) {
            (Yarn | Lace, _) | (_, Yarn | Lace) => self.restitution.min(other.restitution),
            (Jelly, _) | (_, Jelly) => self.restitution.max(other.restitution),
            _ => (self.restitution + other.restitution) * 0.5,
        }
    }
}

impl Default for PhysicsMaterial {
    fn default() -> Self {
        Material::Standard(BaseMaterial::Opaque).physics()
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;
    #[test]
    fn custom_caps_keep_their_base_contact_response() {
        for id in [
            "opaque",
            "frosted",
            "ice",
            "metal",
            "ceramic",
            "wood",
            "special",
            "icon",
            "special_jelly",
            "special_yarn",
            "special_lace",
        ] {
            let base = BaseMaterial::parse(
                id.split('_').next().unwrap(),
                &serde_json::json!({"id": id}),
            );
            let standard = Material::Standard(base).physics();
            assert_eq!(standard, Material::Custom { base }.physics());
            match id {
                "special_jelly" => {
                    assert!(standard.kind == SpecialKind::Jelly && standard.restitution > 0.6)
                }
                "special_yarn" => assert!(
                    standard.kind == SpecialKind::Yarn
                        && standard.softness > 0.9
                        && standard.restitution < 0.03
                ),
                "special_lace" => assert!(
                    standard.kind == SpecialKind::Lace
                        && standard.density < 0.2
                        && standard.softness > 0.95
                ),
                _ => assert_eq!(standard, PhysicsMaterial::default()),
            }
        }
    }
}
