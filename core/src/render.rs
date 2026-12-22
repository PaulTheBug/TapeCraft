//! Label rasterizer: turns a [`Label`] into the exact 1-bit, 30-dot-tall strip
//! the print head burns, plus an upscaled colour preview of that same strip.
//! Preview and print share one bitmap, so what you see is what prints.

use crate::barcode;
use crate::fonts::FONTS;
use crate::label::{Align, Frame, Label, Mode, Tape, MAX_SVG_BYTES};
use crate::protocol::HEAD_PX;
use ab_glyph::{Font, FontRef, GlyphId, OutlineCurve};
use resvg::{tiny_skia as sk, usvg};
use std::sync::Arc;

/// 12 mm tape at 200 dpi.
pub const TAPE_HEIGHT_PX: usize = 94;

/// Pixels darker than this are burned.
const INK_LUMINANCE: u32 = 140;

pub type Icon = Arc<usvg::Tree>;

#[derive(Debug, Clone, PartialEq)]
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    /// Row-major, `true` = ink.
    pub ink: Vec<bool>,
}

impl Bitmap {
    fn inverted(mut self) -> Self {
        self.ink.iter_mut().for_each(|p| *p = !*p);
        self
    }
}

/// Parses an untrusted SVG icon. External references are never resolved, so a
/// shared label file cannot pull local files into the label.
pub fn parse_svg(source: &str) -> Result<Icon, String> {
    if source.len() > MAX_SVG_BYTES {
        return Err("SVG files must be 256 KB or smaller.".into());
    }
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(source, &options).map_err(|e| format!("Unsupported SVG: {e}"))?;
    if tree.size().width() <= 0.0 || tree.size().height() <= 0.0 {
        return Err("The SVG has no size.".into());
    }
    Ok(Arc::new(tree))
}

/// Prepares an SVG file picked by the user: crops empty margins (drawing programs
/// often export a whole page) and rejects files that would print nothing.
pub fn import_svg(source: &str) -> Result<String, String> {
    let tree = parse_svg(source)?;
    let drawing = tree.root().abs_layer_bounding_box();
    let page = tree.size();
    let visible = drawing.x() < page.width() && drawing.y() < page.height() && drawing.right() > 0.0 && drawing.bottom() > 0.0;
    if !tree.root().has_children() || !visible {
        return Err("It contains nothing to print. If it is made of text, convert the text to paths first.".into());
    }
    let (x, y) = (drawing.x().max(0.0), drawing.y().max(0.0));
    let (w, h) = (drawing.right().min(page.width()) - x, drawing.bottom().min(page.height()) - y);
    let flat = tree.to_string(&usvg::WriteOptions::default());
    let page_attributes = format!("<svg width=\"{}\" height=\"{}\"", page.width(), page.height());
    let cropped = flat.replacen(&page_attributes, &format!("<svg width=\"{w}\" height=\"{h}\" viewBox=\"{x} {y} {w} {h}\""), 1);
    // Keep the original whenever the rewritten file is not usable (e.g. it grew past the size limit).
    Ok(if parse_svg(&cropped).is_ok() { cropped } else { source.to_owned() })
}

/// The icon alone as 1-bit art, `height` dots tall, exactly as a label would print it.
pub fn icon_bitmap(icon: &Icon, height: usize) -> Bitmap {
    let w = icon_width(icon, height as f32).ceil().max(1.0) as u32;
    let mut pixmap = sk::Pixmap::new(w, height.max(1) as u32).expect("non-empty icon");
    pixmap.fill(sk::Color::WHITE);
    draw_icon(&mut pixmap, icon, 0.0, 0.0, height as f32);
    threshold(&pixmap)
}

/// The pixels to burn: like [`build`], with invert baked in.
pub fn build_print(label: &Label, icons: &[Option<Icon>], date: &str) -> Bitmap {
    let bitmap = build(label, icons, date);
    if label.mode == Mode::Text && label.invert { bitmap.inverted() } else { bitmap }
}

