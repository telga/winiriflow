use crate::inject::{Inject, InjectEvent};
use anyhow::{Context, Result};
use protocol::Screen;
use rustix::pipe::pipe;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{SystemTime, UNIX_EPOCH};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_output::{self, WlOutput},
    wl_pointer::{Axis, AxisSource, ButtonState},
    wl_registry,
    wl_seat::{self, WlSeat},
};
use wayland_client::{event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::{self, ZwpVirtualKeyboardManagerV1},
    zwp_virtual_keyboard_v1::{self, ZwpVirtualKeyboardV1},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::{self, ZwlrVirtualPointerV1},
};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const BTN_SIDE: u32 = 0x113;
const BTN_EXTRA: u32 = 0x114;

pub fn run(rx: Receiver<Inject>, ev_tx: Sender<InjectEvent>) -> Result<()> {
    let conn = Connection::connect_to_env().context("connect to Wayland")?;
    let (globals, mut queue): (_, EventQueue<State>) =
        registry_queue_init::<State>(&conn).context("wayland registry")?;
    let qh = queue.handle();

    let seat: WlSeat = globals.bind(&qh, 1..=10, ()).context("bind wl_seat")?;
    let ptr_mgr: ZwlrVirtualPointerManagerV1 = globals
        .bind(&qh, 1..=2, ())
        .context("bind zwlr_virtual_pointer_manager_v1 (niri should expose this)")?;
    let kbd_mgr: Option<ZwpVirtualKeyboardManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
    let data_mgr: Option<ExtDataControlManagerV1> = globals.bind(&qh, 1..=1, ()).ok();

    // Pointer first. Keymap, clipboard, uinput, and roundtrip have all
    // wedged this thread before and left motion sitting in the channel.
    let keyboard = kbd_mgr
        .as_ref()
        .map(|mgr| mgr.create_virtual_keyboard(&seat, &qh, ()));
    let pointer = ptr_mgr.create_virtual_pointer(Some(&seat), &qh, ());
    bind_outputs(&globals, &qh);

    let mut state = State {
        ev_tx: ev_tx.clone(),
        outputs: Vec::new(),
        pointer: Some(pointer),
        keyboard,
        data_mgr,
        device: None,
        pending_offer: None,
        pending_clip_offer: None,
        offer_mimes: Vec::new(),
        clip_data: None,
        clip_mime: "text/plain;charset=utf-8".into(),
        last_clip: None,
        clip_source: None,
        receiving: false,
        cursor_x: 0.0,
        cursor_y: 0.0,
        uinput: None,
        uinput_kbd: crate::uinput_inject::open_uinput_keyboard(),
        keymap_fd: None,
        xkb_mods: 0,
        clip_shared: crate::clip::ClipMem::new(std::sync::Mutex::new(None)),
    };
    if state.uinput_kbd.is_some() {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let _ = ev_tx.send(InjectEvent::Backend("pointer + uinput keys".into()));
    }
    if let Some(kb) = &state.keyboard {
        if let Ok(fd) = send_keymap(kb) {
            state.keymap_fd = Some(fd);
        }
    }
    queue.flush()?;
    let _ = conn.flush();
    let _ = ev_tx.send(InjectEvent::Backend("pointer live".into()));
    let _ = ev_tx.send(InjectEvent::Alive);

    let mut extras_ready = false;
    let mut last_beat = std::time::Instant::now();
    let mut last_uinput_try = std::time::Instant::now();
    loop {
        let mut applied = 0u64;
        match rx.recv_timeout(std::time::Duration::from_millis(2)) {
            Ok(cmd) => {
                state.apply(cmd, &qh)?;
                applied += 1;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
        loop {
            match rx.try_recv() {
                Ok(cmd) => {
                    state.apply(cmd, &qh)?;
                    applied += 1;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }
        if applied > 0 {
            let _ = ev_tx.send(InjectEvent::Applied(applied));
        }
        queue.flush()?;
        let _ = conn.flush();
        pump_wayland(&conn, &mut queue, &mut state);
        if !extras_ready {
            if let Some(mgr) = &state.data_mgr {
                state.device = Some(mgr.get_data_device(&seat, &qh, ()));
            }
            let keys = if state.uinput_kbd.is_some() {
                "uinput keys"
            } else {
                "wayland keys"
            };
            let _ = ev_tx.send(InjectEvent::Backend(format!("pointer + {keys} + wl-clipboard")));
            extras_ready = true;
            queue.flush()?;
            crate::clip::spawn_watch(ev_tx.clone(), state.clip_shared.clone());
            let _ = ev_tx.send(InjectEvent::Outputs(state.output_screens()));
        }
        if state.uinput_kbd.is_none()
            && last_uinput_try.elapsed() >= std::time::Duration::from_secs(2)
        {
            last_uinput_try = std::time::Instant::now();
            if let Some(dev) = crate::uinput_inject::open_uinput_keyboard() {
                state.uinput_kbd = Some(dev);
                let _ = ev_tx.send(InjectEvent::Backend(
                    "pointer + uinput keys + wl-clipboard".into(),
                ));
            }
        }
        state.pull_clipboard(&conn);
        if last_beat.elapsed() >= std::time::Duration::from_millis(250) {
            let _ = ev_tx.send(InjectEvent::Alive);
            last_beat = std::time::Instant::now();
        }
    }
}

struct OutputRec {
    output: WlOutput,
    name: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

struct State {
    ev_tx: Sender<InjectEvent>,
    outputs: Vec<OutputRec>,
    pointer: Option<ZwlrVirtualPointerV1>,
    keyboard: Option<ZwpVirtualKeyboardV1>,
    data_mgr: Option<ExtDataControlManagerV1>,
    device: Option<ExtDataControlDeviceV1>,
    pending_offer: Option<ExtDataControlOfferV1>,
    pending_clip_offer: Option<ExtDataControlOfferV1>,
    offer_mimes: Vec<String>,
    clip_data: Option<Vec<u8>>,
    clip_mime: String,
    last_clip: Option<Vec<u8>>,
    clip_source: Option<ExtDataControlSourceV1>,
    receiving: bool,
    cursor_x: f32,
    cursor_y: f32,
    uinput: Option<evdev::uinput::VirtualDevice>,
    uinput_kbd: Option<evdev::uinput::VirtualDevice>,
    /// Kept alive so the compositor can mmap the keymap after flush.
    keymap_fd: Option<OwnedFd>,
    xkb_mods: u32,
    clip_shared: crate::clip::ClipMem,
}

impl State {
    fn output_screens(&self) -> Vec<Screen> {
        if self.outputs.is_empty() {
            return vec![Screen {
                id: "WL-1".into(),
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            }];
        }
        self.outputs
            .iter()
            .map(|o| Screen {
                id: if o.name.is_empty() {
                    format!("WL-{}", o.output.id().protocol_id())
                } else {
                    o.name.clone()
                },
                x: o.x,
                y: o.y,
                w: o.w.max(1) as u32,
                h: o.h.max(1) as u32,
            })
            .collect()
    }

    fn extent(&self) -> (u32, u32) {
        let mut right = 1920i32;
        let mut bottom = 1080i32;
        for o in &self.outputs {
            right = right.max(o.x + o.w);
            bottom = bottom.max(o.y + o.h);
        }
        (right.max(64) as u32, bottom.max(64) as u32)
    }

    fn note_mod(&mut self, code: u16, pressed: bool) {
        let bit = match code {
            42 | 54 => 1,    // Shift
            58 => 2,         // Caps
            29 | 97 => 4,    // Ctrl
            56 | 100 => 8,   // Alt
            125 | 126 => 64, // Super
            _ => return,
        };
        if code == 58 {
            if pressed {
                self.xkb_mods ^= 2;
            }
            return;
        }
        if pressed {
            self.xkb_mods |= bit;
        } else {
            self.xkb_mods &= !bit;
        }
    }

    fn move_rel(&mut self, dx: f64, dy: f64) {
        self.cursor_x += dx as f32;
        self.cursor_y += dy as f32;
        // Live path is Wayland relative only. uinput + Wayland together
        // doubles motion and feels like jitter.
        let t = now_ms();
        if let Some(pointer) = &self.pointer {
            pointer.motion(t, dx, dy);
            pointer.frame();
        }
    }

    fn wiggle(&mut self) {
        // One-way jump. A closed box flushed in one go nets to zero pixels.
        self.move_rel(240.0, 0.0);
    }

    fn pull_clipboard(&mut self, conn: &Connection) {
        let Some(offer) = self.pending_clip_offer.take() else {
            return;
        };
        let Some(mime) = preferred_mime(&self.offer_mimes) else {
            return;
        };
        let Ok((read, write)) = pipe() else {
            return;
        };
        let write_file = std::fs::File::from(write);
        offer.receive(mime.clone(), write_file.as_fd());
        let _ = conn.flush();
        drop(write_file);
        let ev_tx = self.ev_tx.clone();
        let last = self.last_clip.clone();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut reader = std::fs::File::from(read);
            let _ = reader.read_to_end(&mut buf);
            if !buf.is_empty() && last.as_ref() != Some(&buf) {
                let _ = ev_tx.send(InjectEvent::Clipboard { mime, data: buf });
            }
        });
    }

    fn apply(&mut self, cmd: Inject, qh: &QueueHandle<State>) -> Result<()> {
        let t = now_ms();
        match cmd {
            Inject::Enter { x, y } => {
                self.receiving = true;
                self.cursor_x = x;
                self.cursor_y = y;
                if let Some(pointer) = self.pointer.as_ref() {
                    let (w, h) = self.extent();
                    pointer.motion_absolute(
                        t,
                        x.round().clamp(0.0, (w - 1) as f32) as u32,
                        y.round().clamp(0.0, (h - 1) as f32) as u32,
                        w,
                        h,
                    );
                    pointer.frame();
                }
            }
            Inject::Leave => {
                self.receiving = false;
            }
            Inject::MouseRel { dx, dy } => {
                self.move_rel(dx as f64, dy as f64);
            }
            Inject::Wiggle => self.wiggle(),
            Inject::MouseButton { button, pressed } => {
                let Some(pointer) = self.pointer.as_ref() else {
                    return Ok(());
                };
                let code = map_button(button);
                pointer.button(
                    t,
                    code,
                    if pressed {
                        ButtonState::Pressed
                    } else {
                        ButtonState::Released
                    },
                );
                pointer.frame();
            }
            Inject::MouseWheel { dx, dy } => {
                let Some(pointer) = self.pointer.as_ref() else {
                    return Ok(());
                };
                if dy != 0.0 {
                    pointer.axis(t, Axis::VerticalScroll, (-dy * 15.0) as f64);
                }
                if dx != 0.0 {
                    pointer.axis(t, Axis::HorizontalScroll, (-dx * 15.0) as f64);
                }
                pointer.axis_source(AxisSource::Wheel);
                pointer.frame();
            }
            Inject::Key { code, pressed } => {
                self.note_mod(code, pressed);
                let is_super = matches!(code, 125 | 126);
                let is_mod = matches!(code, 29 | 42 | 54 | 56 | 97 | 100 | 125 | 126);
                let super_down = self.xkb_mods & 64 != 0;
                if is_super && self.uinput_kbd.is_none() {
                    self.uinput_kbd = crate::uinput_inject::open_uinput_keyboard();
                }
                // Super + the rest of a Super chord go to uinput so Niri
                // binds see one physical keyboard. Also send Super on the
                // virtual keyboard so in-app Super+… still has Mod4.
                if is_super || super_down {
                    if let Some(dev) = self.uinput_kbd.as_mut() {
                        crate::uinput_inject::emit_key(dev, code, pressed);
                    }
                    if is_super {
                        if let Some(keyboard) = &self.keyboard {
                            keyboard.key(t, code as u32, if pressed { 1 } else { 0 });
                            keyboard.modifiers(self.xkb_mods, 0, 0, 0);
                        }
                    }
                } else {
                    if let Some(keyboard) = &self.keyboard {
                        if !is_mod {
                            keyboard.modifiers(self.xkb_mods, 0, 0, 0);
                        }
                        keyboard.key(t, code as u32, if pressed { 1 } else { 0 });
                        if is_mod {
                            keyboard.modifiers(self.xkb_mods, 0, 0, 0);
                        }
                    }
                    if is_mod {
                        if let Some(dev) = self.uinput_kbd.as_mut() {
                            crate::uinput_inject::emit_key(dev, code, pressed);
                        }
                    } else if self.keyboard.is_none() {
                        if let Some(dev) = self.uinput_kbd.as_mut() {
                            crate::uinput_inject::emit_key(dev, code, pressed);
                        }
                    }
                }
            }
            Inject::Modifiers { .. } => {}
            Inject::SetClipboard { mime, data } => {
                crate::clip::remember(&self.clip_shared, &data);
                self.last_clip = Some(data.clone());
                self.clip_data = Some(data.clone());
                self.clip_mime = mime.clone();
                crate::clip::wl_copy(&data);
                if let (Some(mgr), Some(device)) = (&self.data_mgr, &self.device) {
                    let source = mgr.create_data_source(qh, ());
                    for offered in [
                        mime.as_str(),
                        "text/plain;charset=utf-8",
                        "text/plain",
                        "UTF8_STRING",
                        "TEXT",
                        "STRING",
                    ] {
                        source.offer(offered.to_string());
                    }
                    device.set_selection(Some(&source));
                    self.clip_source = Some(source);
                }
            }
        }
        let _ = qh;
        Ok(())
    }
}

#[allow(dead_code)]
fn open_uinput() -> Option<evdev::uinput::VirtualDevice> {
    use evdev::{uinput::VirtualDeviceBuilder, AttributeSet, Key, RelativeAxisType};
    let mut keys = AttributeSet::<Key>::new();
    keys.insert(Key::BTN_LEFT);
    keys.insert(Key::BTN_RIGHT);
    keys.insert(Key::BTN_MIDDLE);
    let mut rel = AttributeSet::<RelativeAxisType>::new();
    rel.insert(RelativeAxisType::REL_X);
    rel.insert(RelativeAxisType::REL_Y);
    rel.insert(RelativeAxisType::REL_WHEEL);
    VirtualDeviceBuilder::new()
        .ok()?
        .name("WiniriFlow pointer")
        .with_keys(&keys)
        .ok()?
        .with_relative_axes(&rel)
        .ok()?
        .build()
        .ok()
}

fn bind_outputs(
    globals: &wayland_client::globals::GlobalList,
    qh: &QueueHandle<State>,
) {
    let advertised: Vec<(u32, u32)> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|g| g.interface == "wl_output")
            .map(|g| (g.name, g.version))
            .collect()
    });
    let registry = globals.registry();
    for (name, version) in advertised {
        registry.bind::<WlOutput, (), State>(name, version.min(4), qh, ());
    }
}

