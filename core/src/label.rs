//! The label document: what the user designs, saves, shares and prints.
//!
//! The JSON shape is the `tapecraft-label` v1 file format of the previous
//! TapeCraft app, so existing `.tapecraft.json` files keep working both ways.

use crate::barcode;
use serde::{Deserialize, Serialize};

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $label:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        $(#[$meta])*
        pub enum $name { $($variant),+ }

        impl $name {
            #[allow(dead_code)]
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn label(self) -> &'static str {
                match self { $($name::$variant => $label),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.label())
            }
        }
    };
}

choice!(FontSize { XS => "XS", S => "S", M => "M", L => "L", XL => "XL" });

choice!(
    #[serde(rename_all = "camelCase")]
    FontFamily {
        Condensed => "Condensed",
        Grotesk => "Grotesk",
        Mono => "Mono",
        Display => "Display",
        Script => "Script",
        Roboto => "Roboto",
        RobotoCondensed => "Roboto Condensed",
        Lato => "Lato",
        Montserrat => "Montserrat",
        OpenSans => "Open Sans",
        Merriweather => "Merriweather",
    }
);

choice!(
    #[serde(rename_all = "camelCase")]
    Frame {
        None => "None",
        Rectangle => "Rectangle",
        Rounded => "Rounded",
        Double => "Double line",
        Oval => "Oval",
        Dashed => "Dashed",
        Dotted => "Dotted",
        TopBottom => "Top and bottom",
        Underline => "Bottom bar",
        Corners => "Corners",
        Brackets => "Brackets",
        Ticket => "Ticket",
        Scallop => "Scalloped",
        Banner => "Banner",
        Badge => "Badge",
        Zigzag => "Zigzag",
    }
);

choice!(#[serde(rename_all = "lowercase")] Align { Left => "Left", Center => "Center", Right => "Right" });

choice!(#[serde(rename_all = "lowercase")] Mode { Text => "Text", Barcode => "Barcode", Qr => "QR code" });

impl Mode {
    /// Whether the label shows [`Label::barcode`] instead of its text lines.
    pub fn is_code(self) -> bool {
        self != Mode::Text
    }
}

choice!(
    #[serde(rename_all = "lowercase")]
    Tape {
        White => "White",
        Clear => "Clear",
        Yellow => "Yellow",
        Red => "Red",
        Green => "Green",
        Blue => "Blue",
        Silver => "Silver",
    }
);

pub const MAX_PADDING: u8 = 6;
pub const MAX_SVG_BYTES: usize = 256_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub line1: String,
    pub line2: String,
    pub two_lines: bool,
    pub font: FontSize,
    pub font_family: FontFamily,
    pub bold: bool,
    pub underline: bool,
    pub outline: bool,
    pub invert: bool,
    pub frame: Frame,
    pub align: Align,
    pub tape: Tape,
    pub mode: Mode,
    /// Content of the barcode or QR code.
    pub barcode: String,
    /// Prefix symbol (e.g. "★") placed before line 1.
    pub icon: String,
    /// Custom SVG icons; referenced inline as `[SVG n]`, unreferenced ones prefix line 1.
    #[serde(default)]
    pub custom_icon_svgs: Vec<String>,
    /// Legacy single-icon field of early v1 files; always written empty.
    #[serde(default, skip_deserializing)]
    pub custom_icon_svg: String,
    pub date: bool,
    pub padding: u8,
}

impl Default for Label {
    fn default() -> Self {
        Self {
            line1: String::new(),
            line2: String::new(),
            two_lines: false,
            font: FontSize::XL,
            font_family: FontFamily::Condensed,
            bold: true,
            underline: false,
            outline: false,
            invert: false,
            frame: Frame::None,
            align: Align::Center,
            tape: Tape::White,
            mode: Mode::Text,
            barcode: String::new(),
            icon: String::new(),
            custom_icon_svgs: Vec::new(),
            custom_icon_svg: String::new(),
            date: false,
            padding: 1,
        }
    }
}

impl Label {
    /// Short human description used for history entries.
    pub fn summary(&self) -> String {
        let text = match self.mode {
            Mode::Barcode => format!("▮ {}", self.barcode),
            Mode::Qr => format!("▦ {}", self.barcode),
            Mode::Text if self.two_lines && !self.line2.is_empty() => {
                format!("{} / {}", self.line1, self.line2)
            }
            Mode::Text => self.line1.clone(),
        };
        let text = text.trim();
        if text.is_empty() { "(empty)".into() } else { text.chars().take(40).collect() }
    }

    /// Why this label cannot be printed at all.
    pub fn check(&self) -> Result<(), String> {
        match self.mode {
            Mode::Qr if self.barcode.is_empty() => Err("Enter the text for the QR code.".into()),
            Mode::Qr => barcode::qr(&self.barcode).map(|_| ()),
            Mode::Text | Mode::Barcode => Ok(()),
        }
    }

    /// How the printed label differs from what was typed, if it does.
    pub fn warning(&self) -> Option<String> {
        let dropped = match self.mode {
            Mode::Barcode => barcode::unsupported(&self.barcode),
            Mode::Text | Mode::Qr => return None,
        };
        let list: Vec<String> = dropped.iter().map(|c| if c.is_control() { "line break or tab".into() } else { format!("“{c}”") }).collect();
        (!list.is_empty()).then(|| format!("Barcodes cannot contain {}, so it is left out. A QR code can.", list.join(", ")))
    }

    /// A file-system-safe `<summary>.tapecraft.json` name for saving or sharing.
    pub fn file_name(&self) -> String {
        let name: String = self.summary().chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let name = name.trim_matches('_');
        let name: String = if name.is_empty() { "label".into() } else { name.chars().take(40).collect() };
        format!("{name}.{FILE_EXTENSION}")
    }
}

const FILE_FORMAT: &str = "tapecraft-label";
const FILE_VERSION: u32 = 1;
pub const MAX_FILE_BYTES: usize = 1_000_000;
pub const FILE_EXTENSION: &str = "tapecraft.json";

#[derive(Serialize, Deserialize)]
struct LabelFile<L> {
    format: String,
    version: u32,
    label: L,
}

/// Deserialization shape that still accepts the legacy single-icon field.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LabelIn {
    #[serde(flatten)]
    label: Label,
    #[serde(default)]
    custom_icon_svg: String,
}