/// Lays the label out at head height and thresholds it to 1 bit.
pub fn build(label: &Label, icons: &[Option<Icon>], date: &str) -> Bitmap {
    match label.mode {
        Mode::Barcode => return barcode_bitmap(&label.barcode),
        // Blank until the text fits; `Label::check` tells the user why.
        Mode::Qr => {
            let (ink, w) = label.check().and_then(|()| barcode::qr(&label.barcode)).unwrap_or_else(|_| (vec![false; HEAD_PX * HEAD_PX], HEAD_PX));
            return Bitmap { w, h: HEAD_PX, ink };
        }
        Mode::Text => {}
    }
    let h = HEAD_PX as f32;
    let mut lines = vec![label.line1.clone()];
    if label.two_lines {
        lines.push(label.line2.clone());
    }
    if !label.icon.is_empty() {
        lines[0] = format!("{} {}", label.icon, lines[0]);
    }
    if label.date {
        let last = lines.last_mut().expect("at least one line");
        *last = if last.is_empty() { date.to_string() } else { format!("{last}  {date}") };
    }

    let size_index = label.font as usize;
    let (px, ink_height) = if label.two_lines {
        ([10., 12., 14., 16., 18.][size_index], [8., 9., 10., 11., 12.][size_index])
    } else {
        ([22., 26., 30., 34., 38.][size_index], [16., 19., 22., 25., 26.][size_index])
    };
    let target_height = f32::max(
        6.0,
        ink_height - if label.frame == Frame::None { 0.0 } else { 4.0 } - if label.outline { 2.0 } else { 0.0 },
    );

    // Icons referenced inline as `[SVG n]` stay inline; the rest prefix line 1.
    // A hidden second line still owns its icons, so they do not jump to line 1.
    let referenced: Vec<usize> = [&label.line1, &label.line2].into_iter().flat_map(|l| parse_runs(l, icons)).filter_map(|r| r.icon_index).collect();
    let prefix: Vec<&Icon> = icons
        .iter()
        .enumerate()
        .filter(|(i, icon)| icon.is_some() && !referenced.contains(i))
        .filter_map(|(_, icon)| icon.as_ref())
        .collect();

    let style = LineStyle {
        font: FONTS.primary(label.font_family, label.bold),
        px,
        target_height,
        inline_icon: target_height.max(6.0),
        prefix_icon: if label.two_lines { (h * 0.4).floor() } else { h },
        align: label.align,
        outline: label.outline,
        underline: label.underline,
    };
    let laid_out: Vec<LaidLine> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| style.lay_out(line, icons, if i == 0 { &prefix } else { &[] }))
        .collect();

    let text_width = laid_out.iter().map(|l| l.width).fold(0.0, f32::max).ceil() as usize + 6;
    let pad = label.padding as usize * 7;
    let w = (text_width + pad * 2).max(8);

    let mut pixmap = sk::Pixmap::new(w as u32, HEAD_PX as u32).expect("non-empty label");
    pixmap.fill(sk::Color::WHITE);
    let anchor = match label.align {
        Align::Left => pad as f32 + 1.0,
        Align::Right => (w - pad) as f32 - 1.0,
        Align::Center => w as f32 / 2.0,
    };
    let centers: &[f32] = if label.two_lines { &[h * 0.29, h * 0.71] } else { &[h * 0.5] };
    for (line, &center) in laid_out.iter().zip(centers) {
        style.draw(&mut pixmap, line, anchor, center);
    }
    draw_frame(&mut pixmap, label.frame);
    threshold(&pixmap)
}

/// Converts rendered pixels to ink the way the original canvas pipeline did.
fn threshold(pixmap: &sk::Pixmap) -> Bitmap {
    let ink = pixmap
        .pixels()
        .iter()
        .map(|p| {
            let c = p.demultiply();
            let luminance = (c.red() as u32 + c.green() as u32 + c.blue() as u32) / 3;
            c.alpha() > 60 && luminance < INK_LUMINANCE
        })
        .collect();
    Bitmap { w: pixmap.width() as usize, h: pixmap.height() as usize, ink }
}

/// A stretch of literal text, or one inline icon.
pub struct Run<'a> {
    pub text: &'a str,
    pub icon_index: Option<usize>,
}

