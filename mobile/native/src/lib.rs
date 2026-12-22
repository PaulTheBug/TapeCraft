//! C ABI over `tapecraft-core` for the Flutter app (`dart:ffi`).
//!
//! Labels cross the boundary as `tapecraft-label` JSON (the `label` object of
//! the file format). Every call returns a [`TcBuffer`]: on success its bytes are
//! the result, on failure a UTF-8 error message. The caller frees it with
//! [`tc_free`]. Panics are caught so they never unwind into Dart.

use serde_json::{json, Value};
use std::ffi::{c_char, CStr};
use std::panic::{catch_unwind, UnwindSafe};
use tapecraft_core::batch::{self, Batch};
use tapecraft_core::label::{self, Align, FontFamily, FontSize, Frame, Label, Mode, Tape, MAX_PADDING};
use tapecraft_core::library::PACKS;
use tapecraft_core::protocol::{self, PrintResult};
use tapecraft_core::render::{self, Icon, TAPE_HEIGHT_PX};
use tapecraft_core::share;

#[repr(C)]
pub struct TcBuffer {
    pub ok: bool,
    pub ptr: *mut u8,
    pub len: usize,
}

impl TcBuffer {
    fn new(ok: bool, bytes: Vec<u8>) -> Self {
        let mut bytes = bytes.into_boxed_slice();
        let (ptr, len) = (bytes.as_mut_ptr(), bytes.len());
        std::mem::forget(bytes);
        Self { ok, ptr, len }
    }
}

fn call(f: impl FnOnce() -> Result<Vec<u8>, String> + UnwindSafe) -> TcBuffer {
    match catch_unwind(f) {
        Ok(Ok(bytes)) => TcBuffer::new(true, bytes),
        Ok(Err(message)) => TcBuffer::new(false, message.into_bytes()),
        Err(_) => TcBuffer::new(false, b"Internal error in the label engine.".to_vec()),
    }
}

/// # Safety
/// `s` must be null or a NUL-terminated string that stays valid for the call.
unsafe fn arg<'a>(s: *const c_char) -> Result<&'a str, String> {
    if s.is_null() {
        return Err("missing argument".into());
    }
    unsafe { CStr::from_ptr(s) }.to_str().map_err(|_| "argument is not UTF-8".into())
}

fn parse_label(source: &str) -> Result<Label, String> {
    let mut label: Label = serde_json::from_str(source).map_err(|e| format!("invalid label: {e}"))?;
    label.padding = label.padding.min(MAX_PADDING);
    Ok(label)
}

fn to_json(value: &impl serde::Serialize) -> Result<Vec<u8>, String> {
    serde_json::to_vec(value).map_err(|e| e.to_string())
}

/// Invalid icons render as nothing, like on the desktop.
fn icons(label: &Label) -> Vec<Option<Icon>> {
    label.custom_icon_svgs.iter().map(|svg| render::parse_svg(svg).ok()).collect()
}

fn choices<T: Copy + serde::Serialize + std::fmt::Display>(all: &[T]) -> Value {
    all.iter().map(|v| json!({ "id": v, "label": v.to_string() })).collect()
}

/// Static option lists, templates and the default label, as JSON.
#[unsafe(no_mangle)]
pub extern "C" fn tc_catalog() -> TcBuffer {
    call(|| {
        let tapes: Value = Tape::ALL
            .iter()
            .map(|&t| {
                let c = render::tape_colors(t);
                json!({ "id": t, "label": t.label(), "paper": c.paper })
            })
            .collect();
        to_json(&json!({
            "families": choices(FontFamily::ALL),
            "sizes": choices(FontSize::ALL),
            "frames": choices(Frame::ALL),
            "aligns": choices(Align::ALL),
            "modes": choices(Mode::ALL),
            "tapes": tapes,
            "symbols": label::SYMBOLS,
            "emojis": label::EMOJIS,
            "templates": label::TEMPLATES.iter().map(|t| t.name).collect::<Vec<_>>(),
            "packs": PACKS.iter().map(|p| p.name).collect::<Vec<_>>(),
            "maxLabels": batch::MAX_LABELS,
            "placeholder": batch::PLACEHOLDER,
            "maxPadding": MAX_PADDING,
            "tapeHeight": TAPE_HEIGHT_PX,
            "defaultLabel": Label::default(),
        }))
    })
}

