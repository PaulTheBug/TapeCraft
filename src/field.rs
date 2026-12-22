//! Icons inside the text fields.
//!
//! A label stores inline icons as `[SVG n]` tokens. While editing, each one is a
//! single private-use character whose glyph is the icon itself, provided by a tiny
//! font built on the fly. Typing, selecting, cutting and pasting therefore treat
//! an icon like any other letter.

use crate::label::Label;
use crate::render::{self, Icon};
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{layout, mouse, renderer, text, Clipboard, Layout, Shell};
use iced::widget::text_input::{self, cursor, TextInput, Value};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

/// Same weight as the UI font: fallback looks there first, so icons are found
/// without probing every font on the system.
const ICON_FONT_WEIGHT: u16 = 500;

/// Supplementary private-use plane B, which icon fonts in the wild leave alone.
const FIRST_GLYPH: u32 = 0x10_0000;

/// Every icon that appeared inline this session; the position is its character.
#[derive(Default)]
pub struct InlineIcons {
    svgs: Vec<String>,
}

impl InlineIcons {
    /// The character that stands for this icon, creating it on first use.
    pub fn glyph(&mut self, svg: &str, icon: &Icon) -> char {
        let index = self.svgs.iter().position(|s| s == svg).unwrap_or_else(|| {
            let index = self.svgs.len();
            text_system().write().expect("font system").load_font(Cow::Owned(icon_font(glyph_at(index), icon)));
            self.svgs.push(svg.to_owned());
            index
        });
        glyph_at(index)
    }

    fn index_of(&self, c: char) -> Option<usize> {
        let index = (c as u32).checked_sub(FIRST_GLYPH)? as usize;
        (index < self.svgs.len()).then_some(index)
    }

    /// A stored line as shown in its field: `[SVG n]` becomes the icon.
    pub fn show(&mut self, line: &str, svgs: &[String], icons: &[Option<Icon>]) -> String {
        render::parse_runs(line, icons)
            .into_iter()
            .map(|run| match run.icon_index.and_then(|i| Some((svgs.get(i)?, icons[i].as_ref()?))) {
                Some((svg, icon)) => self.glyph(svg, icon).to_string(),
                None => run.text.to_owned(),
            })
            .collect()
    }

    /// Writes edited fields back to the label. Icons deleted from the text leave the
    /// label; icons that never were in the text (they lead line 1) stay.
    pub fn store(&mut self, label: &mut Label, icons: &[Option<Icon>], fields: [&str; 2]) {
        let was_inline: HashSet<usize> =
            [&label.line1, &label.line2].into_iter().flat_map(|l| render::parse_runs(l, icons)).filter_map(|r| r.icon_index).collect();
        // Hand-typed `[SVG n]` tokens turn into icons here.
        let fields = fields.map(|f| self.show(f, &label.custom_icon_svgs, icons));
        let used: Vec<&String> = fields.iter().flat_map(|f| f.chars()).filter_map(|c| Some(&self.svgs[self.index_of(c)?])).collect();

        let mut index = 0;
        label.custom_icon_svgs.retain(|svg| {
            index += 1;
            !was_inline.contains(&(index - 1)) || used.contains(&svg)
        });
        for svg in used {
            if !label.custom_icon_svgs.contains(svg) {
                label.custom_icon_svgs.push(svg.clone());
            }
        }
        let [line1, line2] = fields.map(|field| {
            let mut line = String::with_capacity(field.len());
            for c in field.chars() {
                let position = self.index_of(c).and_then(|i| label.custom_icon_svgs.iter().position(|s| *s == self.svgs[i]));
                match position {
                    Some(n) => line.push_str(&format!("[SVG {}]", n + 1)),
                    None => line.push(c),
                }
            }
            line
        });
        (label.line1, label.line2) = (line1, line2);
    }
}

fn glyph_at(index: usize) -> char {
    char::from_u32(FIRST_GLYPH + index as u32).expect("plane 16 has room for 65k icons")
}

fn text_system() -> &'static std::sync::RwLock<iced::advanced::graphics::text::FontSystem> {
    iced::advanced::graphics::text::font_system()
}

/// Replaces the characters in `range` and returns the new text and cursor position.
/// Positions count characters as the text field does.
pub fn splice(field: &str, range: Range<usize>, insert: &str) -> (String, usize) {
    let mut value = Value::new(field);
    let (start, end) = (range.start.min(value.len()), range.end.min(value.len()));
    value.remove_many(start, end);
    let inserted = Value::new(insert);
    let position = start + inserted.len();
    value.insert_many(start, inserted);
    (value.to_string(), position)
}

pub fn length(field: &str) -> usize {
    Value::new(field).len()
}

// ───────────────────────────── one-glyph font ─────────────────────────────

