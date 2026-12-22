# TapeCraft

Native desktop label studio for the **DYMO LetraTag 200B** (Bluetooth LE), written entirely in Rust.

- **One binary, no runtime:** no WebView, Node.js or Python sidecar. BLE runs through
  [btleplug](https://crates.io/crates/btleplug) (BlueZ / CoreBluetooth / WinRT), the UI through [iced](https://iced.rs).
- **Preview = print:** the live preview shows exactly the 1-bit raster the 30-dot print head burns.
- **Design:** 11 fonts, 5 sizes, bold/underline/outline/invert, 16 frames, 1–2 lines, padding,
  date, symbols and emoji, SVG icons (custom or from 13 bundled icon packs) placed right in the text, like a letter, Code 128 barcodes, short QR codes.
- **Series:** several copies, numbers from–to, or a list / CSV file whose columns fill `{1}`, `{2}`… (up to 200 labels per job).
- **Own templates:** save any label for reuse; replacing a label can be undone.
- **Simple first:** text, size and templates up front; typography, frames, layout and tape colour under *Advanced options*.
- **Tape colours** white, clear, yellow, red, green, blue and silver in the preview.
- **Files:** opens and saves `.tapecraft.json` (format `tapecraft-label` v1, compatible with earlier TapeCraft versions).
- **Links:** a label can be sent as a `tapecraft://` link that contains all of it; no server involved. On Android the link opens the app, on the desktop links are copied and pasted.
- Remembers the last printer, history and settings (`~/.config/tapecraft/state.json` on Linux).

## Build

```sh
# Linux: BlueZ and D-Bus headers
sudo apt install libdbus-1-dev pkg-config
cargo run --release
cargo test
```

## Layout

| Module | Responsibility |
| --- | --- |
| `protocol.rs` | LetraTag wire format (column packing, directives, chunking, status replies) |
| `ble.rs` | Scanning, connecting with retries, printing (connects on demand, never repeats a job that may have printed) |
| `render.rs` | Label → 1-bit bitmap (text shaping, font fallback, frames, icons) and preview |
| `barcode.rs` | Code 128-B encoder, QR codes (version 1, the largest that fits the head) |
| `batch.rs` | Copies, numbered series and CSV lists |
| `share.rs` | Labels as `tapecraft://` links |
| `label.rs` | Label document, templates, file format with validation |
| `library.rs` | Bundled icon packs (gzip, loaded lazily) |
| `field.rs` | Icons inside the text fields (on-the-fly glyphs) and cursor tracking |
| `store.rs` | Persisted settings, history and own templates |
| `app.rs`, `theme.rs` | UI |

## Licenses

Code: MIT. Fonts: SIL OFL / Apache 2.0 (`assets/fonts/licenses`). Icon packs: see `assets/icons/ATTRIBUTION.md`.
Not affiliated with DYMO; "DYMO" and "LetraTag" are trademarks of their respective owners.
