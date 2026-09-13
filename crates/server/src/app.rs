use crate::canvas::{CanvasMessage, LayoutCanvas};
use crate::config::Config;
use crate::hooks::{self, HostEvent};
use crate::net::{NetCommand, NetEvent};
use crate::{clipboard, monitors};
use iced::widget::{
    button, canvas, checkbox, column, container, row, scrollable, text, text_input, Space,
};
use iced::{Alignment, Element, Event, Length, Subscription, Task};
use layout::{ScreenKind, Topology};
use protocol::{Message as Proto, Screen};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use theme::{status_color, ButtonKind, StatusKind};
use winiriflow_tray::TrayAction;

const APP_ID: &str = "WiniriFlow";

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    BindChanged(String),
    PortChanged(String),
    PskChanged(String),
    ToggleShare,
    ToggleAutostart(bool),
    OpenWindow,
    HideWindow,
    Quit,
    WindowOpened(iced::window::Id),
    Iced(Event),
    Canvas(CanvasMessage),
}

pub struct App {
    pub config: Config,
    pub topology: Topology,
    pub window: Option<iced::window::Id>,
    pub sharing: bool,
    pub listening: Option<String>,
    pub client_name: Option<String>,
    pub client_connected: bool,
    pub controlling: bool,
    pub away_screen: Option<String>,
    pub virtual_x: f32,
    pub virtual_y: f32,
    pub latency_ms: Option<u32>,
    pub last_clipboard: String,
    pub error: Option<String>,
    pub selected: Option<String>,
    pub lan_ip: String,
    pub clip_seq: u64,
    pub motion_pkts: u64,
    host_tx: Option<Sender<HostEvent>>,
    host_rx: Receiver<HostEvent>,
    net_rx: Receiver<NetEvent>,
    net_tx: Sender<NetCommand>,
}

impl App {
    pub fn new(start_hidden: bool) -> (Self, Task<Message>) {
        let config = Config::load();
        let (host_tx, host_rx) = mpsc::channel();
        let (net_tx, net_cmd_rx) = mpsc::channel();
        let (net_ev_tx, net_rx) = mpsc::channel();
        crate::net::spawn(net_cmd_rx, net_ev_tx);
        hooks::bind_net(net_tx.clone());

        let mut topology = Topology::default();
        topology.host = monitors::enumerate();
        if let Some(host) = topology.host_bounds() {
            if config.client_x == 1920 && host.right() != 1920 {
                // keep saved coords; default only used when unset
            }
        }
        topology.place_client_outputs(config.client_x, config.client_y, &[]);
        topology.pin_client_to_host_edge(config.client_x, config.client_y);

        if config.autostart {
            if let Ok(exe) = winiriflow_tray::exe_path() {
                let _ = winiriflow_tray::set_autostart(APP_ID, &exe, "--tray", true);
            }
        }

        let app = Self {
            config,
            topology,
            window: None,
            sharing: false,
            listening: None,
            client_name: None,
            client_connected: false,
            controlling: false,
            away_screen: None,
            virtual_x: 0.0,
            virtual_y: 0.0,
            latency_ms: None,
            last_clipboard: "—".into(),
            error: None,
            selected: None,
            lan_ip: advertised_lan_ip(),
            clip_seq: 0,
            motion_pkts: 0,
            host_tx: Some(host_tx),
            host_rx,
            net_rx,
            net_tx,
        };

        let task = if start_hidden {
            Task::none()
        } else {
            open_window()
        };
        (app, task)
    }

    pub fn title(&self, _id: iced::window::Id) -> String {
        "WiniriFlow".into()
    }