/// Rasterizes the label and returns its tape preview at one pixel per dot,
/// unstretched (the UI widens it by `stretch`, keeping the texture small):
/// 4 little-endian u32 (`width`, `height`, `label dots`, `printed length mm`)
/// followed by `width × height` RGBA pixels.
///
/// # Safety
/// String arguments must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_render(label_json: *const c_char, stretch: u32, date: *const c_char) -> TcBuffer {
    call(|| {
        let label = parse_label(unsafe { arg(label_json) }?)?;
        let date = unsafe { arg(date) }?;
        let stretch = stretch.clamp(1, 4) as usize;
        let bitmap = render::build(&label, &icons(&label), date);
        let preview = render::preview(&bitmap, &label, 1, 1);
        let mm = render::printed_length_mm(bitmap.w, stretch) as u32;
        let mut out = Vec::with_capacity(16 + preview.rgba.len());
        for v in [preview.width, preview.height, bitmap.w as u32, mm] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&preview.rgba);
        Ok(out)
    })
}

/// The GATT writes for printing the label, each as a little-endian u16 length
/// followed by its bytes.
///
/// # Safety
/// String arguments must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_print_job(label_json: *const c_char, stretch: u32, date: *const c_char) -> TcBuffer {
    call(|| {
        let label = parse_label(unsafe { arg(label_json) }?)?;
        let date = unsafe { arg(date) }?;
        label.check()?;
        let bitmap = render::build_print(&label, &icons(&label), date);
        let columns = protocol::pack_columns(&bitmap.ink, bitmap.w, stretch.clamp(1, 4) as usize)?;
        let mut out = Vec::new();
        for write in protocol::print_job(&columns) {
            out.extend_from_slice(&(write.len() as u16).to_le_bytes());
            out.extend_from_slice(&write);
        }
        Ok(out)
    })
}

/// Checks a print job before it starts: `{"rows": [[value]], "error": text|null,
/// "warning": text|null}`. Each row makes one label (see [`tc_fill`]).
///
/// # Safety
/// String arguments must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_plan(label_json: *const c_char, batch_json: *const c_char) -> TcBuffer {
    call(|| {
        let label = parse_label(unsafe { arg(label_json) }?)?;
        let batch: Batch = serde_json::from_str(unsafe { arg(batch_json) }?).map_err(|e| format!("invalid batch: {e}"))?;
        to_json(&match batch.rows(&label) {
            Ok(rows) => json!({ "warning": batch.warning(&label, &rows), "rows": rows, "error": null }),
            Err(error) => json!({ "rows": [], "error": error, "warning": label.warning() }),
        })
    })
}

/// The label with its placeholders replaced by the values of one row, as JSON.
///
/// # Safety
/// String arguments must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_fill(label_json: *const c_char, row_json: *const c_char) -> TcBuffer {
    call(|| {
        let label = parse_label(unsafe { arg(label_json) }?)?;
        let row: batch::Row = serde_json::from_str(unsafe { arg(row_json) }?).map_err(|e| format!("invalid row: {e}"))?;
        to_json(&batch::fill(&label, &row))
    })
}

/// Validates an untrusted `.tapecraft.json` file and returns its label JSON.
///
/// # Safety
/// `source` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_parse_file(source: *const c_char) -> TcBuffer {
    call(|| to_json(&label::parse(unsafe { arg(source) }?)?))
}

/// Serializes a label as a `.tapecraft.json` file.
///
/// # Safety
/// `label_json` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_serialize_file(label_json: *const c_char) -> TcBuffer {
    call(|| Ok(label::serialize(&parse_label(unsafe { arg(label_json) }?)?)?.into_bytes()))
}

/// The label as a `tapecraft://` link.
///
/// # Safety
/// `label_json` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_to_link(label_json: *const c_char) -> TcBuffer {
    call(|| Ok(share::to_link(&parse_label(unsafe { arg(label_json) }?)?)?.into_bytes()))
}

/// Finds and validates a `tapecraft://` link in untrusted text and returns its label JSON.
///
/// # Safety
/// `text` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_from_link(text: *const c_char) -> TcBuffer {
    call(|| to_json(&share::from_text(unsafe { arg(text) }?)?))
}

/// Short description of the label and its file name:
/// `{"summary": …, "fileName": …}`.
///
/// # Safety
/// `label_json` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_summary(label_json: *const c_char) -> TcBuffer {
    call(|| {
        let label = parse_label(unsafe { arg(label_json) }?)?;
        to_json(&json!({ "summary": label.summary(), "fileName": label.file_name() }))
    })
}

/// Applies template `index` to the label and returns the new label JSON.
///
/// # Safety
/// `label_json` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_apply_template(label_json: *const c_char, index: u32) -> TcBuffer {
    call(|| {
        let mut label = parse_label(unsafe { arg(label_json) }?)?;
        let template = label::TEMPLATES.get(index as usize).ok_or("unknown template")?;
        (template.apply)(&mut label);
        to_json(&label)
    })
}

/// Ok (empty) if the SVG is usable as an icon, else the reason it is not.
///
/// # Safety
/// `svg` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_check_svg(svg: *const c_char) -> TcBuffer {
    call(|| render::parse_svg(unsafe { arg(svg) }?).map(|_| Vec::new()))
}

