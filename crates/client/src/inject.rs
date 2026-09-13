use protocol::Screen;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

static HEADLESS: AtomicBool = AtomicBool::new(false);

pub fn set_headless(on: bool) {
    HEADLESS.store(on, Ordering::SeqCst);
}

pub fn is_headless() -> bool {
    HEADLESS.load(Ordering::SeqCst)
}

// Screen is used by InjectEvent::Outputs on Linux.

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum Inject {
    Enter { x: f32, y: f32 },
    Leave,
    MouseRel { dx: f32, dy: f32 },
    MouseButton { button: u8, pressed: bool },
    MouseWheel { dx: f32, dy: f32 },
    Key { code: u16, pressed: bool },
    Modifiers {
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    },
    SetClipboard { mime: String, data: Vec<u8> },
    Wiggle,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum InjectEvent {
    Outputs(Vec<Screen>),
    Clipboard { mime: String, data: Vec<u8> },
    Error(String),
    Backend(String),
    Applied(u64),
    Alive,
}

pub struct Injector {
    tx: Sender<Inject>,
}

impl Injector {
    pub fn start(ev_tx: Sender<InjectEvent>) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                backend_loop(rx, ev_tx.clone())
            }));
            match result {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    tracing::error!("input backend: {err:#}");
                    let _ = ev_tx.send(InjectEvent::Error(err.to_string()));
                }
                Err(_) => {
                    let _ = ev_tx.send(InjectEvent::Error(
                        "Wayland input thread panicked".into(),
                    ));
                }
            }
        });
        Self { tx }
    }

    pub fn send(&self, ev: Inject) {
        let _ = self.tx.send(ev);
    }

    pub fn sender(&self) -> Sender<Inject> {
        self.tx.clone()
    }
}

impl Inject {
    pub fn from_input(msg: &protocol::Message) -> Option<Self> {
        match msg {
            protocol::Message::Enter { x, y, .. } => Some(Inject::Enter { x: *x, y: *y }),
            protocol::Message::Leave => Some(Inject::Leave),
            protocol::Message::MouseRel { dx, dy } => {
                Some(Inject::MouseRel { dx: *dx, dy: *dy })
            }
            protocol::Message::MouseButton { button, pressed } => {
                Some(Inject::MouseButton {
                    button: *button,
                    pressed: *pressed,
                })
            }
            protocol::Message::MouseWheel { dx, dy } => {
                Some(Inject::MouseWheel { dx: *dx, dy: *dy })
            }
            protocol::Message::Key { code, pressed } => {
                Some(Inject::Key {
                    code: *code,
                    pressed: *pressed,
                })
            }
            protocol::Message::Clipboard { mime, data, .. } => Some(Inject::SetClipboard {
                mime: mime.clone(),
                data: data.clone(),
            }),
            protocol::Message::Modifiers {
                depressed,
                latched,
                locked,
                group,
            } => Some(Inject::Modifiers {
                depressed: *depressed,
                latched: *latched,
                locked: *locked,
                group: *group,
            }),
            _ => None,
        }
    }
}

fn backend_loop(rx: Receiver<Inject>, ev_tx: Sender<InjectEvent>) -> anyhow::Result<()> {
    if is_headless() || std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return crate::uinput_inject::run(rx, ev_tx);
    }
    crate::wayland::run(rx, ev_tx)
}