/// Splits `[SVG n]` tokens out of a line; unknown references stay literal text.
pub fn parse_runs<'a>(text: &'a str, icons: &[Option<Icon>]) -> Vec<Run<'a>> {
    let mut runs = Vec::new();
    let mut rest = text;
    let mut literal_start = 0;
    let mut offset = 0;
    while let Some(start) = rest.find("[SVG ") {
        let after = &rest[start + 5..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let token_end = start + 5 + digits;
        let index = (digits > 0 && rest[token_end..].starts_with(']'))
            .then(|| after[..digits].parse::<usize>().ok())
            .flatten()
            .and_then(|n| n.checked_sub(1))
            .filter(|&i| icons.get(i).is_some_and(Option::is_some));
        if let Some(index) = index {
            let abs = offset + start;
            if abs > literal_start {
                runs.push(Run { text: &text[literal_start..abs], icon_index: None });
            }
            runs.push(Run { text: "", icon_index: Some(index) });
            literal_start = abs + 5 + digits + 1;
        }
        let consumed = start + 5;
        offset += consumed;
        rest = &rest[consumed..];
    }
    if literal_start < text.len() {
        runs.push(Run { text: &text[literal_start..], icon_index: None });
    }
    runs
}

struct PlacedGlyph<'a> {
    font: &'a FontRef<'static>,
    id: GlyphId,
    x: f32,
    scale: f32,
}

struct ShapedText<'a> {
    glyphs: Vec<PlacedGlyph<'a>>,
    width: f32,
    ascent: f32,
    descent: f32,
}

fn shape<'a>(text: &str, primary: &'a FontRef<'static>, px: f32) -> ShapedText<'a> {
    let mut shaped = ShapedText { glyphs: Vec::new(), width: 0.0, ascent: 0.0, descent: 0.0 };
    let mut previous: Option<(&FontRef<'static>, GlyphId)> = None;
    for c in text.chars() {
        let Some((font, id)) = FONTS.resolve(primary, c) else { continue };
        let scale = px / font.units_per_em().unwrap_or(1000.0);
        if let Some((prev_font, prev_id)) = previous.filter(|(f, _)| std::ptr::eq(*f, font)) {
            shaped.width += prev_font.kern_unscaled(prev_id, id) * scale;
        }
        if let Some(outline) = font.outline(id) {
            // ab_glyph reports outline bounds with min/max y swapped; read them order-independently.
            let (top, bottom) = (outline.bounds.min.y.max(outline.bounds.max.y), outline.bounds.min.y.min(outline.bounds.max.y));
            shaped.ascent = shaped.ascent.max(top * scale);
            shaped.descent = shaped.descent.max(-bottom * scale);
        }
        shaped.glyphs.push(PlacedGlyph { font, id, x: shaped.width, scale });
        shaped.width += font.h_advance_unscaled(id) * scale;
        previous = Some((font, id));
    }
    shaped
}

fn glyph_path(shaped: &ShapedText) -> Option<sk::Path> {
    let mut pb = sk::PathBuilder::new();
    for glyph in &shaped.glyphs {
        let Some(outline) = glyph.font.outline(glyph.id) else { continue };
        let map = |p: ab_glyph::Point| (glyph.x + p.x * glyph.scale, -p.y * glyph.scale);
        let mut last: Option<(f32, f32)> = None;
        for curve in &outline.curves {
            let (start, end) = match curve {
                OutlineCurve::Line(a, b) | OutlineCurve::Quad(a, _, b) | OutlineCurve::Cubic(a, _, _, b) => (map(*a), map(*b)),
            };
            if last != Some(start) {
                if last.is_some() {
                    pb.close();
                }
                pb.move_to(start.0, start.1);
            }
            match curve {
                OutlineCurve::Line(..) => pb.line_to(end.0, end.1),
                OutlineCurve::Quad(_, c, _) => {
                    let c = map(*c);
                    pb.quad_to(c.0, c.1, end.0, end.1)
                }
                OutlineCurve::Cubic(_, c1, c2, _) => {
                    let (c1, c2) = (map(*c1), map(*c2));
                    pb.cubic_to(c1.0, c1.1, c2.0, c2.1, end.0, end.1)
                }
            }
            last = Some(end);
        }
        if last.is_some() {
            pb.close();
        }
    }
    pb.finish()
}

enum Piece<'a> {
    Text(ShapedText<'a>),
    Icon(&'a Icon),
}

struct LaidLine<'a> {
    prefix: Vec<&'a Icon>,
    pieces: Vec<Piece<'a>>,
    width: f32,
}

struct LineStyle<'a> {
    font: &'a FontRef<'static>,
    px: f32,
    target_height: f32,
    inline_icon: f32,
    prefix_icon: f32,
    align: Align,
    outline: bool,
    underline: bool,
}

const ICON_GAP: f32 = 2.0;