/// Searches icon pack `pack`: `[{"name": …, "svg": …}]`.
///
/// # Safety
/// `query` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_icon_search(pack: u32, query: *const c_char, limit: u32) -> TcBuffer {
    call(|| {
        let pack = PACKS.get(pack as usize).ok_or("unknown icon pack")?;
        let found: Vec<Value> = pack
            .search(unsafe { arg(query) }?, limit as usize)
            .into_iter()
            .map(|icon| json!({ "name": icon.name, "svg": icon.svg }))
            .collect();
        to_json(&found)
    })
}

/// Interprets a reply notification: `{"status": "pending"|"success"|"successLowBattery"|
/// "cancelled"|"lowBattery"|"noCassette"|"failed", "code": n}`.
///
/// # Safety
/// `data` must point to `len` readable bytes (or be null with `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_parse_reply(data: *const u8, len: usize, first_reply: bool) -> TcBuffer {
    call(|| {
        let bytes = if data.is_null() || len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(data, len) } };
        let (status, code) = match PrintResult::parse(bytes, first_reply)? {
            None => ("pending", 0),
            Some(PrintResult::Success) => ("success", 0),
            Some(PrintResult::SuccessLowBattery) => ("successLowBattery", 3),
            Some(PrintResult::Cancelled) => ("cancelled", 4),
            Some(PrintResult::LowBattery) => ("lowBattery", 6),
            Some(PrintResult::NoCassette) => ("noCassette", 7),
            Some(PrintResult::Failed(code)) => ("failed", code),
        };
        to_json(&json!({ "status": status, "code": code }))
    })
}

/// Whether `address` (`AA:BB:…`) lies in an Espressif block used by the LT-200B.
///
/// # Safety
/// `address` must be NUL-terminated and valid for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_is_espressif(address: *const c_char) -> bool {
    unsafe { arg(address) }.is_ok_and(protocol::is_espressif)
}

/// Releases a buffer returned by any `tc_*` function.
///
/// # Safety
/// `buffer` must come from this library and be freed exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_free(buffer: TcBuffer) {
    if !buffer.ptr.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(buffer.ptr, buffer.len)) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    fn take(buffer: TcBuffer) -> (bool, Vec<u8>) {
        let bytes = unsafe { std::slice::from_raw_parts(buffer.ptr, buffer.len) }.to_vec();
        let ok = buffer.ok;
        unsafe { tc_free(buffer) };
        (ok, bytes)
    }

    fn default_label() -> CString {
        let (_, catalog) = take(tc_catalog());
        let catalog: Value = serde_json::from_slice(&catalog).unwrap();
        let mut label = catalog["defaultLabel"].clone();
        label["line1"] = "HELLO".into();
        CString::new(label.to_string()).unwrap()
    }

    #[test]
    fn render_and_print_job_agree_on_width() {
        let label = default_label();
        let date = CString::new("1/2/26").unwrap();
        let (ok, preview) = take(unsafe { tc_render(label.as_ptr(), 2, date.as_ptr()) });
        assert!(ok);
        let u = |i: usize| u32::from_le_bytes(preview[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
        let (w, h, dots) = (u(0), u(1), u(2));
        assert_eq!((w, h), (dots, TAPE_HEIGHT_PX));
        assert_eq!(preview.len(), 16 + w * h * 4);

        let (ok, job) = take(unsafe { tc_print_job(label.as_ptr(), 2, date.as_ptr()) });
        assert!(ok);
        let header_len = u16::from_le_bytes([job[0], job[1]]) as usize;
        assert_eq!(&job[2..2 + header_len][..4], &[255, 240, 18, 52]);
    }

    #[test]
    fn reports_errors_instead_of_panicking() {
        let bad = CString::new("{}").unwrap();
        let date = CString::new("").unwrap();
        let (ok, message) = take(unsafe { tc_render(bad.as_ptr(), 2, date.as_ptr()) });
        assert!(!ok && String::from_utf8(message).unwrap().starts_with("invalid label"));
        let (ok, _) = take(unsafe { tc_render(std::ptr::null(), 2, date.as_ptr()) });
        assert!(!ok);
    }

    #[test]
    fn file_round_trip_and_replies() {
        let label = default_label();
        let (ok, file) = take(unsafe { tc_serialize_file(label.as_ptr()) });
        assert!(ok);
        let file = CString::new(file).unwrap();
        let (ok, parsed) = take(unsafe { tc_parse_file(file.as_ptr()) });
        assert!(ok);
        assert_eq!(serde_json::from_slice::<Value>(&parsed).unwrap()["line1"], "HELLO");

        let (_, reply) = take(unsafe { tc_parse_reply([27, b'R', 7].as_ptr(), 3, false) });
        assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["status"], "noCassette");
    }
}
