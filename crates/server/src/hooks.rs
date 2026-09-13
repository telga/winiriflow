use crate::net::NetCommand;
use protocol::Message;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub enum HostEvent {
    MouseMove { x: i32, y: i32 },
    MouseRel { dx: i32, dy: i32 },
    MouseButton { button: u8, pressed: bool },
    MouseWheel { dx: f32, dy: f32 },
    Key { vk: u32, pressed: bool, extended: bool },
    EmergencyReturn,
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Local,
    Away { park_x: i32, park_y: i32 },
}

static TX: OnceLock<Mutex<Option<Sender<HostEvent>>>> = OnceLock::new();
static NET: Mutex<Option<Sender<NetCommand>>> = Mutex::new(None);
static MODE: Mutex<Mode> = Mutex::new(Mode::Local);
static RUNNING: AtomicBool = AtomicBool::new(false);
static CONTROLLING: AtomicBool = AtomicBool::new(false);
static LAST_RAW_MS: AtomicU64 = AtomicU64::new(0);
static RAW_OK: AtomicBool = AtomicBool::new(false);
static RAW_HWND: AtomicIsize = AtomicIsize::new(0);
static MODS: AtomicU32 = AtomicU32::new(0);
static SUPER_DOWN: AtomicBool = AtomicBool::new(false);
static AWAY_GEOM: Mutex<Option<AwayGeom>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct AwayGeom {
    vx: f32,
    vy: f32,
    cw: f32,
    ch: f32,
    leave: LeaveDir,
    ret_x: i32,
    ret_y0: i32,
}

#[derive(Clone, Copy)]
enum LeaveDir {
    Left,
    Right,
    Up,
    Down,
}

pub fn raw_input_ok() -> bool {
    RAW_OK.load(Ordering::Relaxed)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn emit(event: HostEvent) {
    if let Some(lock) = TX.get() {
        if let Ok(guard) = lock.lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(event);
            }
        }
    }
}

fn mode() -> Mode {
    *MODE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn bind_net(tx: Sender<NetCommand>) {
    *NET.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
}

pub fn set_controlling(on: bool) {
    CONTROLLING.store(on, Ordering::SeqCst);
    #[cfg(windows)]
    unsafe {
        update_hotkeys(on);
    }
}

fn send_proto(msg: Message) {
    if crate::net::send_fast(msg.clone()) {
        return;
    }
    if let Ok(guard) = NET.lock() {
        if let Some(tx) = guard.as_ref() {
            let _ = tx.send(NetCommand::Send(msg));
        }
    }
}

fn emit_rel(dx: i32, dy: i32) {
    emit(HostEvent::MouseRel { dx, dy });
    if CONTROLLING.load(Ordering::SeqCst) {
        send_proto(Message::MouseRel {
            dx: dx as f32,
            dy: dy as f32,
        });
        if let Ok(mut guard) = AWAY_GEOM.lock() {
            if let Some(geom) = guard.as_mut() {
                geom.vx += dx as f32;
                geom.vy += dy as f32;
                let crossed = match geom.leave {
                    LeaveDir::Left => dx < 0 && geom.vx <= 0.0,
                    LeaveDir::Right => dx > 0 && geom.vx >= geom.cw,
                    LeaveDir::Up => dy < 0 && geom.vy <= 0.0,
                    LeaveDir::Down => dy > 0 && geom.vy >= geom.ch,
                };
                if crossed {
                    let y = geom.ret_y0 + geom.vy.round() as i32;
                    let x = geom.ret_x;
                    drop(guard);
                    force_return_to(x, y);
                    return;
                }
            }
        }
    }
}

fn force_return() {
    force_return_to_park();
}

fn force_return_to_park() {
    CONTROLLING.store(false, Ordering::SeqCst);
    *AWAY_GEOM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    MODS.store(0, Ordering::SeqCst);
    SUPER_DOWN.store(false, Ordering::SeqCst);
    set_local();
    send_proto(Message::Leave);
    emit(HostEvent::EmergencyReturn);
}

fn force_return_to(x: i32, y: i32) {
    CONTROLLING.store(false, Ordering::SeqCst);
    *AWAY_GEOM.lock().unwrap_or_else(|e| e.into_inner()) = None;
    MODS.store(0, Ordering::SeqCst);
    SUPER_DOWN.store(false, Ordering::SeqCst);
    set_local();
    send_proto(Message::Leave);
    warp(x, y);
    emit(HostEvent::EmergencyReturn);
}

pub fn start(tx: Sender<HostEvent>) {
    let _ = TX.set(Mutex::new(Some(tx)));
    RUNNING.store(true, Ordering::SeqCst);
    #[cfg(windows)]
    std::thread::spawn(hook_thread);
}

pub fn arm_leave(vx: f32, vy: f32, client: layout::Rect, host: layout::Rect) {
    let leave = if (client.x - host.right()).abs() <= 96
        || client.x + client.w as i32 / 2 >= host.right() - 96
    {
        LeaveDir::Left
    } else if (client.right() - host.x).abs() <= 96
        || client.x + client.w as i32 / 2 <= host.x + 96
    {
        LeaveDir::Right
    } else if (client.y - host.bottom()).abs() <= 96 {
        LeaveDir::Up
    } else {
        LeaveDir::Down
    };
    let ret_x = match leave {
        LeaveDir::Left => host.right().saturating_sub(81),
        LeaveDir::Right => host.x + 80,
        LeaveDir::Up | LeaveDir::Down => host.x + host.w as i32 / 2,
    };
    *AWAY_GEOM.lock().unwrap_or_else(|e| e.into_inner()) = Some(AwayGeom {
        vx,
        vy,
        cw: client.w as f32,
        ch: client.h as f32,
        leave,
        ret_x,
        ret_y0: host.y,
    });
}

pub fn set_away(_edge_x: i32, _edge_y: i32) {
    let (park_x, park_y) = virtual_center();
    if let Ok(mut mode) = MODE.lock() {
        *mode = Mode::Away { park_x, park_y };
    }
    #[cfg(windows)]
    unsafe {
        trap_cursor(park_x, park_y);
    }
}

fn virtual_center() -> (i32, i32) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        (x + w / 2, y + h / 2)
    }
    #[cfg(not(windows))]
    {
        (960, 540)
    }
}

