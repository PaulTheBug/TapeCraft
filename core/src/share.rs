//! Labels as links: `https://paulthebug.github.io/tape#<data>`.
//!
//! The whole label travels in the link (its file format, deflated, base64url).
//! Android opens the app for this address (see its `assetlinks.json`); browsers
//! never send the part after `#`, so the web server does not see the label. The
//! page there hands over to the app through `tapecraft://label/<data>`. Anyone can craft such a link, so reading one is
//! bounded in size and goes through the same validation as a file.

use crate::label::{self, Label};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use std::io::{Read, Write};

const PREFIX: &str = "https://paulthebug.github.io/tape#";
const APP_PREFIX: &str = "tapecraft://label/";
/// Longer links get cut off or refused by messengers.
const MAX_LINK: usize = 16_000;

pub fn to_link(label: &Label) -> Result<String, String> {
    let json = label::serialize(label)?;
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    let data = encoder.finish().map_err(|e| e.to_string())?;
    let link = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(data));
    if link.len() > MAX_LINK {
        return Err("This label is too large for a link, probably because of its icons. Share it as a file instead.".into());
    }
    Ok(link)
}

/// Reads the first label link in `text`, which may be a whole pasted message.
pub fn from_text(text: &str) -> Result<Label, String> {
    let start = [PREFIX, APP_PREFIX]
        .iter()
        .filter_map(|prefix| Some((text.find(prefix)?, prefix.len())))
        .min()
        .map(|(at, len)| at + len)
        .ok_or("There is no TapeCraft link in this text.")?;
    let data = &text[start..];
    let end = data.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or(data.len());
    let damaged = |_| "This TapeCraft link is incomplete or damaged. Ask for it again.".to_string();
    if end > MAX_LINK {
        return Err("This TapeCraft link is too long.".into());
    }
    let packed = URL_SAFE_NO_PAD.decode(&data[..end]).map_err(|_| damaged(()))?;
    let mut json = String::new();
    // One byte over the limit is enough for `parse` to refuse it.
    DeflateDecoder::new(&packed[..]).take(label::MAX_FILE_BYTES as u64 + 1).read_to_string(&mut json).map_err(|_| damaged(()))?;
    label::parse(&json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label::Mode;

    fn pack(content: &[u8]) -> String {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(content).unwrap();
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(encoder.finish().unwrap()))
    }

    #[test]
    fn links_keep_the_whole_label() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2"/></svg>"#;
        let text = Label { line1: "Müller 😀 {1} [SVG 1]".into(), line2: "→".into(), two_lines: true, custom_icon_svgs: vec![svg.into()], ..Label::default() };
        let qr = Label { mode: Mode::Qr, barcode: "BOX 1".into(), ..Label::default() };
        for label in [text, qr] {
            let link = to_link(&label).unwrap();
            assert!(link.len() < 700, "{}", link.len());
            assert_eq!(from_text(&link).unwrap(), label);
            assert_eq!(from_text(&format!("Hi! “Tea”:\n{link}\nBye")).unwrap(), label);
            assert_eq!(from_text(&format!("({link}).")).unwrap(), label);
            assert_eq!(from_text(&link.replace(PREFIX, APP_PREFIX)).unwrap(), label);
        }
    }

    #[test]
    fn bad_links_are_refused() {
        let link = to_link(&Label::default()).unwrap();
        for text in ["", "https://example.org", PREFIX, &link[..link.len() / 2]] {
            assert!(from_text(text).is_err(), "{text}");
        }
        assert!(from_text(&pack(b"{}")).is_err());
        assert!(from_text(&pack(&[0xff, 0xfe])).is_err());
        // Two megabytes that deflate to almost nothing.
        assert!(from_text(&pack(&vec![b' '; 2_000_000])).unwrap_err().contains("1 MB"));
    }

    #[test]
    fn oversized_labels_are_not_linked() {
        let noise: String = (0..30_000u64).map(|i| char::from(b'a' + (i.wrapping_mul(i).wrapping_mul(2_654_435_761) >> 13) as u8 % 26)).collect();
        let label = Label { custom_icon_svgs: vec![noise], ..Label::default() };
        assert!(to_link(&label).unwrap_err().contains("file"));
    }
}