impl<'a> LineStyle<'a> {
    fn lay_out(&self, text: &str, icons: &'a [Option<Icon>], prefix: &[&'a Icon]) -> LaidLine<'a> {
        let runs = parse_runs(text, icons);
        let mut pieces = Vec::with_capacity(runs.len());
        let mut width = 0.0;
        for (i, run) in runs.iter().enumerate() {
            let piece = match run.icon_index {
                Some(index) => Piece::Icon(icons[index].as_ref().expect("filtered in parse_runs")),
                None => Piece::Text(shape(run.text, self.font, self.px)),
            };
            if i > 0 && (run.icon_index.is_some() || runs[i - 1].icon_index.is_some()) {
                width += ICON_GAP;
            }
            width += self.piece_width(&piece);
            pieces.push(piece);
        }
        let prefix_width = self.prefix_width(prefix);
        let gap = if !prefix.is_empty() && !runs.is_empty() { ICON_GAP } else { 0.0 };
        LaidLine { prefix: prefix.to_vec(), pieces, width: width + prefix_width + gap }
    }

    fn prefix_width(&self, prefix: &[&Icon]) -> f32 {
        prefix.iter().map(|icon| icon_width(icon, self.prefix_icon)).sum::<f32>() + prefix.len().saturating_sub(1) as f32 * ICON_GAP
    }

    fn piece_width(&self, piece: &Piece) -> f32 {
        match piece {
            Piece::Text(shaped) => shaped.width,
            Piece::Icon(icon) => icon_width(icon, self.inline_icon),
        }
    }

    fn draw(&self, pixmap: &mut sk::Pixmap, line: &LaidLine, anchor: f32, center: f32) {
        let left = match self.align {
            Align::Left => anchor,
            Align::Right => anchor - line.width,
            Align::Center => anchor - line.width / 2.0,
        };
        let size = self.prefix_icon;
        let mut icon_x = left;
        for icon in &line.prefix {
            draw_icon(pixmap, icon, icon_x, center - size / 2.0, size);
            icon_x += icon_width(icon, size) + ICON_GAP;
        }
        let prefix_width = self.prefix_width(&line.prefix);
        let mut x = left + prefix_width + if !line.prefix.is_empty() && !line.pieces.is_empty() { ICON_GAP } else { 0.0 };

        let paint = black_paint();
        let mut text_span: Option<(f32, f32)> = None;
        for (i, piece) in line.pieces.iter().enumerate() {
            let is_icon = matches!(piece, Piece::Icon(_));
            if i > 0 && (is_icon || matches!(line.pieces[i - 1], Piece::Icon(_))) {
                x += ICON_GAP;
            }
            match piece {
                Piece::Icon(icon) => draw_icon(pixmap, icon, x, center - self.inline_icon / 2.0, self.inline_icon),
                Piece::Text(shaped) if !shaped.glyphs.is_empty() => {
                    let ink = shaped.ascent + shaped.descent;
                    let v_scale = if ink > 0.0 { self.target_height / ink } else { 1.0 };
                    let baseline = (shaped.ascent - shaped.descent) / 2.0;
                    let transform = sk::Transform::from_row(1.0, 0.0, 0.0, v_scale, x, center + v_scale * baseline);
                    if let Some(path) = glyph_path(shaped) {
                        if self.outline {
                            let stroke = sk::Stroke { width: (self.px * 0.08).max(1.0), line_join: sk::LineJoin::Round, ..Default::default() };
                            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
                        } else {
                            pixmap.fill_path(&path, &paint, sk::FillRule::Winding, transform, None);
                        }
                    }
                    let start = text_span.map_or(x, |(s, _)| s);
                    text_span = Some((start, x + shaped.width));
                }
                Piece::Text(_) => {}
            }
            x += self.piece_width(piece);
        }
        if let (true, Some((start, end))) = (self.underline, text_span) {
            let y = (center + self.target_height / 2.0 - 1.0).round();
            if let Some(rect) = sk::Rect::from_xywh(start, y, end - start, 1.0) {
                pixmap.fill_rect(rect, &paint, sk::Transform::identity(), None);
            }
        }
    }
}

fn black_paint() -> sk::Paint<'static> {
    let mut paint = sk::Paint::default();
    paint.set_color(sk::Color::BLACK);
    paint.anti_alias = true;
    paint
}

/// Width at the given height, keeping the drawing's proportions (within reason).
fn icon_width(icon: &usvg::Tree, height: f32) -> f32 {
    height * (icon.size().width() / icon.size().height()).clamp(0.1, 10.0)
}

