//! Bundled open-source icon packs (gzip-compressed JSON, decoded on first use).

use serde::Deserialize;
use std::io::Read;
use std::sync::OnceLock;

pub struct Pack {
    pub name: &'static str,
    data: &'static [u8],
    art: Art,
    icons: OnceLock<Vec<LibraryIcon>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LibraryIcon {
    pub name: String,
    pub svg: String,
}

#[derive(Deserialize)]
struct PackFile {
    icons: Vec<LibraryIcon>,
}

/// How a pack's shapes are drawn. The packs store bare shapes, so attributes that
/// the originals keep on the `<svg>` element have to be put back.
#[derive(Clone, Copy)]
enum Art {
    /// Filled shapes, the SVG default.
    Solid,
    /// Shapes name their own fill or stroke; anything unnamed stays empty.
    Explicit,
    /// Two-pixel round line art.
    Line,
}

impl Art {
    fn restore(self, icon: LibraryIcon) -> LibraryIcon {
        let attributes = match self {
            // Tabler mixes both kinds and tells them apart by name.
            Art::Line if !icon.name.starts_with("filled / ") => {
                r#"<svg fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round""#
            }
            Art::Explicit => r#"<svg fill="none""#,
            _ => "<svg",
        };
        // Ink is always black on the label.
        LibraryIcon { svg: icon.svg.replacen("<svg", attributes, 1).replace("currentColor", "#000"), ..icon }
    }
}

macro_rules! pack {
    ($name:literal, $file:literal, $art:ident) => {
        Pack { name: $name, art: Art::$art, data: include_bytes!(concat!("../../assets/icons/", $file, ".json.gz")), icons: OnceLock::new() }
    };
}

pub static PACKS: [Pack; 13] = [
    pack!("Lucide", "lucide-icons", Line),
    pack!("Tabler", "tabler-icons", Line),
    pack!("Feather", "feather-icons", Line),
    pack!("Remix", "remix-icons", Solid),
    pack!("Boxicons", "boxicons", Solid),
    pack!("Font Awesome Solid", "font-awesome-solid", Solid),
    pack!("Font Awesome Regular", "font-awesome-regular", Solid),
    pack!("Font Awesome Brands", "font-awesome-brands", Solid),
    pack!("Octicons", "octicons", Solid),
    pack!("Coolicons", "coolicons", Explicit),
    pack!("Icon Brew", "icon-brew", Explicit),
    pack!("RPG Awesome", "rpg-awesome", Solid),
    pack!("Simple Icons", "simple-icons", Solid),
];

impl Pack {
    pub fn icons(&self) -> &[LibraryIcon] {
        self.icons.get_or_init(|| {
            let mut json = Vec::new();
            let parsed = flate2::read::GzDecoder::new(self.data)
                .read_to_end(&mut json)
                .map_err(|e| e.to_string())
                .and_then(|_| serde_json::from_slice::<PackFile>(&json).map_err(|e| e.to_string()));
            match parsed {
                Ok(file) => file.icons.into_iter().map(|icon| self.art.restore(icon)).collect(),
                Err(e) => {
                    eprintln!("icon pack {} is unreadable: {e}", self.name);
                    Vec::new()
                }
            }
        })
    }

    /// Case-insensitive search over icon names; all words must match.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&LibraryIcon> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.icons()
            .iter()
            .filter(|icon| {
                let name = icon.name.to_lowercase();
                words.iter().all(|w| name.contains(w))
            })
            .take(limit)
            .collect()
    }
}

/// Searches one pack, or all of them, listing the closest names first.
pub fn search(pack: Option<usize>, query: &str, limit: usize) -> Vec<&'static LibraryIcon> {
    let packs = match pack {
        Some(i) => &PACKS[i..=i],
        // Without a query there is nothing to rank; browse the first pack.
        None if query.trim().is_empty() => &PACKS[..1],
        None => &PACKS[..],
    };
    let query = query.trim().to_lowercase();
    let mut hits: Vec<&LibraryIcon> = packs.iter().flat_map(|p| p.search(&query, usize::MAX)).collect();
    if !query.is_empty() {
        hits.sort_by_cached_key(|icon| {
            // Some packs prefix names with a category, e.g. "outline / heart".
            let name = icon.name.rsplit(" / ").next().unwrap_or_default().to_lowercase();
            (name != query, !name.starts_with(&query), name.len())
        });
    }
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_pack_loads_and_renders() {
        for pack in &super::PACKS {
            let icons = pack.icons();
            assert!(icons.len() > 100, "{} has {} icons", pack.name, icons.len());
            crate::render::parse_svg(&icons[0].svg).unwrap_or_else(|e| panic!("{}: {e}", pack.name));
        }
        assert!(!super::PACKS[0].search("arrow right", 5).is_empty());
        // Line art must not turn into solid blobs: a chevron is mostly paper.
        for i in [0, 1, 2] {
            let chevron = super::search(Some(i), "chevron down", 1)[0];
            let bitmap = crate::render::icon_bitmap(&crate::render::parse_svg(&chevron.svg).unwrap(), 48);
            let ink = bitmap.ink.iter().filter(|p| **p).count();
            assert!((50..200).contains(&ink), "{}: {ink} dots", super::PACKS[i].name);
        }
        let hits = super::search(None, "heart", 50);
        assert!(hits.len() == 50 && hits[0].name.eq_ignore_ascii_case("heart"));
    }
}
