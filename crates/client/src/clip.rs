use crate::inject::InjectEvent;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub type ClipMem = Arc<Mutex<Option<Vec<u8>>>>;

pub fn remember(slot: &ClipMem, data: &[u8]) {
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(data.to_vec());
    }
}

pub fn wl_copy(data: &[u8]) -> bool {
    let mut child = match Command::new("wl-copy")
        .args(["-n", "-t", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(data);
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

pub fn spawn_watch(ev_tx: Sender<InjectEvent>, slot: ClipMem) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(280));
            let Ok(out) = Command::new("wl-paste")
                .args(["-n", "-t", "text"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .output()
            else {
                continue;
            };
            if !out.status.success() || out.stdout.is_empty() {
                continue;
            }
            let buf = out.stdout;
            let mut guard = match slot.lock() {
                Ok(g) => g,
                Err(_) => continue,
            };
            if guard.as_ref() == Some(&buf) {
                continue;
            }
            *guard = Some(buf.clone());
            drop(guard);
            let _ = ev_tx.send(InjectEvent::Clipboard {
                mime: "text/plain;charset=utf-8".into(),
                data: buf,
            });
        }
    });
}
