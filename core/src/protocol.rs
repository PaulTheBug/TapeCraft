//! DYMO LetraTag LT-200B wire protocol (BLE GATT).
//!
//! Byte-compatible port of the reverse-engineered `dymo_bluetooth` engine:
//! a print job is a directive stream (`ESC s`, `ESC D`, `ESC E`, `ESC A`, `ESC Q`)
//! wrapped in a 9-byte header and split into indexed 500-byte chunks.

use uuid::{uuid, Uuid};

pub const SERVICE_UUID: Uuid = uuid!("be3dd650-2b3d-42f1-99c1-f0f749dd0678");
pub const PRINT_REQUEST_UUID: Uuid = uuid!("be3dd651-2b3d-42f1-99c1-f0f749dd0678");
pub const PRINT_REPLY_UUID: Uuid = uuid!("be3dd652-2b3d-42f1-99c1-f0f749dd0678");

/// Height of the print head in dots.
pub const HEAD_PX: usize = 30;
/// Longest label (in dots, after stretching) the printer accepts.
pub const MAX_LABEL_DOTS: usize = 8000;

const BYTES_PER_COLUMN: usize = HEAD_PX.div_ceil(8);
const CHUNK_SIZE: usize = 500;
const MAGIC: [u8; 2] = [18, 52];
const ESC: u8 = 27;

/// Printer status reported after a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintResult {
    Success,
    SuccessLowBattery,
    Failed(u8),
    Cancelled,
    LowBattery,
    NoCassette,
}

impl PrintResult {
    /// Parses a reply notification (`ESC R <code>`). `Ok(None)` is the interim
    /// "printing" reply the printer sends before the final status.
    pub fn parse(data: &[u8], first_reply: bool) -> Result<Option<Self>, String> {
        let [ESC, b'R', code, ..] = *data else {
            return Err(format!("unexpected printer reply {data:?}"));
        };
        Ok(match code {
            0 | 1 if first_reply => None,
            0 | 1 => Some(Self::Success),
            3 => Some(Self::SuccessLowBattery),
            4 => Some(Self::Cancelled),
            6 => Some(Self::LowBattery),
            7 => Some(Self::NoCassette),
            other => Some(Self::Failed(other)),
        })
    }
}

/// Packs a 1-bit image (`w` columns × `HEAD_PX` rows, row-major, `true` = ink)
/// into the printer's column layout, repeating every column `stretch` times.
///
/// Each column is 4 bytes; the first head dot sits on the second bit, matching
/// the vendor app.
pub fn pack_columns(pixels: &[bool], w: usize, stretch: usize) -> Result<Vec<u8>, String> {
    assert_eq!(pixels.len(), w * HEAD_PX, "bitmap must be {HEAD_PX} dots tall");
    let stretch = stretch.max(1);
    if w * stretch > MAX_LABEL_DOTS {
        return Err(format!(
            "Label is too long ({} dots, the printer accepts at most {MAX_LABEL_DOTS}).",
            w * stretch
        ));
    }
    let mut out = Vec::with_capacity(w * stretch * BYTES_PER_COLUMN);
    for x in 0..w {
        let mut column = [0u8; BYTES_PER_COLUMN];
        for y in 0..HEAD_PX {
            if pixels[y * w + x] {
                let bit = y + 1;
                column[BYTES_PER_COLUMN - 1 - bit / 8] |= 1 << (7 - bit % 8);
            }
        }
        for _ in 0..stretch {
            out.extend_from_slice(&column);
        }
    }
    Ok(out)
}

/// Builds the GATT writes for a print job from packed column data.
pub fn print_job(columns: &[u8]) -> Vec<Vec<u8>> {
    let width = (columns.len() / BYTES_PER_COLUMN) as u32;
    let mut payload = vec![ESC, b's', 154, 2, 0, 0, ESC, b'D', 1, 2];
    payload.extend_from_slice(&width.to_le_bytes());
    payload.extend_from_slice(&32u32.to_le_bytes());
    payload.extend_from_slice(columns);
    payload.extend_from_slice(&[ESC, b'E', ESC, b'A', ESC, b'Q']);

    let mut header = vec![255, 240, MAGIC[0], MAGIC[1]];
    header.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    let checksum = header.iter().map(|&b| b as u32).sum::<u32>() as u8;
    header.push(checksum);

    let mut writes = vec![header];
    let chunk_count = payload.len().div_ceil(CHUNK_SIZE);
    for (index, chunk) in payload.chunks(CHUNK_SIZE).enumerate() {
        // The vendor app skips chunk index 27; the printer expects the same.
        let mut write = vec![if index >= 27 { index + 1 } else { index } as u8];
        write.extend_from_slice(chunk);
        if index + 1 == chunk_count {
            write.extend_from_slice(&MAGIC);
        }
        writes.push(write);
    }
    writes
}

