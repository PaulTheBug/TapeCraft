//! Embedded label fonts and per-character fallback (family → symbols → emoji).

use crate::label::FontFamily;
use ab_glyph::{Font, FontRef, GlyphId};
use std::sync::LazyLock;

macro_rules! font {
    ($file:literal) => {
        FontRef::try_from_slice(include_bytes!(concat!("../../assets/fonts/", $file, ".ttf"))).expect($file)
    };
}

pub struct Fonts {
    families: Vec<(FontFamily, FontRef<'static>, FontRef<'static>)>,
    fallbacks: Vec<FontRef<'static>>,
}

pub static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    use FontFamily::*;
    let display = || font!("display-regular");
    Fonts {
        families: vec![
            (Condensed, font!("condensed-regular"), font!("condensed-bold")),
            (Grotesk, font!("grotesk-regular"), font!("grotesk-bold")),
            (Mono, font!("mono-regular"), font!("mono-bold")),
            (Display, display(), display()),
            (Script, font!("script-regular"), font!("script-bold")),
            (Roboto, font!("roboto-regular"), font!("roboto-bold")),
            (RobotoCondensed, font!("roboto-condensed-regular"), font!("roboto-condensed-bold")),
            (Lato, font!("lato-regular"), font!("lato-bold")),
            (Montserrat, font!("montserrat-regular"), font!("montserrat-bold")),
            (OpenSans, font!("open-sans-regular"), font!("open-sans-bold")),
            (Merriweather, font!("merriweather-regular"), font!("merriweather-bold")),
        ],
        fallbacks: EMBEDDED_FALLBACKS.iter().map(|bytes| FontRef::try_from_slice(bytes).expect("fallback font")).collect(),
    }
});

/// Symbol and emoji fonts, also registered with the UI so pickers show the same glyphs.
pub const EMBEDDED_FALLBACKS: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/symbols.ttf"),
    include_bytes!("../../assets/fonts/emoji-0.ttf"),
    include_bytes!("../../assets/fonts/emoji-1.ttf"),
    include_bytes!("../../assets/fonts/emoji-2.ttf"),
    include_bytes!("../../assets/fonts/emoji-3.ttf"),
    include_bytes!("../../assets/fonts/emoji-4.ttf"),
    include_bytes!("../../assets/fonts/emoji-5.ttf"),
    include_bytes!("../../assets/fonts/emoji-6.ttf"),
    include_bytes!("../../assets/fonts/emoji-7.ttf"),
    include_bytes!("../../assets/fonts/emoji-8.ttf"),
    include_bytes!("../../assets/fonts/emoji-9.ttf"),
    include_bytes!("../../assets/fonts/emoji-10.ttf"),
];

impl Fonts {
    pub fn primary(&self, family: FontFamily, bold: bool) -> &FontRef<'static> {
        let (_, regular, bold_face) = self.families.iter().find(|(f, ..)| *f == family).expect("all families embedded");
        if bold { bold_face } else { regular }
    }

    /// Resolves the face that can draw `c`; `None` for invisible characters.
    pub fn resolve<'a>(&'a self, primary: &'a FontRef<'static>, c: char) -> Option<(&'a FontRef<'static>, GlyphId)> {
        if matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{200D}') {
            return None;
        }
        std::iter::once(primary)
            .chain(&self.fallbacks)
            .map(|font| (font, font.glyph_id(c)))
            .find(|(_, id)| id.0 != 0)
            .or(Some((primary, primary.glyph_id(c))))
    }
}
