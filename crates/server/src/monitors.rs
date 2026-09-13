use layout::{NamedRect, Rect, ScreenKind};

#[cfg(windows)]
pub fn enumerate() -> Vec<NamedRect> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
    };

    struct Ctx {
        screens: Vec<NamedRect>,
    }

    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let ctx = &mut *(data.0 as *mut Ctx);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(
            monitor,
            std::ptr::addr_of_mut!(info) as *mut windows::Win32::Graphics::Gdi::MONITORINFO,
        )
        .as_bool()
        {
            let r = info.monitorInfo.rcMonitor;
            let name = String::from_utf16_lossy(
                &info
                    .szDevice
                    .iter()
                    .copied()
                    .take_while(|c| *c != 0)
                    .collect::<Vec<_>>(),
            );
            let id = if name.is_empty() {
                format!("display-{}", ctx.screens.len() + 1)
            } else {
                name.clone()
            };
            ctx.screens.push(NamedRect {
                id,
                name: if name.is_empty() {
                    format!("Display {}", ctx.screens.len() + 1)
                } else {
                    name
                },
                rect: Rect::new(
                    r.left,
                    r.top,
                    r.right.saturating_sub(r.left) as u32,
                    r.bottom.saturating_sub(r.top) as u32,
                ),
                kind: ScreenKind::Host,
            });
        }
        BOOL(1)
    }

    let mut ctx = Ctx { screens: Vec::new() };
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(callback),
            LPARAM(&mut ctx as *mut Ctx as isize),
        );
    }
    if ctx.screens.is_empty() {
        ctx.screens.push(NamedRect {
            id: "primary".into(),
            name: "Windows".into(),
            rect: Rect::new(0, 0, 1920, 1080),
            kind: ScreenKind::Host,
        });
    }
    ctx.screens
}

#[cfg(not(windows))]
pub fn enumerate() -> Vec<NamedRect> {
    vec![NamedRect {
        id: "primary".into(),
        name: "Windows".into(),
        rect: Rect::new(0, 0, 1920, 1080),
        kind: ScreenKind::Host,
    }]
}
