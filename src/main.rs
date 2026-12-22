//! TapeCraft — a native desktop label studio for the DYMO LetraTag 200B.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod ble;
mod field;
mod store;
mod theme;

use tapecraft_core::{batch, fonts, label, library, protocol, render, share};

fn main() -> iced::Result {
    let mut application = iced::application(app::App::boot, app::App::update, app::App::view)
        .title(app::App::title)
        .subscription(app::App::subscription)
        .theme(|_: &app::App| theme::theme())
        .font(include_bytes!("../assets/fonts/grotesk-regular.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/grotesk-bold.ttf").as_slice())
        .default_font(theme::UI_FONT)
        .window(iced::window::Settings {
            size: iced::Size::new(1320.0, 860.0),
            min_size: Some(iced::Size::new(980.0, 640.0)),
            icon: iced::window::icon::from_file_data(include_bytes!("../assets/icon.png"), None).ok(),
            // Matches the installed tapecraft.desktop, so docks show the right name and icon.
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "tapecraft".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .antialiasing(true);
    // Symbol and emoji fonts, so pickers show the same glyphs the label prints.
    for font in crate::fonts::EMBEDDED_FALLBACKS {
        application = application.font(*font);
    }
    application.run()
}
