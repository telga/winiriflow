#[cfg(not(target_os = "linux"))]
compile_error!(
    "winiriflow-client is the Linux/Niri Wayland client. Build it on CachyOS (or another Linux box running niri). On Windows, build winiriflow-server instead."
);

mod app;
mod clip;
mod config;
mod headless;
mod inject;
mod net;
mod uinput_inject;
mod wayland;

use iced::Font;

fn main() -> iced::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("winiriflow_client=info".parse().unwrap_or_default()),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    if !args.iter().any(|a| a == "--force") && !take_instance_lock() {
        tracing::warn!("another WiniriFlow client is already running; exiting");
        return Ok(());
    }
    let headless = args.iter().any(|a| a == "--headless" || a == "--greeter")
        || (args.iter().any(|a| a == "--tray" || a == "--hidden")
            && std::env::var_os("WAYLAND_DISPLAY").is_none());
    if headless {
        inject::set_headless(true);
        if let Err(err) = headless::run() {
            tracing::error!("{err:#}");
            std::process::exit(1);
        }
        return Ok(());
    }

    winiriflow_tray::init();

    let start_hidden = args.iter().any(|a| a == "--tray" || a == "--hidden");

    iced::daemon(app::App::title, app::App::update, app::App::view)
        .subscription(app::App::subscription)
        .theme(app::App::theme)
        .font(theme::FONT_BYTES)
        .default_font(Font::with_name(theme::FONT_NAME))
        .run_with(move || app::App::new(start_hidden))
}

fn take_instance_lock() -> bool {
    use rustix::fs::{flock, FlockOperation};
    use std::fs::OpenOptions;

    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let path = format!("{dir}/winiriflow-client.lock");
    let Ok(file) = OpenOptions::new().create(true).write(true).open(&path) else {
        return true;
    };
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {
            std::mem::forget(file);
            true
        }
        Err(_) => false,
    }
}