pub fn set_local() {
    if let Ok(mut mode) = MODE.lock() {
        *mode = Mode::Local;
    }
    #[cfg(windows)]
    unsafe {
        release_cursor();
    }
}

#[cfg(windows)]
unsafe fn trap_cursor(park_x: i32, park_y: i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{ClipCursor, SetCursorPos};
    let _ = SetCursorPos(park_x, park_y);
    let rect = RECT {
        left: park_x,
        top: park_y,
        right: park_x + 2,
        bottom: park_y + 2,
    };
    let _ = ClipCursor(Some(&rect));
}

#[cfg(windows)]
unsafe fn release_cursor() {
    use windows::Win32::UI::WindowsAndMessaging::ClipCursor;
    let _ = ClipCursor(None);
    restore_system_cursors();
}

pub fn cursor_pos() -> Option<(i32, i32)> {
    #[cfg(windows)]
    unsafe {
        let mut pt = windows::Win32::Foundation::POINT::default();
        windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt)
            .ok()
            .map(|_| (pt.x, pt.y))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn warp(x: i32, y: i32) {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y);
    }
}

pub fn current_modifiers() -> u32 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyState, VK_CAPITAL, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
            VK_SHIFT,
        };
        crate::keys::modifiers_from_keys(
            GetAsyncKeyState(i32::from(VK_SHIFT.0)) < 0,
            GetKeyState(i32::from(VK_CAPITAL.0)) as u16 & 1 == 1,
            GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0,
            GetAsyncKeyState(i32::from(VK_MENU.0)) < 0,
            GetAsyncKeyState(i32::from(VK_LWIN.0)) < 0 || GetAsyncKeyState(i32::from(VK_RWIN.0)) < 0,
        )
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[cfg(windows)]
fn hook_thread() {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::{RegisterRawInputDevices, RAWINPUTDEVICE, RIDEV_INPUTSINK};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, RegisterClassW, SetWindowsHookExW,
        ShowWindow, TranslateMessage, UnhookWindowsHookEx, MSG, SW_HIDE, WH_KEYBOARD_LL,
        WH_MOUSE_LL, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
        WNDCLASSW,
    };
    use windows::core::w;

    unsafe {
        let hinst: windows::Win32::Foundation::HINSTANCE =
            GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(raw_wnd_proc),
            hInstance: hinst,
            lpszClassName: w!("WiniriFlowRaw"),
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
            w!("WiniriFlowRaw"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            windows::Win32::Foundation::HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        let _ = ShowWindow(hwnd, SW_HIDE);

        let devices = [
            RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x02,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            },
            RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x06,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            },
        ];
        RAW_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        RAW_OK.store(
            RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32).is_ok()
                && !hwnd.is_invalid(),
            Ordering::SeqCst,
        );

        restore_system_cursors();
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0);
        let key = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), None, 0);
        let mut msg = MSG::default();
        while RUNNING.load(Ordering::SeqCst) && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Ok(h) = mouse {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Ok(h) = key {
            let _ = UnhookWindowsHookEx(h);
        }
        restore_system_cursors();
    }
}

