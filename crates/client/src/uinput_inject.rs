use crate::inject::{Inject, InjectEvent};
use anyhow::{Context, Result};
use protocol::Screen;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

pub fn run(rx: Receiver<Inject>, ev_tx: Sender<InjectEvent>) -> Result<()> {
    let mut device = open_combo().context("open /dev/uinput (chmod 666 or group input)")?;
    // udev/libinput needs a beat before the device is a real keyboard/mouse.
    std::thread::sleep(Duration::from_millis(250));
    let _ = ev_tx.send(InjectEvent::Backend("uinput".into()));
    let _ = ev_tx.send(InjectEvent::Outputs(vec![Screen {
        id: "uinput".into(),
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    }]));
    let _ = ev_tx.send(InjectEvent::Alive);

    loop {
        let cmd = match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(cmd) => cmd,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let _ = ev_tx.send(InjectEvent::Alive);
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        };
        apply(&mut device, cmd)?;
        loop {
            match rx.try_recv() {
                Ok(cmd) => apply(&mut device, cmd)?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
    }
}

fn apply(device: &mut evdev::uinput::VirtualDevice, cmd: Inject) -> Result<()> {
    use evdev::{EventType, InputEvent, RelativeAxisType};
    match cmd {
        Inject::MouseRel { dx, dy } => {
            let mut evs = Vec::new();
            let x = dx.round() as i32;
            let y = dy.round() as i32;
            if x != 0 {
                evs.push(InputEvent::new(EventType::RELATIVE, RelativeAxisType::REL_X.0, x));
            }
            if y != 0 {
                evs.push(InputEvent::new(EventType::RELATIVE, RelativeAxisType::REL_Y.0, y));
            }
            if !evs.is_empty() {
                evs.push(InputEvent::new(EventType::SYNCHRONIZATION, 0, 0));
                let _ = device.emit(&evs);
            }
        }
        Inject::MouseButton { button, pressed } => {
            let code = match button {
                protocol::BTN_RIGHT => 0x111,
                protocol::BTN_MIDDLE => 0x112,
                protocol::BTN_BACK => 0x113,
                protocol::BTN_FORWARD => 0x114,
                _ => 0x110,
            };
            let _ = device.emit(&[
                InputEvent::new(EventType::KEY, code, if pressed { 1 } else { 0 }),
                InputEvent::new(EventType::SYNCHRONIZATION, 0, 0),
            ]);
        }
        Inject::MouseWheel { dx, dy } => {
            let mut evs = Vec::new();
            let y = dy.round() as i32;
            let x = dx.round() as i32;
            if y != 0 {
                evs.push(InputEvent::new(EventType::RELATIVE, RelativeAxisType::REL_WHEEL.0, y));
            }
            if x != 0 {
                evs.push(InputEvent::new(EventType::RELATIVE, 6, x));
            }
            if !evs.is_empty() {
                evs.push(InputEvent::new(EventType::SYNCHRONIZATION, 0, 0));
                let _ = device.emit(&evs);
            }
        }
        Inject::Key { code, pressed } => emit_key(device, code, pressed),
        Inject::Enter { .. }
        | Inject::Leave
        | Inject::Modifiers { .. }
        | Inject::SetClipboard { .. }
        | Inject::Wiggle => {}
    }
    Ok(())
}

pub fn emit_key(device: &mut evdev::uinput::VirtualDevice, code: u16, pressed: bool) {
    use evdev::{EventType, InputEvent};
    let _ = device.emit(&[
        InputEvent::new(EventType::KEY, code, if pressed { 1 } else { 0 }),
        InputEvent::new(EventType::SYNCHRONIZATION, 0, 0),
    ]);
}

pub fn open_uinput_keyboard() -> Option<evdev::uinput::VirtualDevice> {
    open_keys(1..=248).or_else(|| {
        let keys: Vec<u16> = (1u16..=88)
            .chain([
                96, 97, 100, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 119, 125, 126, 127,
            ])
            .collect();
        open_keys(keys)
    })
}

fn open_keys(codes: impl IntoIterator<Item = u16>) -> Option<evdev::uinput::VirtualDevice> {
    use evdev::{uinput::VirtualDeviceBuilder, AttributeSet, Key};
    let mut keys = AttributeSet::<Key>::new();
    for code in codes {
        keys.insert(Key(code));
    }
    VirtualDeviceBuilder::new()
        .ok()?
        .name("WiniriFlow keyboard")
        .with_keys(&keys)
        .ok()?
        .build()
        .ok()
}

fn open_combo() -> Result<evdev::uinput::VirtualDevice> {
    use evdev::{uinput::VirtualDeviceBuilder, AttributeSet, Key, RelativeAxisType};
    let mut keys = AttributeSet::<Key>::new();
    for code in 1u16..=248 {
        keys.insert(Key(code));
    }
    keys.insert(Key::BTN_LEFT);
    keys.insert(Key::BTN_RIGHT);
    keys.insert(Key::BTN_MIDDLE);
    keys.insert(Key(0x113));
    keys.insert(Key(0x114));
    let mut rel = AttributeSet::<RelativeAxisType>::new();
    rel.insert(RelativeAxisType::REL_X);
    rel.insert(RelativeAxisType::REL_Y);
    rel.insert(RelativeAxisType::REL_WHEEL);
    rel.insert(RelativeAxisType(6));
    VirtualDeviceBuilder::new()
        .context("uinput builder")?
        .name("WiniriFlow")
        .with_keys(&keys)
        .context("uinput keys")?
        .with_relative_axes(&rel)
        .context("uinput axes")?
        .build()
        .context("uinput build")
}