fn draw_icon(pixmap: &mut sk::Pixmap, icon: &usvg::Tree, x: f32, y: f32, height: f32) {
    let (natural, width) = (icon.size(), icon_width(icon, height));
    let (left, top) = (x.floor(), y.floor());
    let Some(mut layer) = sk::Pixmap::new(width.ceil() as u32 + 1, height.ceil() as u32 + 1) else { return };
    let transform = sk::Transform::from_row(width / natural.width(), 0.0, 0.0, height / natural.height(), x - left, y - top);
    resvg::render(icon, transform, &mut layer.as_mut());

    // White or pastel artwork would vanish on paper: print its silhouette instead.
    let burns = |p: &sk::PremultipliedColorU8| {
        let over_white = 255 - p.alpha() as u32;
        (p.red() as u32 + p.green() as u32 + p.blue() as u32) / 3 + over_white < INK_LUMINANCE
    };
    if !layer.pixels().iter().any(burns) {
        for p in layer.pixels_mut() {
            *p = sk::PremultipliedColorU8::from_rgba(0, 0, 0, p.alpha()).expect("black is always premultiplied");
        }
    }
    pixmap.draw_pixmap(left as i32, top as i32, layer.as_ref(), &sk::PixmapPaint::default(), sk::Transform::identity(), None);
}

/// Appends a clockwise (screen space) circular arc, joined to the current point by a line.
fn arc(pb: &mut sk::PathBuilder, cx: f32, cy: f32, r: f32, from: f32, to: f32) {
    let sweep = to - from;
    let segments = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep / segments as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |a: f32| (cx + r * a.cos(), cy + r * a.sin());
    let start = point(from);
    if pb.is_empty() { pb.move_to(start.0, start.1) } else { pb.line_to(start.0, start.1) }
    for s in 0..segments {
        let (a0, a1) = (from + step * s as f32, from + step * (s + 1) as f32);
        let (p0, p1) = (point(a0), point(a1));
        pb.cubic_to(
            p0.0 - k * r * a0.sin(), p0.1 + k * r * a0.cos(),
            p1.0 + k * r * a1.sin(), p1.1 - k * r * a1.cos(),
            p1.0, p1.1,
        );
    }
}

/// Line-to that starts a subpath when the path is empty (canvas semantics).
fn line(pb: &mut sk::PathBuilder, x: f32, y: f32) {
    if pb.is_empty() { pb.move_to(x, y) } else { pb.line_to(x, y) }
}