pub fn serialize(label: &Label) -> Result<String, String> {
    let file = LabelFile { format: FILE_FORMAT.into(), version: FILE_VERSION, label };
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    if json.len() > MAX_FILE_BYTES {
        return Err("This label is too large to share as a TapeCraft file.".into());
    }
    Ok(json)
}

pub fn parse(source: &str) -> Result<Label, String> {
    if source.len() > MAX_FILE_BYTES {
        return Err("The label file exceeds the 1 MB size limit.".into());
    }
    let file: LabelFile<serde_json::Value> =
        serde_json::from_str(source).map_err(|_| "This is not a valid TapeCraft label file.".to_string())?;
    if file.format != FILE_FORMAT || file.version != FILE_VERSION {
        return Err("This is not a TapeCraft label file (or it is from a newer version).".into());
    }
    let LabelIn { mut label, custom_icon_svg } = serde_json::from_value(file.label)
        .map_err(|e| format!("The label file contains invalid settings: {e}"))?;

    let limits = [(&label.line1, "line1", 2048), (&label.line2, "line2", 2048), (&label.barcode, "barcode", 4096), (&label.icon, "icon", 64)];
    for (value, name, max) in limits {
        if value.chars().count() > max {
            return Err(format!("The label file has an oversized \"{name}\" value."));
        }
    }
    if label.padding > MAX_PADDING {
        return Err("The label file contains an invalid padding value.".into());
    }
    if !custom_icon_svg.is_empty() {
        label.custom_icon_svgs.insert(0, custom_icon_svg);
    }
    for svg in &label.custom_icon_svgs {
        crate::render::parse_svg(svg)?;
    }
    Ok(label)
}

pub struct Template {
    pub name: &'static str,
    pub icon: &'static str,
    pub apply: fn(&mut Label),
}

fn text(l: &mut Label, line1: &str, line2: &str, font: FontSize, bold: bool, align: Align) {
    l.mode = Mode::Text;
    l.line1 = line1.into();
    l.line2 = line2.into();
    l.two_lines = !line2.is_empty();
    l.font = font;
    l.bold = bold;
    l.align = align;
    l.invert = false;
    l.icon.clear();
    l.date = false;
}