#[cfg(windows)]
unsafe extern "system" fn raw_wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEKEYBOARD,
        RIM_TYPEMOUSE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_HOTKEY, WM_INPUT};

    if msg == WM_HOTKEY {
        force_return();
        return windows::Win32::Foundation::LRESULT(0);
    }

    if msg == WM_INPUT && matches!(mode(), Mode::Away { .. }) {
        let handle = HRAWINPUT(lparam.0 as *mut _);
        let mut size = 0u32;
        let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        let _ = GetRawInputData(handle, RID_INPUT, None, &mut size, header);
        if size > 0 {
            let mut buf = vec![0u8; size as usize];
            if GetRawInputData(
                handle,
                RID_INPUT,
                Some(buf.as_mut_ptr().cast()),
                &mut size,
                header,
            ) != u32::MAX
            {
                let raw = &*(buf.as_ptr() as *const RAWINPUT);
                if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
                    let kb = raw.data.keyboard;
                    let vk = kb.VKey as u32;
                    let make = kb.MakeCode as u32;
                    let up = (kb.Flags as u32 & 1) != 0;
                    if vk == 0x5B || vk == 0x5C || make == 0x5B || make == 0x5C {
                        send_super(!up);
                    }
                } else if raw.header.dwType == RIM_TYPEMOUSE.0 {
                    let mouse = raw.data.mouse;
                    if mouse.usFlags.0 & 0x01 == 0 {
                        let dx = mouse.lLastX;
                        let dy = mouse.lLastY;
                        if dx != 0 || dy != 0 {
                            LAST_RAW_MS.store(now_ms(), Ordering::SeqCst);
                            RAW_OK.store(true, Ordering::SeqCst);
                            emit_rel(dx, dy);
                        }
                    }
                }
            }
        }
        return windows::Win32::Foundation::LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(windows)]
unsafe fn restore_system_cursors() {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_SETCURSORS};
    let _ = SystemParametersInfoW(SPI_SETCURSORS, 0, None, Default::default());
}

#[cfg(windows)]
unsafe fn update_hotkeys(on: bool) {
    use windows::Win32::Foundation::HWND;

    #[link(name = "user32")]
    extern "system" {
        fn RegisterHotKey(hwnd: HWND, id: i32, modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: HWND, id: i32) -> i32;
    }

    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_NOREPEAT: u32 = 0x4000;

    let hwnd = HWND(RAW_HWND.load(Ordering::SeqCst) as *mut _);
    if hwnd.is_invalid() {
        return;
    }
    let _ = UnregisterHotKey(hwnd, 1);
    let _ = UnregisterHotKey(hwnd, 2);
    if on {
        let _ = RegisterHotKey(hwnd, 2, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x08);
    }
}