fn draw_frame(pixmap: &mut sk::Pixmap, frame: Frame) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
    let (x, y, width, height) = (1.5, 1.5, w - 3.0, h - 3.0);
    let (right, bottom, mid) = (x + width, y + height, h / 2.0);
    let paint = black_paint();
    let mut pb = sk::PathBuilder::new();
    let mut dash = None;
    let rect = |pb: &mut sk::PathBuilder, inset: f32| {
        if let Some(r) = sk::Rect::from_xywh(x + inset, y + inset, width - inset * 2.0, height - inset * 2.0) {
            pb.push_rect(r);
        }
    };
    match frame {
        Frame::None => return,
        Frame::Rectangle => rect(&mut pb, 0.0),
        Frame::Double => {
            rect(&mut pb, 0.0);
            rect(&mut pb, 3.0);
        }
        Frame::Dashed | Frame::Dotted => {
            dash = sk::StrokeDash::new(if frame == Frame::Dashed { vec![3.0, 2.0] } else { vec![1.0, 2.0] }, 0.0);
            rect(&mut pb, 0.0);
        }
        Frame::Rounded => {
            let r = 5.0;
            arc(&mut pb, x + r, y + r, r, PI, PI * 1.5);
            arc(&mut pb, right - r, y + r, r, -FRAC_PI_2, 0.0);
            arc(&mut pb, right - r, bottom - r, r, 0.0, FRAC_PI_2);
            arc(&mut pb, x + r, bottom - r, r, FRAC_PI_2, PI);
            pb.close();
        }
        Frame::Oval => {
            if let Some(r) = sk::Rect::from_xywh(x, y, width, height) {
                pb.push_oval(r);
            }
        }
        Frame::TopBottom => {
            pb.move_to(x, y);
            pb.line_to(right, y);
            pb.move_to(x, bottom);
            pb.line_to(right, bottom);
        }
        Frame::Underline => {
            if let Some(r) = sk::Rect::from_xywh(x, bottom - 2.0, width, 2.0) {
                pixmap.fill_rect(r, &paint, sk::Transform::identity(), None);
            }
            return;
        }
        Frame::Corners => {
            let len = (width / 4.0).min(7.0);
            for (cx, cy, dx, dy) in [(x, y, 1.0, 1.0), (right, y, -1.0, 1.0), (x, bottom, 1.0, -1.0), (right, bottom, -1.0, -1.0)] {
                pb.move_to(cx, cy + dy * len);
                pb.line_to(cx, cy);
                pb.line_to(cx + dx * len, cy);
            }
        }
        Frame::Brackets => {
            for (edge, dx) in [(x, 5.0), (right, -5.0)] {
                pb.move_to(edge + dx, y);
                pb.line_to(edge, y);
                pb.line_to(edge, bottom);
                pb.line_to(edge + dx, bottom);
            }
        }
        Frame::Ticket => {
            pb.move_to(x + 3.0, y);
            pb.line_to(right - 3.0, y);
            arc(&mut pb, right - 3.0, mid, 2.0, -FRAC_PI_2, FRAC_PI_2);
            pb.line_to(x + 3.0, bottom);
            arc(&mut pb, x + 3.0, mid, 2.0, FRAC_PI_2, PI * 1.5);
        }
        Frame::Scallop => {
            for (edge, peak) in [(y + 3.0, y - 1.0), (bottom - 3.0, bottom + 1.0)] {
                pb.move_to(x, edge);
                let mut px = x;
                while px < right {
                    pb.quad_to(px + 2.5, peak, (px + 5.0).min(right), edge);
                    px += 5.0;
                }
            }
            for edge in [x, right] {
                pb.move_to(edge, y + 3.0);
                pb.line_to(edge, bottom - 3.0);
            }
        }
        Frame::Banner => {
            pb.move_to(x + 3.0, y);
            for (px, py) in [(right - 3.0, y), (right, mid), (right - 3.0, bottom), (x + 3.0, bottom), (x, mid)] {
                pb.line_to(px, py);
            }
            pb.close();
        }
        Frame::Badge => {
            pb.move_to(x + 4.0, y);
            for (px, py) in [(right - 4.0, y), (right, y + 4.0), (right, bottom - 4.0), (right - 4.0, bottom), (x + 4.0, bottom), (x, bottom - 4.0), (x, y + 4.0)] {
                pb.line_to(px, py);
            }
            pb.close();
        }
        Frame::Zigzag => {
            let mut px = x;
            while px <= right {
                let offset = if ((px - x) / 4.0).round() as i32 % 2 == 1 { 3.0 } else { 0.0 };
                line(&mut pb, px, y + offset);
                line(&mut pb, px, bottom - offset);
                px += 4.0;
            }
        }
    }
    if let Some(path) = pb.finish() {
        let stroke = sk::Stroke { width: 1.0, line_join: sk::LineJoin::Round, dash, ..Default::default() };
        pixmap.stroke_path(&path, &paint, &stroke, sk::Transform::identity(), None);
    }
}

fn barcode_bitmap(text: &str) -> Bitmap {
    let text = if text.is_empty() { " " } else { text };
    let modules = barcode::code128b(text);
    let w = modules.len().max(8);
    let bar_height = (HEAD_PX as f32 * 0.7).round() as usize;

    // Human-readable caption below the bars.
    let mut pixmap = sk::Pixmap::new(w as u32, HEAD_PX as u32).expect("non-empty barcode");
    pixmap.fill(sk::Color::WHITE);
    let caption: String = text.chars().take(42).collect();
    let shaped = shape(&caption, FONTS.primary(crate::label::FontFamily::RobotoCondensed, true), 8.0);
    if let Some(path) = glyph_path(&shaped) {
        let transform = sk::Transform::from_translate((w as f32 - shaped.width) / 2.0, HEAD_PX as f32 - 5.0 + 2.8);
        pixmap.fill_path(&path, &black_paint(), sk::FillRule::Winding, transform, None);
    }
    let mut bitmap = threshold(&pixmap);
    for y in 0..HEAD_PX {
        for x in 0..w {
            let i = y * w + x;
            bitmap.ink[i] = if y < bar_height {
                modules.get(x).copied().unwrap_or(false)
            } else {
                y > bar_height && bitmap.ink[i]
            };
        }
    }
    bitmap
}

