#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod canvas;
mod clipboard;
mod config;
mod hooks;
mod keys;
mod monitors;
mod net;

use iced::Font;

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("winiriflow_server=info".parse().unwrap_or_default()),
        )
        .init();

    let start_hidden = std::env::args().any(|a| a == "--tray" || a == "--hidden");

    iced::daemon(app::App::title, app::App::update, app::App::view)
        .subscription(app::App::subscription)
        .theme(app::App::theme)
        .font(theme::FONT_BYTES)
        .default_font(Font::with_name(theme::FONT_NAME))
        .run_with(move || app::App::new(start_hidden))
}
