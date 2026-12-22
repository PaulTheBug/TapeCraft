//! Visual language: a calm dark workspace with a teal accent taken from the logo.

use iced::widget::{button, container, pick_list, svg, text_editor, text_input};
use iced::{border, color, Background, Border, Color, Font, Shadow, Theme, Vector};
use std::collections::HashMap;
use std::sync::LazyLock;

pub const BG: Color = color!(0x0d0e11);
pub const SURFACE: Color = color!(0x15171c);
pub const RAISED: Color = color!(0x1c1f26);
pub const HOVER: Color = color!(0x252932);
pub const LINE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 0.07 };
pub const TEXT: Color = color!(0xe9eaee);
pub const MUTED: Color = color!(0x8d929e);
pub const ACCENT: Color = color!(0x24c7a6);
pub const ACCENT_DIM: Color = Color { r: 0.141, g: 0.78, b: 0.651, a: 0.16 };
pub const DANGER: Color = color!(0xef5a4f);
pub const WARNING: Color = color!(0xf2b544);

/// Family and weight as declared inside `grotesk-regular.ttf`.
pub const UI_FONT: Font = Font { weight: iced::font::Weight::Medium, ..Font::with_name("Space Grotesk Medium") };
pub const UI_BOLD: Font = Font { weight: iced::font::Weight::Bold, ..Font::with_name("Space Grotesk") };

pub fn theme() -> Theme {
    Theme::custom(
        "TapeCraft",
        iced::theme::Palette { background: BG, text: TEXT, primary: ACCENT, success: ACCENT, warning: WARNING, danger: DANGER },
    )
}

/// Lucide UI icons, tinted at draw time.
static ICONS: LazyLock<HashMap<&'static str, svg::Handle>> = LazyLock::new(|| {
    include_str!("../assets/ui-icons.txt")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(name, svg)| (name, svg::Handle::from_memory(svg.as_bytes().to_vec())))
        .collect()
});

pub fn icon<'a>(name: &str, size: f32, tint: Color) -> iced::widget::Svg<'a> {
    let handle = ICONS.get(name).cloned().unwrap_or_else(|| panic!("unknown UI icon {name}"));
    svg(handle).width(size).height(size).style(move |_, _| svg::Style { color: Some(tint) })
}

pub fn panel(_: &Theme) -> container::Style {
    container::Style { background: Some(SURFACE.into()), border: border::color(LINE).width(1).rounded(14), ..Default::default() }
}

pub fn header(_: &Theme) -> container::Style {
    container::Style {
        background: Some(BG.into()),
        border: Border { color: LINE, width: 0.0, radius: 0.into() },
        ..Default::default()
    }
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(RAISED.into()),
        border: border::color(LINE).width(1).rounded(14),
        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.45), offset: Vector::new(0.0, 12.0), blur_radius: 40.0 },
        text_color: Some(TEXT),
        ..Default::default()
    }
}

pub fn desk(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Gradient(
            iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                .add_stop(0.0, color!(0x181b21))
                .add_stop(1.0, color!(0x111317))
                .into(),
        )),
        border: border::color(LINE).width(1).rounded(18),
        ..Default::default()
    }
}

pub fn tape_shadow(_: &Theme) -> container::Style {
    container::Style {
        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.55), offset: Vector::new(0.0, 10.0), blur_radius: 30.0 },
        border: border::rounded(3),
        ..Default::default()
    }
}

pub fn scrim(_: &Theme) -> container::Style {
    container::Style { background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.6).into()), ..Default::default() }
}

fn base_button(bg: Color, fg: Color, line: Color) -> button::Style {
    button::Style { background: Some(bg.into()), text_color: fg, border: border::color(line).width(1).rounded(10), shadow: Shadow::default(), snap: true }
}

/// Main call to action.
pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered => base_button(color!(0x3ad8b8), BG, Color::TRANSPARENT),
        button::Status::Pressed => base_button(color!(0x1aa98c), BG, Color::TRANSPARENT),
        button::Status::Disabled => base_button(RAISED, MUTED, LINE),
        button::Status::Active => base_button(ACCENT, BG, Color::TRANSPARENT),
    }
}

/// Neutral buttons and chips; `selected` marks the active choice.
pub fn chip(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let mut style = if selected { base_button(ACCENT_DIM, ACCENT, ACCENT) } else { base_button(RAISED, TEXT, LINE) };
        match status {
            button::Status::Hovered if !selected => style.background = Some(HOVER.into()),
            button::Status::Pressed => style.background = Some(BG.into()),
            button::Status::Disabled => style.text_color = MUTED,
            _ => {}
        }
        style
    }
}

/// Borderless icon buttons.
pub fn ghost(_: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered => HOVER,
        button::Status::Pressed => RAISED,
        _ => Color::TRANSPARENT,
    };
    base_button(bg, TEXT, Color::TRANSPARENT)
}

/// Segment inside a segmented control.
pub fn segment(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match (selected, status) {
            (true, _) => HOVER,
            (false, button::Status::Hovered) => RAISED,
            _ => Color::TRANSPARENT,
        };
        let mut style = base_button(bg, if selected { TEXT } else { MUTED }, Color::TRANSPARENT);
        style.border.radius = 8.into();
        style
    }
}

pub fn segmented(_: &Theme) -> container::Style {
    container::Style { background: Some(BG.into()), border: border::color(LINE).width(1).rounded(10), ..Default::default() }
}

pub fn swatch(fill: Background, selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(fill),
        text_color: TEXT,
        border: Border {
            color: if selected { ACCENT } else if status == button::Status::Hovered { MUTED } else { LINE },
            width: if selected { 3.0 } else { 1.0 },
            radius: 999.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    style.background = BG.into();
    style.border = border::color(match status {
        text_input::Status::Focused { .. } => ACCENT,
        text_input::Status::Hovered => color!(0x3a3f4a),
        _ => LINE,
    })
    .width(1)
    .rounded(10);
    style.placeholder = color!(0x5d626d);
    style.selection = Color { a: 0.35, ..ACCENT };
    style
}

/// A multi-line field that looks like [`input`].
pub fn editor(theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let like = input(theme, match status {
        text_editor::Status::Active => text_input::Status::Active,
        text_editor::Status::Hovered => text_input::Status::Hovered,
        text_editor::Status::Focused { is_hovered } => text_input::Status::Focused { is_hovered },
        text_editor::Status::Disabled => text_input::Status::Disabled,
    });
    text_editor::Style { background: like.background, border: like.border, placeholder: like.placeholder, value: like.value, selection: like.selection }
}

pub fn dropdown(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let hovered = matches!(status, pick_list::Status::Hovered);
    pick_list::Style {
        background: if hovered { HOVER } else { RAISED }.into(),
        border: border::color(LINE).width(1).rounded(10),
        ..pick_list::default(theme, status)
    }
}

pub fn progress(_: &Theme) -> iced::widget::progress_bar::Style {
    iced::widget::progress_bar::Style { background: RAISED.into(), bar: ACCENT.into(), border: border::rounded(999) }
}