pub const TEMPLATES: &[Template] = &[
    Template { name: "Name badge", icon: "id_card", apply: |l| text(l, "HELLO", "my name is", FontSize::M, true, Align::Center) },
    Template { name: "File folder", icon: "folder", apply: |l| text(l, "TAXES 2026", "", FontSize::L, true, Align::Center) },
    Template { name: "Cable", icon: "plug", apply: |l| { text(l, "HDMI", "living room TV", FontSize::M, true, Align::Left); l.icon = "→".into(); } },
    Template { name: "Pantry jar", icon: "archive", apply: |l| text(l, "FLOUR", "", FontSize::L, true, Align::Center) },
    Template { name: "Fragile", icon: "alert", apply: |l| { text(l, "FRAGILE", "", FontSize::L, true, Align::Center); l.invert = true; } },
    Template { name: "Opened on", icon: "calendar", apply: |l| { text(l, "OPENED", "", FontSize::M, true, Align::Center); l.date = true; } },
    Template { name: "Address", icon: "mail", apply: |l| text(l, "J. DOE", "123 MAIN ST", FontSize::S, false, Align::Left) },
    Template { name: "Barcode", icon: "barcode", apply: |l| { l.mode = Mode::Barcode; l.barcode = "TAPECRAFT-200B".into(); } },
];

pub const SYMBOLS: &[&str] = &["★", "♥", "✓", "→", "●", "⚡", "☂", "✿", "✱", "☎", "✉", "⌂", "♻", "⚠", "✂", "♪"];

pub const EMOJIS: &[&str] = &[
    "😀", "😃", "😄", "😁", "😆", "😅", "😂", "🙂", "🙃", "😉", "😊", "😍", "🥰", "😎", "🤓",
    "🥳", "😴", "😷", "😢", "😡", "👻", "💀", "👍", "👎", "👏", "🙌", "🙏", "💪", "👋", "🤝",
    "👀", "👶", "🐶", "🐱", "🐭", "🐹", "🐰", "🦊", "🐻", "🐼", "🐨", "🐯", "🦁", "🐸", "🐵",
    "🐔", "🐧", "🐦", "🦋", "🐝", "🐞", "🐢", "🐬", "🐳", "🐟", "🍎", "🍐", "🍊", "🍋", "🍌",
    "🍉", "🍇", "🍓", "🫐", "🍒", "🍑", "🍍", "🥑", "🍕", "🍔", "🍟", "🌭", "🍿", "🍩", "🍪",
    "🎂", "☕", "❤️", "💛", "💚", "💙", "💜", "🖤", "🤍", "⭐", "🌟", "✨", "🔥", "💧", "🌈",
    "☀️", "🌙", "⚡", "☁️", "❄️", "🎉", "🎁", "🎈", "🎀", "🏠", "🏢", "🚗", "🚕", "🚌", "🚲",
    "✈️", "🚀", "⚽", "🏀", "🎾", "🎮", "📱", "💻", "📷", "🔑", "🔒", "📦", "📚", "✏️", "🖊️",
    "📌", "📎", "✅", "❌", "⚠️", "☎️", "♻️", "💡", "🔔", "🏷️",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_reads_legacy_files() {
        let mut label = Label { line1: "Hallo".into(), frame: Frame::TopBottom, font_family: FontFamily::OpenSans, ..Label::default() };
        label.custom_icon_svgs.push(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="1" height="1"/></svg>"#.into());
        let json = serialize(&label).unwrap();
        assert!(json.contains("\"topBottom\"") && json.contains("\"openSans\"") && json.contains("\"customIconSvg\": \"\""));
        assert_eq!(parse(&json).unwrap(), label);

        let legacy = json.replace("\"customIconSvg\": \"\"", &format!("\"customIconSvg\": {:?}", label.custom_icon_svgs[0]));
        assert_eq!(parse(&legacy).unwrap().custom_icon_svgs.len(), 2);
    }

    #[test]
    fn rejects_invalid_files() {
        let json = serialize(&Label::default()).unwrap();
        assert!(parse(&json.replace("\"padding\": 1", "\"padding\": 9")).is_err());
        assert!(parse(&json.replace("\"white\"", "\"purple\"")).is_err());
        assert!(parse(&json.replace("tapecraft-label", "other")).is_err());
        assert!(parse("{").is_err());
    }
}
