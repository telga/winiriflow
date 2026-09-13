use std::sync::atomic::{AtomicU32, Ordering};

static LAST_SEEN: AtomicU32 = AtomicU32::new(0);
static IGNORE_NEXT: AtomicU32 = AtomicU32::new(0);

#[cfg(windows)]
pub fn poll_text() -> Option<String> {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

    let seq = unsafe { GetClipboardSequenceNumber() };
    let last = LAST_SEEN.swap(seq, Ordering::SeqCst);
    if last == 0 || seq == last {
        return None;
    }
    if IGNORE_NEXT.swap(0, Ordering::SeqCst) == seq {
        return None;
    }
    read_text()
}

#[cfg(windows)]
pub fn set_text(text: &str) -> anyhow::Result<()> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        open_clipboard_retry()?;
        let _ = EmptyClipboard();
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes)?;
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            let _ = CloseClipboard();
            anyhow::bail!("GlobalLock failed");
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
        let _ = GlobalUnlock(handle);
        SetClipboardData(CF_UNICODETEXT, HANDLE(handle.0))?;
        CloseClipboard()?;
        IGNORE_NEXT.store(GetClipboardSequenceNumber(), Ordering::SeqCst);
        LAST_SEEN.store(GetClipboardSequenceNumber(), Ordering::SeqCst);
    }
    Ok(())
}

#[cfg(windows)]
fn read_text() -> Option<String> {
    use windows::Win32::System::DataExchange::CloseClipboard;

    unsafe {
        open_clipboard_retry().ok()?;
        if let Some(text) = read_unicode() {
            let _ = CloseClipboard();
            return if text.is_empty() { None } else { Some(text) };
        }
        let text = read_ansi();
        let _ = CloseClipboard();
        text.filter(|t| !t.is_empty())
    }
}

#[cfg(windows)]
fn open_clipboard_retry() -> windows::core::Result<()> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::DataExchange::OpenClipboard;
    for _ in 0..8 {
        if unsafe { OpenClipboard(HWND::default()) }.is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    unsafe { OpenClipboard(HWND::default()) }
}

const CF_UNICODETEXT: u32 = 13;
const CF_TEXT: u32 = 1;

#[cfg(windows)]
unsafe fn read_unicode() -> Option<String> {
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
    if handle.is_invalid() {
        return None;
    }
    let ptr = GlobalLock(HGLOBAL_FROM(handle));
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    let p = ptr as *const u16;
    while *p.add(len) != 0 {
        len += 1;
        if len > 2 * 1024 * 1024 {
            break;
        }
    }
    let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
    let _ = GlobalUnlock(HGLOBAL_FROM(handle));
    Some(text)
}

#[cfg(windows)]
unsafe fn read_ansi() -> Option<String> {
    use windows::Win32::System::DataExchange::GetClipboardData;
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

    let handle = GetClipboardData(CF_TEXT).ok()?;
    if handle.is_invalid() {
        return None;
    }
    let ptr = GlobalLock(HGLOBAL_FROM(handle));
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    let p = ptr as *const u8;
    while *p.add(len) != 0 {
        len += 1;
        if len > 2 * 1024 * 1024 {
            break;
        }
    }
    let text = String::from_utf8_lossy(std::slice::from_raw_parts(p, len)).into_owned();
    let _ = GlobalUnlock(HGLOBAL_FROM(handle));
    Some(text)
}

#[cfg(windows)]
#[allow(non_snake_case)]
fn HGLOBAL_FROM(handle: windows::Win32::Foundation::HANDLE) -> windows::Win32::Foundation::HGLOBAL {
    windows::Win32::Foundation::HGLOBAL(handle.0)
}

#[cfg(not(windows))]
pub fn poll_text() -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn set_text(_text: &str) -> anyhow::Result<()> {
    Ok(())
}