#[cfg(windows)]
unsafe extern "system" fn mouse_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, MSLLHOOKSTRUCT, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
        WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP,
        WM_XBUTTONDOWN, WM_XBUTTONUP,
    };

    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
    let current = mode();
    let away = matches!(current, Mode::Away { .. });
    let injected = info.flags & 0x01 != 0;

    match wparam.0 as u32 {
        WM_MOUSEMOVE => match current {
            Mode::Local => emit(HostEvent::MouseMove {
                x: info.pt.x,
                y: info.pt.y,
            }),
            Mode::Away { park_x, park_y } => {
                let dx = info.pt.x - park_x;
                let dy = info.pt.y - park_y;
                let raw_recent = now_ms().saturating_sub(LAST_RAW_MS.load(Ordering::SeqCst)) < 40;
                if !injected && !raw_recent && (dx != 0 || dy != 0) {
                    emit_rel(dx, dy);
                }
            }
        },
        WM_LBUTTONDOWN => emit_button(protocol::BTN_LEFT, true),
        WM_LBUTTONUP => emit_button(protocol::BTN_LEFT, false),
        WM_RBUTTONDOWN => emit_button(protocol::BTN_RIGHT, true),
        WM_RBUTTONUP => emit_button(protocol::BTN_RIGHT, false),
        WM_MBUTTONDOWN => emit_button(protocol::BTN_MIDDLE, true),
        WM_MBUTTONUP => emit_button(protocol::BTN_MIDDLE, false),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let hi = ((info.mouseData >> 16) & 0xFFFF) as u16;
            let button = if hi == 1 {
                protocol::BTN_BACK
            } else {
                protocol::BTN_FORWARD
            };
            emit_button(button, wparam.0 as u32 == WM_XBUTTONDOWN);
        }
        WM_MOUSEWHEEL => {
            let delta = (info.mouseData >> 16) as i16 as f32 / 120.0;
            emit_wheel(0.0, delta);
        }
        WM_MOUSEHWHEEL => {
            let delta = (info.mouseData >> 16) as i16 as f32 / 120.0;
            emit_wheel(delta, 0.0);
        }
        _ => {}
    }

    if away {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, wparam, lparam)
}

fn emit_button(button: u8, pressed: bool) {
    emit(HostEvent::MouseButton { button, pressed });
    if CONTROLLING.load(Ordering::SeqCst) {
        send_proto(Message::MouseButton { button, pressed });
    }
}

fn send_super(pressed: bool) {
    if SUPER_DOWN.swap(pressed, Ordering::SeqCst) == pressed {
        return;
    }
    let mods = track_mods(0x5B, pressed);
    send_proto(Message::Key {
        code: 125,
        pressed,
    });
    send_proto(Message::Modifiers {
        depressed: mods,
        latched: 0,
        locked: 0,
        group: 0,
    });
}

fn track_mods(vk: u32, pressed: bool) -> u32 {
    let bit = match vk {
        0x10 | 0xA0 | 0xA1 => 1,   // Shift
        0x14 => 2,                 // Caps
        0x11 | 0xA2 | 0xA3 => 4,   // Ctrl
        0x12 | 0xA4 | 0xA5 => 8,   // Alt
        0x5B | 0x5C => 64,         // Super
        _ => {
            return MODS.load(Ordering::SeqCst);
        }
    };
    let mut mods = MODS.load(Ordering::SeqCst);
    if vk == 0x14 {
        if pressed {
            mods ^= 2;
        }
    } else if pressed {
        mods |= bit;
    } else {
        mods &= !bit;
    }
    MODS.store(mods, Ordering::SeqCst);
    mods
}

fn emit_wheel(dx: f32, dy: f32) {
    emit(HostEvent::MouseWheel { dx, dy });
    if CONTROLLING.load(Ordering::SeqCst) {
        send_proto(Message::MouseWheel { dx, dy });
    }
}

#[cfg(windows)]
unsafe extern "system" fn key_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    let pressed = (info.flags.0 & 0x80) == 0;
    let extended = (info.flags.0 & 0x01) != 0;
    let away = matches!(mode(), Mode::Away { .. });

    let ctrl = GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0;
    let alt = GetAsyncKeyState(i32::from(VK_MENU.0)) < 0;
    let return_key = ctrl && alt && matches!(info.vkCode, 0x08 | 0x13 | 0x50 | 0x91);
    if pressed && away && return_key {
        force_return();
        return LRESULT(1);
    }

    if matches!(
        wparam.0 as u32,
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP
    ) {
        emit(HostEvent::Key {
            vk: info.vkCode,
            pressed,
            extended,
        });
        if away {
            if info.vkCode == 0x5B || info.vkCode == 0x5C || info.scanCode == 0x5B || info.scanCode == 0x5C
            {
                send_super(pressed);
            } else if let Some(code) = crate::keys::vk_to_evdev(info.vkCode, extended) {
                let mods = track_mods(info.vkCode, pressed);
                send_proto(Message::Key { code, pressed });
                send_proto(Message::Modifiers {
                    depressed: mods,
                    latched: 0,
                    locked: 0,
                    group: 0,
                });
            }
        }
    }

    if away {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, wparam, lparam)
}