/// Builds a TrueType font whose only character is `c`, drawn as `icon`. The outline
/// is traced from the print raster, so it needs no curve or stroke conversion.
fn icon_font(c: char, icon: &Icon) -> Vec<u8> {
    const ROWS: usize = 64;
    const UNIT: i16 = 16; // 64 rows × 16 = 1024 units per em
    const DESCENT: i16 = 200;
    const BEARING: i16 = 64;

    let art = render::icon_bitmap(icon, ROWS);
    // One rectangle per horizontal run of ink: (x0, x1, top, bottom).
    let mut runs: Vec<[i16; 4]> = Vec::new();
    for y in 0..art.h {
        let row = &art.ink[y * art.w..(y + 1) * art.w];
        let top = (ROWS - y) as i16 * UNIT - DESCENT;
        let mut x = 0;
        for run in row.chunk_by(|a, b| a == b) {
            if run[0] {
                runs.push([BEARING + x as i16 * UNIT, BEARING + (x + run.len()) as i16 * UNIT, top, top - UNIT]);
            }
            x += run.len();
        }
    }
    runs.truncate(16_000); // point indices are 16-bit
    let advance = art.w as i16 * UNIT + 2 * BEARING;
    let (ascent, descent) = (1024 - DESCENT, -DESCENT);
    let bbox = [0, descent, advance, ascent];

    let mut glyf = Table::default();
    glyf.i16s(&[runs.len() as i16]).i16s(&bbox);
    for i in 0..runs.len() {
        glyf.u16s(&[(i * 4 + 3) as u16]);
    }
    glyf.u16s(&[0]);
    glyf.0.extend(std::iter::repeat_n(1u8, runs.len() * 4)); // all points on-curve, 16-bit deltas
    for axis in [|r: &[i16; 4]| [r[0], r[1], r[1], r[0]], |r: &[i16; 4]| [r[2], r[2], r[3], r[3]]] {
        let mut last = 0;
        for point in runs.iter().flat_map(axis) {
            glyf.i16s(&[point - last]);
            last = point;
        }
    }
    let mut cmap = Table::default();
    cmap.u16s(&[0, 1, 3, 10]).u32s(&[12]).u16s(&[12, 0]).u32s(&[28, 0, 1, c as u32, c as u32, 1]);
    let mut head = Table::default();
    head.u32s(&[0x10000, 0x10000, 0, 0x5F0F_3CF5]).u16s(&[0, 1024]).u32s(&[0; 4]).i16s(&bbox).i16s(&[0, 8, 2, 1, 0]);
    let mut hhea = Table::default();
    hhea.u32s(&[0x10000]).i16s(&[ascent, descent, 0, advance, 0, 0, advance, 1, 0, 0, 0, 0, 0, 0, 0, 2]);
    let mut hmtx = Table::default();
    hmtx.i16s(&[advance, 0, advance, BEARING]);
    let mut loca = Table::default();
    loca.u32s(&[0, 0, glyf.0.len() as u32]);
    let mut maxp = Table::default();
    maxp.u32s(&[0x10000]).u16s(&[2, (runs.len() * 4) as u16, runs.len() as u16, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut os2 = Table::default();
    os2.i16s(&[0, advance]).u16s(&[ICON_FONT_WEIGHT, 5]).i16s(&[0; 27]).u16s(&[0x40, 0xFFFF, 0xFFFF]);
    os2.i16s(&[ascent, descent, 0, ascent, -descent]);
    let mut post = Table::default();
    post.u32s(&[0x30000, 0, 0, 0, 0, 0, 0, 0]);

    let family: Vec<u16> = format!("TapeCraftIcon{:X}", c as u32).encode_utf16().collect();
    let bytes = (family.len() * 2) as u16;
    let mut name = Table::default();
    name.u16s(&[0, 3, 6 + 3 * 12]);
    for id in [1, 4, 6] {
        name.u16s(&[3, 1, 0x409, id, bytes, 0]);
    }
    name.u16s(&family);

    let tables = [
        (b"OS/2", os2), (b"cmap", cmap), (b"glyf", glyf), (b"head", head), (b"hhea", hhea),
        (b"hmtx", hmtx), (b"loca", loca), (b"maxp", maxp), (b"name", name), (b"post", post),
    ];
    let mut font = Table::default();
    font.u32s(&[0x10000]).u16s(&[tables.len() as u16, 128, 3, tables.len() as u16 * 16 - 128]);
    let mut offset = 12 + tables.len() * 16;
    for (tag, table) in &tables {
        font.0.extend_from_slice(*tag);
        font.u32s(&[0, offset as u32, table.0.len() as u32]);
        offset += table.0.len().next_multiple_of(4);
    }
    for (_, table) in tables {
        font.0.extend(table.0);
        font.0.resize(font.0.len().next_multiple_of(4), 0);
    }
    font.0
}

/// Big-endian byte buffer.
#[derive(Default)]
struct Table(Vec<u8>);

impl Table {
    fn u16s(&mut self, values: &[u16]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        self
    }
    fn i16s(&mut self, values: &[i16]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        self
    }
    fn u32s(&mut self, values: &[u32]) -> &mut Self {
        self.0.extend(values.iter().flat_map(|v| v.to_be_bytes()));
        self
    }
}

// ───────────────────────────── cursor tracking ─────────────────────────────

/// A text input that reports its cursor, which iced keeps private, so icons can be
/// inserted where the user is typing. Behaves exactly like the wrapped input.
pub struct TrackedInput<'a, Message> {
    input: TextInput<'a, Message>,
    value: Value,
    known: Range<usize>,
    on_cursor: Box<dyn Fn(Range<usize>) -> Message + 'a>,
}

/// `known` is the cursor the application already has; only changes are reported.
pub fn tracked<'a, Message: Clone + 'a>(
    input: TextInput<'a, Message>,
    value: &str,
    known: Range<usize>,
    on_cursor: impl Fn(Range<usize>) -> Message + 'a,
) -> Element<'a, Message> {
    Element::new(TrackedInput { input, value: Value::new(value), known, on_cursor: Box::new(on_cursor) })
}