/// Espressif OUI blocks known to be used by the LT-200B.
pub fn is_espressif(address: &str) -> bool {
    let Ok(mac) = u64::from_str_radix(&address.replace(':', ""), 16) else {
        return false;
    };
    [0x58CF79u64, 0xDC5475, 0x348518].contains(&(mac >> 24))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_first_dot_on_second_bit() {
        let mut px = vec![false; HEAD_PX];
        px[0] = true; // y=0 -> bit index 1 -> last byte, mask 0x40
        px[29] = true; // y=29 -> bit 30 -> byte 0, mask 0x02
        assert_eq!(pack_columns(&px, 1, 1).unwrap(), vec![0x02, 0, 0, 0x40]);
        assert_eq!(pack_columns(&px, 1, 2).unwrap().len(), 8);
    }

    #[test]
    fn rejects_overlong_labels() {
        assert!(pack_columns(&vec![false; 4001 * HEAD_PX], 4001, 2).is_err());
    }

    #[test]
    fn job_matches_reference_engine() {
        // Reference bytes produced by the Python engine for a blank 2-column canvas.
        let writes = print_job(&[0u8; 8]);
        let payload_len = 6 + 12 + 8 + 6;
        assert_eq!(writes[0], vec![255, 240, 18, 52, payload_len, 0, 0, 0, (255 + 240 + 18 + 52 + payload_len as u32) as u8]);
        assert_eq!(writes.len(), 2);
        let body = &writes[1];
        assert_eq!(body[0], 0);
        assert_eq!(&body[1..11], &[27, b's', 154, 2, 0, 0, 27, b'D', 1, 2]);
        assert_eq!(&body[11..19], &[2, 0, 0, 0, 32, 0, 0, 0]);
        assert_eq!(&body[body.len() - 8..], &[27, b'E', 27, b'A', 27, b'Q', 18, 52]);
    }

    #[test]
    fn chunk_indices_skip_27() {
        let writes = print_job(&vec![0u8; 4 * 4000]);
        let indices: Vec<u8> = writes[1..].iter().map(|w| w[0]).collect();
        assert_eq!(indices[26], 26);
        assert_eq!(indices[27], 28);
        assert!(writes[1..writes.len() - 1].iter().all(|w| w.len() == CHUNK_SIZE + 1));
    }

    #[test]
    fn byte_identical_to_python_engine() {
        use sha2::{Digest, Sha256};
        // Same pattern hashed with dymo_bluetooth's Canvas + command_print (stretch 2).
        let w = 700;
        let px: Vec<bool> = (0..HEAD_PX * w).map(|i| ((i % w) * 7 + (i / w) * 3) % 5 == 0).collect();
        let writes = print_job(&pack_columns(&px, w, 2).unwrap());
        let blob: Vec<u8> = writes.concat();
        assert_eq!((writes.len(), blob.len()), (13, 5647));
        let hex: String = Sha256::digest(&blob).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "82345e222992e9047c388deb9d949e1171c699b7fe60d392071b9e6696070086");
    }

    #[test]
    fn parses_replies() {
        assert_eq!(PrintResult::parse(&[27, b'R', 1], true), Ok(None));
        assert_eq!(PrintResult::parse(&[27, b'R', 0], false), Ok(Some(PrintResult::Success)));
        assert_eq!(PrintResult::parse(&[27, b'R', 7], false), Ok(Some(PrintResult::NoCassette)));
        assert_eq!(PrintResult::parse(&[27, b'R', 5], true), Ok(Some(PrintResult::Failed(5))));
        assert!(PrintResult::parse(&[0, 1, 2], false).is_err());
    }

    #[test]
    fn detects_espressif() {
        assert!(is_espressif("DC:54:75:12:34:56"));
        assert!(!is_espressif("AA:BB:CC:12:34:56"));
    }
}
