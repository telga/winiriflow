use anyhow::{Context, Result};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use theme::StatusKind;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

thread_local! {
    static TRAY: RefCell<Option<TrayHandle>> = const { RefCell::new(None) };
    static TRAY_DISABLED: RefCell<bool> = const { RefCell::new(false) };
}

pub struct TrayHandle {
    icon: TrayIcon,
    open: MenuItem,
    pause: MenuItem,
    quit: MenuItem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Pause,
    Quit,
}

pub fn init() {
    #[cfg(target_os = "linux")]
    let _ = init_gtk();
}

pub fn ensure(tooltip: &str, status: StatusKind) -> Result<()> {
    if tray_disabled() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if !init_gtk() {
        disable_tray();
        anyhow::bail!("gtk init failed; tray disabled, window still works");
    }
    TRAY.with(|slot| {
        if slot.borrow().is_some() {
            return Ok(());
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| create(tooltip, status))) {
            Ok(Ok(handle)) => {
                *slot.borrow_mut() = Some(handle);
                Ok(())
            }
            Ok(Err(err)) => {
                disable_tray();
                Err(err)
            }
            Err(_) => {
                disable_tray();
                anyhow::bail!("tray creation panicked; window still works")
            }
        }
    })
}

fn tray_disabled() -> bool {
    TRAY_DISABLED.with(|f| *f.borrow())
}

fn disable_tray() {
    TRAY_DISABLED.with(|f| *f.borrow_mut() = true);
}

#[cfg(target_os = "linux")]
fn init_gtk() -> bool {
    use std::sync::OnceLock;
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("GDK_BACKEND").is_none()
        {
            std::env::set_var("GDK_BACKEND", "wayland");
        }
        gtk::init().is_ok()
    })
}

pub fn set_status(tooltip: &str, status: StatusKind) {
    TRAY.with(|slot| {
        if let Some(handle) = slot.borrow_mut().as_mut() {
            let _ = handle.icon.set_tooltip(Some(tooltip));
            if let Ok(icon) = make_icon(status) {
                let _ = handle.icon.set_icon(Some(icon));
            }
        }
    });
}

pub fn set_pause_label(label: &str) {
    TRAY.with(|slot| {
        if let Some(handle) = slot.borrow_mut().as_mut() {
            handle.pause.set_text(label);
        }
    });
}

pub fn poll() -> Option<TrayAction> {
    #[cfg(target_os = "linux")]
    if gtk::is_initialized() {
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }
    if tray_disabled() {
        return None;
    }
    if let Ok(event) = TrayIconEvent::receiver().try_recv() {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            return Some(TrayAction::Open);
        }
    }
    if let Ok(event) = MenuEvent::receiver().try_recv() {
        return TRAY.with(|slot| {
            slot.borrow().as_ref().and_then(|handle| {
                if event.id == handle.open.id() {
                    Some(TrayAction::Open)
                } else if event.id == handle.pause.id() {
                    Some(TrayAction::Pause)
                } else if event.id == handle.quit.id() {
                    Some(TrayAction::Quit)
                } else {
                    let _ = MenuId::from(event.id);
                    None
                }
            })
        });
    }
    None
}

fn create(tooltip: &str, status: StatusKind) -> Result<TrayHandle> {
    let open = MenuItem::new("Open", true, None);
    let pause = MenuItem::new("Pause", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::with_items(&[
        &open,
        &pause,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .context("build tray menu")?;

    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip(tooltip)
        .with_icon(make_icon(status)?)
        .build()
        .context("create tray icon")?;

    Ok(TrayHandle {
        icon,
        open,
        pause,
        quit,
    })
}

pub fn make_icon(status: StatusKind) -> Result<Icon> {
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let accent = match status {
        StatusKind::Connected => (56u8, 189, 248),
        StatusKind::Waiting => (251, 191, 36),
        StatusKind::Error => (251, 96, 118),
        StatusKind::Idle => (148, 163, 184),
    };
    for y in 0..size {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            let dx = x as i32 - 15;
            let dy = y as i32 - 15;
            let r2 = dx * dx + dy * dy;
            if r2 <= 14 * 14 {
                // slate disc
                rgba[i] = 30;
                rgba[i + 1] = 41;
                rgba[i + 2] = 59;
                rgba[i + 3] = 255;
            }
            if r2 <= 6 * 6 {
                rgba[i] = accent.0;
                rgba[i + 1] = accent.1;
                rgba[i + 2] = accent.2;
                rgba[i + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, size, size).context("tray rgba icon")
}

pub fn exe_path() -> Result<PathBuf> {
    std::env::current_exe().context("current exe")
}

#[cfg(windows)]
pub fn autostart_enabled(app_id: &str) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
    };

    unsafe {
        let mut key = Default::default();
        let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_READ, &mut key).0 != ERROR_SUCCESS.0
        {
            return false;
        }
        let name = to_wide(app_id);
        let mut ty = REG_SZ;
        let mut size = 0u32;
        let status = RegQueryValueExW(key, windows::core::PCWSTR(name.as_ptr()), None, Some(&mut ty), None, Some(&mut size));
        let _ = windows::Win32::System::Registry::RegCloseKey(key);
        status.is_ok() && size > 0
    }
}

#[cfg(windows)]
pub fn set_autostart(app_id: &str, exe: &Path, args: &str, enabled: bool) -> Result<()> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY_CURRENT_USER, KEY_WRITE, REG_SZ,
        REG_OPTION_NON_VOLATILE,
    };

    let command = format!("\"{}\" {args}", exe.display());
    unsafe {
        let mut key = Default::default();
        let path = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path,
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
        .ok()
        .context("open Run key")?;
        let name = to_wide(app_id);
        if enabled {
            let value = to_wide(&command);
            let bytes: &[u8] = std::slice::from_raw_parts(
                value.as_ptr() as *const u8,
                value.len() * 2,
            );
            RegSetValueExW(key, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .context("set Run value")?;
        } else {
            let _ = RegDeleteValueW(key, PCWSTR(name.as_ptr()));
        }
        let _ = windows::Win32::System::Registry::RegCloseKey(key);
    }
    Ok(())
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(not(windows))]
pub fn autostart_enabled(app_id: &str) -> bool {
    desktop_path(app_id).is_file()
}

#[cfg(not(windows))]
pub fn set_autostart(app_id: &str, exe: &Path, args: &str, enabled: bool) -> Result<()> {
    let path = desktop_path(app_id);
    if enabled {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let body = format!(
            "[Desktop Entry]\nType=Application\nName=WiniriFlow\nComment=Share keyboard and mouse with Windows\nExec=\"{exe}\" {args}\nIcon=input-keyboard\nTerminal=false\nX-GNOME-Autostart-enabled=true\nStartupNotify=false\n",
            exe = exe.display(),
            args = args
        );
        std::fs::write(&path, body)?;
    } else if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn desktop_path(app_id: &str) -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
        });
    base.join("autostart").join(format!("{app_id}.desktop"))
}