type InputState = text_input::State<<Renderer as text::Renderer>::Paragraph>;

impl<Message: Clone> TrackedInput<'_, Message> {
    fn inner(&self) -> &dyn Widget<Message, Theme, Renderer> {
        &self.input
    }
    fn inner_mut(&mut self) -> &mut dyn Widget<Message, Theme, Renderer> {
        &mut self.input
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for TrackedInput<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.inner().tag()
    }
    fn state(&self) -> tree::State {
        self.inner().state()
    }
    fn diff(&self, tree: &mut Tree) {
        self.inner().diff(tree)
    }
    fn size(&self) -> Size<Length> {
        self.inner().size()
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.inner_mut().layout(tree, renderer, limits)
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner().draw(tree, renderer, theme, style, layout, cursor, viewport)
    }
    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.inner_mut().operate(tree, layout, renderer, operation)
    }
    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &Renderer) -> mouse::Interaction {
        self.inner().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.inner_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        let state = tree.state.downcast_ref::<InputState>();
        if !state.is_focused() {
            return;
        }
        // Right after an edit `value` is one step behind; the redraw that follows settles it.
        let now = match state.cursor().state(&self.value) {
            cursor::State::Index(i) => i..i,
            cursor::State::Selection { start, end } => start.min(end)..start.max(end),
        };
        if now != self.known {
            self.known = now.clone();
            shell.publish((self.on_cursor)(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="2" height="2"/></svg>"#;
    const BAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 2"><rect width="8" height="2"/></svg>"#;

    fn parsed(label: &Label) -> Vec<Option<Icon>> {
        label.custom_icon_svgs.iter().map(|s| render::parse_svg(s).ok()).collect()
    }

    fn edit(icons: &mut InlineIcons, label: &mut Label, line1: &str) {
        let trees = parsed(label);
        icons.store(label, &trees, [line1, ""]);
    }

    #[test]
    fn icons_behave_like_letters() {
        let mut inline = InlineIcons::default();
        let mut label = Label::default();
        let dot = inline.glyph(DOT, &render::parse_svg(DOT).unwrap());
        let bar = inline.glyph(BAR, &render::parse_svg(BAR).unwrap());

        edit(&mut inline, &mut label, &format!("A{dot}B{bar}{dot}"));
        assert_eq!(label.line1, "A[SVG 1]B[SVG 2][SVG 1]");
        assert_eq!(label.custom_icon_svgs, [DOT, BAR]);
        let trees = parsed(&label);
        assert_eq!(inline.show(&label.line1, &label.custom_icon_svgs, &trees), format!("A{dot}B{bar}{dot}"));

        // Cutting an icon removes it from the label and renumbers the rest…
        edit(&mut inline, &mut label, &format!("AB{bar}"));
        assert_eq!((label.line1.as_str(), label.custom_icon_svgs.len()), ("AB[SVG 1]", 1));
        // …and pasting brings it back.
        edit(&mut inline, &mut label, &format!("{dot}AB{bar}"));
        assert_eq!(label.line1, "[SVG 2]AB[SVG 1]");
    }

    #[test]
    fn typed_tokens_still_work_and_leading_icons_survive_edits() {
        let mut inline = InlineIcons::default();
        let mut label = Label { line1: "A".into(), custom_icon_svgs: vec![DOT.into(), BAR.into()], ..Label::default() };
        edit(&mut inline, &mut label, "AB [SVG 7]");
        assert_eq!((label.line1.as_str(), label.custom_icon_svgs.len()), ("AB [SVG 7]", 2));
        edit(&mut inline, &mut label, "A[SVG 2]");
        assert_eq!((label.line1.as_str(), label.custom_icon_svgs.len()), ("A[SVG 2]", 2));
        edit(&mut inline, &mut label, "A");
        assert_eq!(label.custom_icon_svgs, [DOT]);
    }

    #[test]
    fn splices_at_the_cursor() {
        assert_eq!(splice("Grüße", 2..4, "★"), ("Gr★e".into(), 3));
        assert_eq!(splice("ab", 9..9, "👍"), ("ab👍".into(), 3));
    }
}