pub struct TapeColors {
    pub paper: [u8; 3],
    pub ink: [u8; 3],
    /// Text colour on an inverted (black) band.
    pub fg: [u8; 3],
}

pub fn tape_colors(tape: Tape) -> TapeColors {
    let (paper, ink, fg) = match tape {
        Tape::White => (0xf4f3ec, 0x1a1a1a, 0xf4f3ec),
        Tape::Clear => (0xcfd4da, 0x1c1c1c, 0xe7ebf0),
        Tape::Yellow => (0xf5d12e, 0x1a1a1a, 0xf5d12e),
        Tape::Red => (0xd8433b, 0x161616, 0xf3e3e2),
        Tape::Green => (0x54b75f, 0x11210f, 0xeaf6ea),
        Tape::Blue => (0x4f93d1, 0x0e1620, 0xeaf2fb),
        Tape::Silver => (0xc4c8cb, 0x1a1a1a, 0xf0f1f2),
    };
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    TapeColors { paper: rgb(paper), ink: rgb(ink), fg: rgb(fg) }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t).round() as u8)
}

/// An RGBA image of the full tape width, `scale` screen pixels per dot.
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Renders `bitmap` (non-inverted) on the tape colour, `stretch` × wider like the print.
pub fn preview(bitmap: &Bitmap, label: &Label, stretch: usize, scale: usize) -> Preview {
    let colors = tape_colors(label.tape);
    let inverted = label.invert && label.mode == Mode::Text;
    let (out_w, out_h) = (bitmap.w * stretch * scale, TAPE_HEIGHT_PX * scale);
    let print_top = (TAPE_HEIGHT_PX - bitmap.h) / 2;
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for sy in 0..out_h {
        let paper_row = match label.tape {
            Tape::Silver => {
                let t = sy as f32 / out_h as f32;
                let stops = [(0.0, [0xe2, 0xe5, 0xe7]), (0.45, [0xc4, 0xc8, 0xcb]), (0.55, [0xae, 0xb2, 0xb6]), (1.0, [0xcd, 0xd0, 0xd3])];
                let i = stops.windows(2).position(|s| t <= s[1].0).unwrap_or(2);
                let ((t0, c0), (t1, c1)) = (stops[i], stops[i + 1]);
                Some(mix(c0, c1, (t - t0) / (t1 - t0)))
            }
            _ => None,
        };
        let dot_y = (sy / scale).checked_sub(print_top).filter(|&y| y < bitmap.h);
        for sx in 0..out_w {
            let paper = match label.tape {
                Tape::Clear => {
                    let check = if ((sx / 7) + (sy / 7)) % 2 == 0 { [0x3a, 0x3a, 0x40] } else { [0x2c, 0x2c, 0x31] };
                    mix(check, [0xde, 0xe6, 0xee], 0.16)
                }
                _ => paper_row.unwrap_or(colors.paper),
            };
            let color = match dot_y {
                Some(y) => {
                    let inked = bitmap.ink[y * bitmap.w + sx / (stretch * scale)];
                    match (inverted, inked) {
                        (false, true) => colors.ink,
                        (false, false) => paper,
                        (true, true) => colors.fg,
                        (true, false) => [0x16, 0x16, 0x18],
                    }
                }
                None => paper,
            };
            rgba.extend_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    Preview { width: out_w as u32, height: out_h as u32, rgba }
}

/// Approximate printed length in millimetres (200 dpi head).
pub fn printed_length_mm(bitmap_width: usize, stretch: usize) -> usize {
    ((bitmap_width * stretch) as f32 * 0.127).round().max(8.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label::{FontFamily, FontSize};

    fn label(text: &str) -> Label {
        Label { line1: text.into(), ..Label::default() }
    }

    #[test]
    fn text_is_rendered_within_head_height() {
        let bitmap = build(&label("HELLO"), &[], "");
        assert_eq!(bitmap.h, HEAD_PX);
        assert!(bitmap.w > 40);
        let ink = bitmap.ink.iter().filter(|p| **p).count();
        assert!(ink > 100, "expected visible text, got {ink} dots");
        // Text is vertically scaled to the target ink height (26 dots for XL).
        let rows: Vec<usize> = (0..HEAD_PX).filter(|y| bitmap.ink[y * bitmap.w..(y + 1) * bitmap.w].iter().any(|p| *p)).collect();
        let span = rows.last().unwrap() - rows.first().unwrap() + 1;
        assert!((24..=28).contains(&span), "ink span {span}");
    }

    #[test]
    fn every_family_frame_and_size_renders() {
        for &family in FontFamily::ALL {
            for &frame in Frame::ALL {
                let l = Label { font_family: family, frame, font: FontSize::S, two_lines: true, line2: "★ 😀 äß".into(), ..label("Ag") };
                let b = build(&l, &[], "");
                assert!(b.ink.iter().any(|p| *p), "{family:?}/{frame:?}");
            }
        }
    }

    #[test]
    fn symbols_and_emoji_fall_back() {
        let plain = build(&label("A"), &[], "");
        let with_star = build(&label("A★😀"), &[], "");
        assert!(with_star.w > plain.w + 20);
    }

    #[test]
    fn invert_and_inline_icons() {
        let icon = parse_svg(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10"/></svg>"#).unwrap();
        let icons = vec![Some(icon)];
        let inline = build(&label("A [SVG 1] B"), &icons, "");
        let literal = build(&label("A [SVG 2] B"), &icons, "");
        assert_ne!(inline.w, literal.w);
        let l = Label { invert: true, ..label("A") };
        let normal = build(&l, &[], "");
        let printed = build_print(&l, &[], "");
        assert!(normal.ink.iter().zip(&printed.ink).all(|(a, b)| a != b));
    }

    #[test]
    fn svg_never_loads_external_files() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10"><image href="/etc/hostname" width="10" height="10"/></svg>"#;
        let icon = parse_svg(svg).unwrap();
        let b = build(&label("[SVG 1]"), &[Some(icon)], "");
        assert!(!b.ink.iter().any(|p| *p));
    }

    #[test]
    fn preview_matches_bitmap_size() {
        let l = label("Hi");
        let b = build(&l, &[], "");
        let p = preview(&b, &l, 2, 3);
        assert_eq!((p.width as usize, p.height as usize), (b.w * 6, TAPE_HEIGHT_PX * 3));
        assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
    }

    #[test]
    fn barcode_has_bars_and_caption() {
        let l = Label { mode: Mode::Barcode, barcode: "ABC-123".into(), ..Label::default() };
        let b = build(&l, &[], "");
        let caption_ink = (22..HEAD_PX).flat_map(|y| (0..b.w).map(move |x| (x, y))).filter(|(x, y)| b.ink[y * b.w + x]).count();
        assert!(caption_ink > 10);
    }

    fn svg(attributes: &str, body: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {attributes}>{body}</svg>"#)
    }

    #[test]
    fn icons_keep_their_proportions() {
        let wide = parse_svg(&svg(r#"viewBox="0 0 40 10""#, r#"<rect width="40" height="10"/>"#)).unwrap();
        let bitmap = icon_bitmap(&wide, 20);
        assert_eq!((bitmap.w, bitmap.h), (80, 20));
        assert!(bitmap.ink.iter().all(|p| *p));
    }

    #[test]
    fn white_artwork_prints_as_silhouette() {
        let white = parse_svg(&svg(r#"viewBox="0 0 10 10""#, r##"<rect width="5" height="10" fill="#fff"/>"##)).unwrap();
        assert_eq!(icon_bitmap(&white, 10).ink.iter().filter(|p| **p).count(), 50);
    }

    #[test]
    fn import_crops_empty_pages_and_rejects_blank_files() {
        let page = svg(r#"width="210" height="297""#, r#"<rect x="50" y="60" width="30" height="20"/>"#);
        let icon = parse_svg(&import_svg(&page).unwrap()).unwrap();
        assert_eq!((icon.size().width(), icon.size().height()), (30.0, 20.0));
        assert!(icon_bitmap(&icon, 20).ink.iter().all(|p| *p));
        assert!(import_svg(&svg(r#"viewBox="0 0 10 10""#, "")).is_err());
        assert!(import_svg(&svg(r#"viewBox="0 0 10 10""#, "<text>Hi</text>")).is_err());
    }

    #[test]
    fn hiding_line_two_does_not_move_its_icons() {
        let icons = [Some(parse_svg(&svg(r#"viewBox="0 0 1 1""#, r#"<rect width="1" height="1"/>"#)).unwrap())];
        let plain = label("A");
        let hidden = Label { line2: "[SVG 1]".into(), ..plain.clone() };
        assert_eq!(build(&hidden, &icons, ""), build(&plain, &[], ""));
    }
}