    pub fn theme(&self, _id: iced::window::Id) -> iced::Theme {
        theme::slate_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            iced::time::every(Duration::from_millis(16)).map(|_| Message::Tick),
            iced::event::listen().map(Message::Iced),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => return self.on_tick(),
            Message::BindChanged(v) => self.config.bind = v,
            Message::PortChanged(v) => {
                if let Ok(p) = v.parse() {
                    self.config.port = p;
                } else if v.is_empty() {
                    self.config.port = 0;
                }
            }
            Message::PskChanged(v) => self.config.psk = v,
            Message::ToggleShare => self.toggle_share(),
            Message::ToggleAutostart(on) => {
                self.config.autostart = on;
                if let Ok(exe) = winiriflow_tray::exe_path() {
                    let _ = winiriflow_tray::set_autostart(APP_ID, &exe, "--tray", on);
                }
                let _ = self.config.save();
            }
            Message::OpenWindow => {
                if self.window.is_none() {
                    return open_window();
                }
            }
            Message::HideWindow => {
                if let Some(id) = self.window.take() {
                    return iced::window::close(id);
                }
            }
            Message::Quit => {
                self.stop_share();
                return iced::exit();
            }
            Message::WindowOpened(id) => self.window = Some(id),
            Message::Iced(Event::Window(iced::window::Event::CloseRequested)) => {
                return self.update(Message::HideWindow);
            }
            Message::Iced(_) => {}
            Message::Canvas(CanvasMessage::Select(id)) => self.selected = id,
            Message::Canvas(CanvasMessage::Drag { dx, dy }) => {
                self.topology.set_client_origin(
                    self.topology.client_bounds().map(|b| b.x + dx).unwrap_or(0),
                    self.topology.client_bounds().map(|b| b.y + dy).unwrap_or(0),
                );
            }
            Message::Canvas(CanvasMessage::DragEnd) => {
                self.topology.snap_client_to_host(24);
                if let Some(b) = self.topology.client_bounds() {
                    self.config.client_x = b.x;
                    self.config.client_y = b.y;
                    let _ = self.config.save();
                }
            }
        }
        Task::none()
    }

    fn on_tick(&mut self) -> Task<Message> {
        let _ = winiriflow_tray::ensure("WiniriFlow", self.status_kind());
        winiriflow_tray::set_status(&self.tray_tooltip(), self.status_kind());
        winiriflow_tray::set_pause_label(if self.sharing { "Pause" } else { "Start" });

        if let Some(action) = winiriflow_tray::poll() {
            return match action {
                TrayAction::Open => self.update(Message::OpenWindow),
                TrayAction::Pause => {
                    self.toggle_share();
                    Task::none()
                }
                TrayAction::Quit => self.update(Message::Quit),
            };
        }

        while let Ok(ev) = self.net_rx.try_recv() {
            self.on_net(ev);
        }
        while let Ok(ev) = self.host_rx.try_recv() {
            self.on_host(ev);
        }

        if self.sharing && self.client_connected && !self.controlling {
            if let Some((x, y)) = hooks::cursor_pos() {
                self.try_enter_from_host(x, y);
            }
        }

        if self.sharing && self.client_connected {
            if let Some(text) = clipboard::poll_text() {
                self.clip_seq += 1;
                self.last_clipboard = truncate(&text);
                self.send(Proto::Clipboard {
                    seq: self.clip_seq,
                    mime: "text/plain;charset=utf-8".into(),
                    data: text.into_bytes(),
                });
            }
        }

        Task::none()
    }

    fn on_net(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Listening(addr) => {
                self.listening = Some(addr);
                self.error = None;
            }
            NetEvent::ClientConnected { name, screens } => {
                self.client_connected = true;
                self.client_name = Some(name);
                self.error = None;
                self.topology
                    .place_client_outputs(self.config.client_x, self.config.client_y, &screens);
                self.topology
                    .pin_client_to_host_edge(self.config.client_x, self.config.client_y);
                if let Some(b) = self.topology.client_bounds() {
                    self.config.client_x = b.x;
                    self.config.client_y = b.y;
                }
            }
            NetEvent::ClientGone => {
                if self.controlling {
                    self.return_local(None);
                }
                self.client_connected = false;
                self.client_name = None;
                self.latency_ms = None;
                // Keep listen errors; drop stale disconnect text so a live
                // session is not stuck on a red "error" badge.
                if self
                    .error
                    .as_deref()
                    .is_some_and(|e| e.contains("reader closed") || e.contains("read length"))
                {
                    self.error = None;
                }
            }
            NetEvent::Incoming(Proto::Clipboard { seq, data, .. }) => {
                if seq != self.clip_seq {
                    if let Ok(text) = String::from_utf8(data) {
                        self.clip_seq = seq;
                        self.last_clipboard = truncate(&text);
                        let _ = clipboard::set_text(&text);
                    }
                }
            }
            NetEvent::Incoming(Proto::Pong { ts }) => {
                let now = protocol::now_millis();
                if now >= ts {
                    self.latency_ms = Some((now - ts) as u32);
                }
            }
            NetEvent::Incoming(_) => {}
            NetEvent::Error(err) => self.error = Some(err),
            NetEvent::Latency(ms) => self.latency_ms = Some(ms),
        }
    }

    fn on_host(&mut self, ev: HostEvent) {
        match ev {
            HostEvent::EmergencyReturn => self.return_local(None),
            HostEvent::MouseMove { x, y } => self.try_enter_from_host(x, y),
            HostEvent::MouseRel { dx, dy } => {
                if !self.controlling {
                    return;
                }
                self.virtual_x += dx as f32;
                self.virtual_y += dy as f32;
                if let Some(screen) = self.away_screen.clone() {
                    if let Some(ret) =
                        layout::try_leave_client(&self.topology, &screen, self.virtual_x, self.virtual_y)
                    {
                        self.return_local(Some(ret));
                        return;
                    }
                }
                self.motion_pkts += 1;
            }
            HostEvent::MouseButton { .. } | HostEvent::MouseWheel { .. } | HostEvent::Key { .. } => {
                // Buttons, wheel, and keys are sent from the hook thread
                // so iced's 16ms tick cannot add extra lag.
            }
        }
    }

    fn try_enter_from_host(&mut self, x: i32, y: i32) {
        if !self.sharing || !self.client_connected || self.controlling {
            return;
        }
        let Some(hit) = layout::try_enter_client(&self.topology, x, y) else {
            return;
        };
        self.controlling = true;
        hooks::set_controlling(true);
        self.away_screen = Some(hit.screen_id.clone());
        self.virtual_x = hit.x;
        self.virtual_y = hit.y;
        hooks::set_away(x, y);
        if let (Some(client), Some(host)) = (
            self.topology
                .client_by_id(&hit.screen_id)
                .or_else(|| self.topology.client.first())
                .map(|s| s.rect),
            self.topology.host_bounds(),
        ) {
            hooks::arm_leave(hit.x, hit.y, client, host);
        }
        self.send(Proto::Modifiers {
            depressed: hooks::current_modifiers(),
            latched: 0,
            locked: 0,
            group: 0,
        });
        self.send(Proto::Enter {
            screen: hit.screen_id,
            x: hit.x,
            y: hit.y,
        });
    }

    fn return_local(&mut self, pos: Option<layout::ReturnHost>) {
        if self.controlling {
            self.send(Proto::Leave);
        }
        self.controlling = false;
        hooks::set_controlling(false);
        self.away_screen = None;
        hooks::set_local();
        if let Some(pos) = pos {
            hooks::warp(pos.x, pos.y);
        }
    }

    fn toggle_share(&mut self) {
        if self.sharing {
            self.stop_share();
        } else {
            self.start_share();
        }
        let _ = self.config.save();
    }

    fn start_share(&mut self) {
        self.topology.host = monitors::enumerate();
        self.sharing = true;
        self.error = None;
        if let Some(tx) = self.host_tx.take() {
            hooks::start(tx);
        }
        let _ = self.net_tx.send(NetCommand::Listen {
            addr: self.config.listen_addr(),
            psk: self.config.psk.clone(),
            name: "windows".into(),
        });
    }

    fn stop_share(&mut self) {
        if self.controlling {
            self.return_local(None);
        }
        self.sharing = false;
        self.listening = None;
        self.client_connected = false;
        let _ = self.net_tx.send(NetCommand::Stop);
    }

    fn send(&self, msg: Proto) {
        if crate::net::send_fast(msg.clone()) {
            return;
        }
        let _ = self.net_tx.send(NetCommand::Send(msg));
    }

    fn status_kind(&self) -> StatusKind {
        if self.error.is_some() {
            StatusKind::Error
        } else if self.controlling {
            StatusKind::Connected
        } else if self.client_connected {
            StatusKind::Connected
        } else if self.sharing {
            StatusKind::Waiting
        } else {
            StatusKind::Idle
        }
    }

    fn status_label(&self) -> &'static str {
        if self.error.is_some() {
            "error"
        } else if self.controlling {
            "controlling niri"
        } else if self.client_connected {
            "client connected"
        } else if self.sharing {
            "waiting for client"
        } else {
            "idle"
        }
    }

    fn tray_tooltip(&self) -> String {
        format!("WiniriFlow · {}", self.status_label())
    }

    pub fn view(&self, _id: iced::window::Id) -> Element<'_, Message> {
        let rail = container(
            column![
                text("WiniriFlow")
                    .size(26)
                    .font(theme::font_semibold())
                    .color(theme::SLATE_100),
                text("Windows host  →  Linux / Niri")
                    .size(13)
                    .color(theme::SLATE_400),
                Space::with_height(8),
                status_badge(self.status_kind(), self.status_label()),
                Space::with_height(12),
                field("Listen address", &self.config.bind, Message::BindChanged),
                field("Port", &self.config.port.to_string(), Message::PortChanged),
                field("Shared key", &self.config.psk, Message::PskChanged),
                text(format!(
                    "On the Linux client, host = {}  port = {}",
                    self.lan_ip, self.config.port
                ))
                .size(12)
                .color(theme::SLATE_400),
                Space::with_height(8),
                button(if self.sharing { "Pause sharing" } else { "Start sharing" })
                    .on_press(Message::ToggleShare)
                    .width(Length::Fill)
                    .padding(11)
                    .style(theme::button_style(ButtonKind::Primary)),
                checkbox("Start with Windows", self.config.autostart)
                    .on_toggle(Message::ToggleAutostart)
                    .text_size(13),
                text("Return  Ctrl+Alt+Backspace")
                    .size(12)
                    .color(theme::SLATE_400),
                Space::with_height(8),
                client_card(self),
            ]
            .spacing(10),
        )
        .padding(20)
        .width(300)
        .style(theme::rail_style());

        let canvas_card = container(
            column![
                row![
                    text("Screen layout")
                        .size(18)
                        .font(theme::font_semibold()),
                    Space::with_width(Length::Fill),
                    text("Drag the Niri display to an edge")
                        .size(12)
                        .color(theme::SLATE_400),
                ]
                .align_y(Alignment::Center),
                canvas(LayoutCanvas {
                    topology: self.topology.clone(),
                    selected: self.selected.clone(),
                    controlling_client: self.controlling,
                })
                .width(Length::Fill)
                .height(Length::Fill),
            ]
            .spacing(12)
            .height(Length::Fill),
        )
        .padding(18)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::card_style());

        let footer = container(
            row![
                text(format!("Clipboard  {}", self.last_clipboard))
                    .size(12)
                    .color(theme::SLATE_400),
                Space::with_width(Length::Fill),
                text(if self.controlling {
                    "On Niri — Ctrl+Alt+Backspace to return"
                } else {
                    "Pointer is local"
                })
                .size(12)
                .color(if self.controlling {
                    theme::SKY_400
                } else {
                    theme::SLATE_400
                }),
            ]
            .align_y(Alignment::Center),
        )
        .padding([10, 18])
        .width(Length::Fill)
        .style(theme::footer_style());

        container(
            column![
                row![rail, container(canvas_card).padding(16).width(Length::Fill)]
                    .height(Length::Fill),
                footer,
            ]
            .height(Length::Fill),
        )
        .style(theme::page_style())
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