fn map_button(button: u8) -> u32 {
    match button {
        protocol::BTN_LEFT => BTN_LEFT,
        protocol::BTN_RIGHT => BTN_RIGHT,
        protocol::BTN_MIDDLE => BTN_MIDDLE,
        protocol::BTN_BACK => BTN_SIDE,
        protocol::BTN_FORWARD => BTN_EXTRA,
        other => BTN_LEFT + other as u32,
    }
}

fn now_ms() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u32)
        .unwrap_or(0)
}

fn send_keymap(keyboard: &ZwpVirtualKeyboardV1) -> Result<OwnedFd> {
    let layout = crate::config::Config::load().layout;
    let layout = if layout.trim().is_empty() {
        "jp"
    } else {
        layout.trim()
    };
    let ctx = xkbcommon::xkb::Context::new(xkbcommon::xkb::CONTEXT_NO_FLAGS);
    let keymap = xkbcommon::xkb::Keymap::new_from_names(
        &ctx,
        "",
        "",
        layout,
        "",
        None,
        xkbcommon::xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .context("compile xkb keymap")?;
    let text = keymap.get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
    let (fd, size) = keymap_fd(&text)?;
    keyboard.keymap(1, fd.as_fd(), size);
    Ok(fd)
}

fn keymap_fd(text: &str) -> Result<(OwnedFd, u32)> {
    use rustix::fs::{memfd_create, MemfdFlags};
    let raw = memfd_create("winiriflow-keymap", MemfdFlags::CLOEXEC)?;
    let mut file = std::fs::File::from(raw);
    file.write_all(text.as_bytes())?;
    file.flush()?;
    let len = text.len() as u32;
    Ok((OwnedFd::from(file), len))
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlOutput, ()> for State {
    fn event(
        state: &mut Self,
        proxy: &WlOutput,
        event: wl_output::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if !state.outputs.iter().any(|o| o.output == *proxy) {
            state.outputs.push(OutputRec {
                output: proxy.clone(),
                name: String::new(),
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            });
        }
        if let Some(rec) = state.outputs.iter_mut().find(|o| o.output == *proxy) {
            match event {
                wl_output::Event::Geometry { x, y, .. } => {
                    rec.x = x;
                    rec.y = y;
                }
                wl_output::Event::Mode { width, height, .. } => {
                    rec.w = width;
                    rec.h = height;
                }
                wl_output::Event::Name { name } => rec.name = name,
                _ => {}
            }
        }
        let _ = state.ev_tx.send(InjectEvent::Outputs(state.output_screens()));
    }
}

impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrVirtualPointerManagerV1,
        _event: wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrVirtualPointerV1, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &ZwlrVirtualPointerV1,
        _event: zwlr_virtual_pointer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpVirtualKeyboardManagerV1,
        _event: zwp_virtual_keyboard_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &ZwpVirtualKeyboardV1,
        _event: zwp_virtual_keyboard_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlManagerV1, ()> for State {
    fn event(
        _state: &mut Self,
        _proxy: &ExtDataControlManagerV1,
        _event: wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for State {
    fn event(
        state: &mut Self,
        _proxy: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                state.pending_offer = Some(id);
                state.offer_mimes.clear();
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                // Only remember the offer. Reading the pipe here deadlocks
                // because offer.receive() has not been flushed yet.
                state.pending_clip_offer = id;
            }
            ext_data_control_device_v1::Event::Finished => {}
            _ => {}
        }
    }

    event_created_child!(State, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ())
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for State {
    fn event(
        state: &mut Self,
        _proxy: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            state.offer_mimes.push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for State {
    fn event(
        state: &mut Self,
        _proxy: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_data_control_source_v1::Event::Send { mime_type: _, fd } = event {
            if let Some(data) = &state.clip_data {
                let mut file = std::fs::File::from(fd);
                let _ = file.write_all(data);
                let _ = file.flush();
            }
        }
    }
}

fn preferred_mime(mimes: &[String]) -> Option<String> {
    const WANT: &[&str] = &[
        "text/plain;charset=utf-8",
        "text/plain;charset=utf8",
        "text/plain",
        "UTF8_STRING",
        "TEXT",
        "STRING",
    ];
    for want in WANT {
        if let Some(found) = mimes.iter().find(|m| m.eq_ignore_ascii_case(want)) {
            return Some(found.clone());
        }
    }
    mimes
        .iter()
        .find(|m| m.to_ascii_lowercase().starts_with("text/plain"))
        .cloned()
}

fn wayland_readable(conn: &Connection) -> bool {
    use rustix::event::{poll, PollFd, PollFlags};
    let backend = conn.backend();
    let fd = backend.poll_fd();
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    matches!(poll(&mut fds, 0), Ok(n) if n > 0)
}

fn pump_wayland(conn: &Connection, queue: &mut EventQueue<State>, state: &mut State) {
    for _ in 0..8 {
        let _ = queue.dispatch_pending(state);
        if !wayland_readable(conn) {
            break;
        }
        match queue.prepare_read() {
            Some(guard) => {
                if guard.read().is_err() {
                    break;
                }
            }
            None => break,
        }
    }
    let _ = queue.dispatch_pending(state);
}
