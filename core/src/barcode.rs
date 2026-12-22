//! Spec-valid Code 128 (subset B) encoder and QR codes small enough for the print head.

use crate::protocol::HEAD_PX;
use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};

/// Bar/space widths for symbol values 0–106 (106 = stop), starting with a bar.
const PATTERNS: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213",
    "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221", "223211", "221132",
    "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212", "322112", "322211",
    "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313",
    "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331",
    "231131", "213113", "213311", "213131", "311123", "311321", "331121", "312113", "312311", "332111",
    "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214",
    "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111",
    "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141",
    "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311", "113141",
    "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];
const START_B: usize = 104;
const STOP: usize = 106;
const QUIET_MODULES: usize = 10;

fn encodable(c: &char) -> bool {
    (' '..='~').contains(c)
}

/// The distinct characters of `input` that [`code128b`] has to drop.
pub fn unsupported(input: &str) -> Vec<char> {
    let mut dropped = Vec::new();
    for c in input.chars().filter(|c| !encodable(c)) {
        if !dropped.contains(&c) {
            dropped.push(c);
        }
    }
    dropped
}

/// The only QR version (21 modules) that fits on the head at one dot per module
/// with the 4-module quiet zone the standard asks for.
const QR_VERSION: u8 = 1;
const QR_QUIET: usize = 4;

/// Encodes text as a QR code with the best error correction that fits: modules
/// row by row at head height, quiet zone included, and the width.
pub fn qr(input: &str) -> Result<(Vec<bool>, usize), String> {
    let segments = QrSegment::make_segments(input);
    let version = Version::new(QR_VERSION);
    let code = QrCode::encode_segments_advanced(&segments, QrCodeEcc::Low, version, version, None, true)
        .map_err(|_| "This is too long for a QR code on this tape. It holds 17 characters, 25 capitals and digits (A-Z 0-9 $%*+-./:) or 41 digits.".to_string())?;
    let size = code.size() as usize;
    let width = size + 2 * QR_QUIET;
    let top = (HEAD_PX - size) / 2;
    let module = |x: usize, y: usize| code.get_module(x as i32 - QR_QUIET as i32, y as i32 - top as i32);
    Ok(((0..HEAD_PX).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| module(x, y)).collect(), width))
}

/// Encodes printable ASCII (other characters are dropped) as modules, `true` = bar.
pub fn code128b(input: &str) -> Vec<bool> {
    let mut values = vec![START_B];
    values.extend(input.chars().filter(encodable).map(|c| c as usize - 32));
    let checksum = values.iter().enumerate().map(|(i, &v)| v * i.max(1)).sum::<usize>() % 103;
    values.extend([checksum, STOP]);

    let mut modules = vec![false; QUIET_MODULES];
    for value in values {
        for (element, width) in PATTERNS[value].bytes().enumerate() {
            modules.extend(std::iter::repeat_n(element % 2 == 0, (width - b'0') as usize));
        }
    }
    modules.extend(std::iter::repeat_n(false, QUIET_MODULES));
    modules
}

#[cfg(test)]
mod tests {
    #[test]
    fn known_checksum_and_length() {
        // "PJJ123C" — a textbook example: checksum value 55.
        let modules = super::code128b("PJJ123C");
        assert_eq!(modules.len(), 10 + 11 * (1 + 7 + 1) + 13 + 10);
        let checksum_start = 10 + 11 * 8;
        let bits: String = modules[checksum_start..checksum_start + 11].iter().map(|&b| if b { '1' } else { '0' }).collect();
        // Pattern 55 = "311321" -> 11101000110
        assert_eq!(bits, "11101000110");
    }

    #[test]
    fn dropped_characters_are_named_once() {
        assert_eq!(super::unsupported("Müller & Söhne ü"), ['ü', 'ö']);
        assert!(super::unsupported("PJJ123C ~").is_empty());
    }

    #[test]
    fn qr_codes_keep_their_quiet_zone() {
        let (ink, w) = super::qr("Müller 12").unwrap();
        assert_eq!((w, ink.len()), (29, 29 * super::HEAD_PX));
        let inked = |x: usize, y: usize| ink[y * w + x];
        assert!((0..super::HEAD_PX).all(|y| (0..4).chain(25..29).all(|x| !inked(x, y))));
        assert!((0..w).all(|x| (0..4).chain(25..30).all(|y| !inked(x, y))));
        // Top edge of the first finder pattern.
        assert!((4..11).all(|x| inked(x, 4)) && !inked(11, 4));
    }

    #[test]
    fn qr_capacity_is_enforced() {
        assert!(super::qr(&"a".repeat(17)).is_ok() && super::qr(&"a".repeat(18)).is_err());
        assert!(super::qr(&"A".repeat(25)).is_ok() && super::qr(&"A".repeat(26)).is_err());
        assert!(super::qr(&"1".repeat(41)).is_ok() && super::qr(&"1".repeat(42)).is_err());
    }
}