fn advertised_lan_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("1.1.1.1:80")?;
            socket.local_addr()
        })
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|_| "unknown".into())
}

fn open_window() -> Task<Message> {
    let (_id, open) = iced::window::open(iced::window::Settings {
        size: iced::Size::new(1080.0, 700.0),
        min_size: Some(iced::Size::new(880.0, 560.0)),
        position: iced::window::Position::Centered,
        exit_on_close_request: false,
        ..Default::default()
    });
    open.map(Message::WindowOpened)
}

fn field<'a>(
    label: &'a str,
    value: &str,
    on_change: fn(String) -> Message,
) -> Element<'a, Message> {
    column![
        text(label).size(12).color(theme::SLATE_400),
        text_input(label, value)
            .on_input(on_change)
            .padding(9)
            .size(14)
            .style(theme::input_style()),
    ]
    .spacing(5)
    .into()
}

fn status_badge<'a>(kind: StatusKind, label: &'a str) -> Element<'a, Message> {
    container(
        row![
            text("●").size(12).color(status_color(kind)),
            text(label).size(13).color(status_color(kind)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([5, 12])
    .style(theme::badge_style(status_color(kind)))
    .into()
}

fn client_card(app: &App) -> Element<'_, Message> {
    let name = app
        .client_name
        .clone()
        .unwrap_or_else(|| app.config.client_name.clone());
    let latency = app
        .latency_ms
        .map(|ms| format!("{ms} ms"))
        .unwrap_or_else(|| "—".into());
    let err = app.error.clone().unwrap_or_default();
    container(
        column![
            text("Client").size(12).color(theme::SLATE_400),
            text(name).size(16).font(theme::font_semibold()),
            text(format!("Latency  {latency}"))
                .size(12)
                .color(theme::SLATE_400),
            text(format!(
                "Motion packets  {}   raw {}",
                app.motion_pkts,
                if hooks::raw_input_ok() { "yes" } else { "no" }
            ))
            .size(12)
            .color(if app.motion_pkts > 0 {
                theme::EMERALD
            } else {
                theme::SLATE_400
            }),
            if err.is_empty() {
                text(app.listening.clone().unwrap_or_else(|| "Not listening".into()))
                    .size(12)
                    .color(theme::SLATE_400)
            } else {
                text(err).size(12).color(theme::ROSE)
            },
        ]
        .spacing(4),
    )
    .padding(14)
    .width(Length::Fill)
    .style(theme::card_style())
    .into()
}

fn truncate(text: &str) -> String {
    let flat: String = text.chars().take(42).collect();
    if text.chars().count() > 42 {
        format!("{flat}…")
    } else if flat.is_empty() {
        "—".into()
    } else {
        flat
    }
}

#[allow(dead_code)]
fn _screens_from_named(list: &[layout::NamedRect]) -> Vec<Screen> {
    list.iter()
        .map(|s| Screen {
            id: s.id.clone(),
            x: s.rect.x,
            y: s.rect.y,
            w: s.rect.w,
            h: s.rect.h,
        })
        .collect()
}

#[allow(dead_code)]
fn _kind_label(kind: ScreenKind) -> &'static str {
    match kind {
        ScreenKind::Host => "host",
        ScreenKind::Client => "client",
    }
}

// keep scrollable imported if the rail grows
#[allow(dead_code)]
fn _scroll<'a>(e: Element<'a, Message>) -> Element<'a, Message> {
    scrollable(e).into()
}
