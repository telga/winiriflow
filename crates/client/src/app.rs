use crate::config::Config;
use crate::inject::{Inject, InjectEvent, Injector};
use crate::net::{NetCommand, NetEvent};
use iced::widget::{button, checkbox, column, container, row, scrollable, text, text_input, Space};
use iced::{Alignment, Element, Event, Length, Subscription, Task};
use protocol::{Message as Proto, Screen};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use theme::{status_color, ButtonKind, StatusKind};
use winiriflow_tray::TrayAction;

const APP_ID: &str = "WiniriFlow-Client";

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    HostChanged(String),
    PortChanged(String),
    PskChanged(String),
    NameChanged(String),
    LayoutChanged(String),
    ToggleConnect,
    ToggleAutostart(bool),
    OpenWindow,
    HideWindow,
    Quit,
    WindowOpened(iced::window::Id),
    Iced(Event),
}

pub struct App {
    pub config: Config,
    pub window: Option<iced::window::Id>,
    pub connecting: bool,
    pub connected: bool,
    pub receiving: bool,
    pub host_name: Option<String>,
    pub latency_ms: Option<u32>,
    pub last_clipboard: String,
    pub error: Option<String>,
    pub outputs: Vec<Screen>,
    pub clip_seq: u64,
    pub motion_pkts: u64,
    pub inject_backend: String,
    net_tx: Sender<NetCommand>,
    net_rx: Receiver<NetEvent>,
    inject: Injector,
    inject_rx: Receiver<InjectEvent>,
}

impl App {
    pub fn new(start_hidden: bool) -> (Self, Task<Message>) {
        let config = Config::load();
        config.persist_layout();
        let (net_tx, net_cmd_rx) = mpsc::channel();
        let (net_ev_tx, net_rx) = mpsc::channel();

        let (inj_tx, inject_rx) = mpsc::channel();
        let inject = Injector::start(inj_tx);
        crate::net::spawn(net_cmd_rx, net_ev_tx, inject.sender());

        if config.autostart {
            if let Ok(exe) = winiriflow_tray::exe_path() {
                let _ = winiriflow_tray::set_autostart(APP_ID, &exe, "--tray", true);
            }
        }

        let auto_connect = config.auto_connect;
        let mut app = Self {
            config,
            window: None,
            connecting: false,
            connected: false,
            receiving: false,
            host_name: None,
            latency_ms: None,
            last_clipboard: "—".into(),
            error: None,
            outputs: Vec::new(),
            clip_seq: 0,
            motion_pkts: 0,
            inject_backend: "starting…".into(),
            net_tx,
            net_rx,
            inject,
            inject_rx,
        };
        if auto_connect {
            app.connect();
        }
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
            iced::time::every(Duration::from_millis(80)).map(|_| Message::Tick),
            iced::event::listen().map(Message::Iced),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => return self.on_tick(),
            Message::HostChanged(v) => self.config.host = v,
            Message::PortChanged(v) => {
                if let Ok(p) = v.parse() {
                    self.config.port = p;
                } else if v.is_empty() {
                    self.config.port = 0;
                }
            }
            Message::PskChanged(v) => self.config.psk = v,
            Message::NameChanged(v) => self.config.name = v,
            Message::LayoutChanged(v) => {
                self.config.layout = v;
                let _ = self.config.save();
            }
            Message::ToggleConnect => self.toggle_connect(),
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
                self.disconnect();
                return iced::exit();
            }
            Message::WindowOpened(id) => self.window = Some(id),
            Message::Iced(Event::Window(iced::window::Event::CloseRequested)) => {
                return self.update(Message::HideWindow);
            }
            Message::Iced(_) => {}
        }
        Task::none()
    }

    fn on_tick(&mut self) -> Task<Message> {
        let _ = winiriflow_tray::ensure("WiniriFlow", self.status_kind());
        winiriflow_tray::set_status(&format!("WiniriFlow · {}", self.status_label()), self.status_kind());
        winiriflow_tray::set_pause_label(if self.connecting || self.connected {
            "Disconnect"
        } else {
            "Connect"
        });

        if let Some(action) = winiriflow_tray::poll() {
            return match action {
                TrayAction::Open => self.update(Message::OpenWindow),
                TrayAction::Pause => {
                    self.toggle_connect();
                    Task::none()
                }
                TrayAction::Quit => self.update(Message::Quit),
            };
        }

        while let Ok(ev) = self.net_rx.try_recv() {
            self.on_net(ev);
        }
        while let Ok(ev) = self.inject_rx.try_recv() {
            self.on_inject(ev);
        }
        self.motion_pkts = crate::net::motion_pkts();
        Task::none()
    }

    fn on_net(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Connecting(addr) => {
                self.connecting = true;
                self.connected = false;
                tracing::info!("connecting to {addr}");
            }
            NetEvent::Connected { host } => {
                self.connecting = false;
                self.connected = true;
                self.host_name = Some(host);
                self.error = None;
            }
            NetEvent::Disconnected => {
                self.connected = false;
                self.receiving = false;
                self.host_name = None;
                self.latency_ms = None;
            }
            NetEvent::Latency(ms) => self.latency_ms = Some(ms),
            NetEvent::Error(err) => self.error = Some(err),
            NetEvent::Incoming(msg) => self.on_proto(msg),
        }
    }

    fn on_proto(&mut self, msg: Proto) {
        match msg {
            Proto::Enter { .. } => {
                self.receiving = true;
            }
            Proto::Leave => {
                self.receiving = false;
            }
            Proto::Clipboard { seq, data, .. } => {
                if seq != self.clip_seq {
                    self.clip_seq = seq;
                    if let Ok(text) = String::from_utf8(data) {
                        self.last_clipboard = truncate(&text);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_inject(&mut self, ev: InjectEvent) {
        match ev {
            InjectEvent::Outputs(outputs) => self.outputs = outputs,
            InjectEvent::Clipboard { mime, data } => {
                self.clip_seq += 1;
                if let Ok(text) = String::from_utf8(data.clone()) {
                    self.last_clipboard = truncate(&text);
                }
                let _ = self.net_tx.send(NetCommand::Send(Proto::Clipboard {
                    seq: self.clip_seq,
                    mime,
                    data,
                }));
            }
            InjectEvent::Error(err) => self.error = Some(err),
            InjectEvent::Backend(name) => self.inject_backend = name,
            InjectEvent::Applied(_) | InjectEvent::Alive => {}
        }
    }

    fn toggle_connect(&mut self) {
        if self.connecting || self.connected {
            self.disconnect();
        } else {
            self.connect();
        }
        let _ = self.config.save();
    }

    fn connect(&mut self) {
        self.error = None;
        self.connecting = true;
        let _ = self.net_tx.send(NetCommand::Connect {
            addr: self.config.host_addr(),
            psk: self.config.psk.clone(),
            name: self.config.name.clone(),
            screens: self.outputs.clone(),
        });
    }

    fn disconnect(&mut self) {
        self.connecting = false;
        self.connected = false;
        self.receiving = false;
        let _ = self.net_tx.send(NetCommand::Disconnect);
    }

    fn status_kind(&self) -> StatusKind {
        if self.error.is_some() {
            StatusKind::Error
        } else if self.receiving {
            StatusKind::Connected
        } else if self.connected {
            StatusKind::Connected
        } else if self.connecting {
            StatusKind::Waiting
        } else {
            StatusKind::Idle
        }
    }

    fn status_label(&self) -> &'static str {
        if self.error.is_some() {
            "error"
        } else if self.receiving {
            "receiving input"
        } else if self.connected {
            "connected"
        } else if self.connecting {
            "looking for host"
        } else {
            "idle"
        }
    }

    pub fn view(&self, _id: iced::window::Id) -> Element<'_, Message> {
        let form = container(
            column![
                text("WiniriFlow")
                    .size(26)
                    .font(theme::font_semibold())
                    .color(theme::SLATE_100),
                text("Linux · Niri client")
                    .size(13)
                    .color(theme::SLATE_400),
                Space::with_height(8),
                status_badge(self.status_kind(), self.status_label()),
                Space::with_height(10),
                field("Host address", &self.config.host, Message::HostChanged),
                field("Port", &self.config.port.to_string(), Message::PortChanged),
                field("Shared key", &self.config.psk, Message::PskChanged),
                field("Screen name", &self.config.name, Message::NameChanged),
                field("Keyboard layout", &self.config.layout, Message::LayoutChanged),
                Space::with_height(6),
                button(if self.connecting || self.connected {
                    "Disconnect"
                } else {
                    "Connect"
                })
                .on_press(Message::ToggleConnect)
                .width(Length::Fill)
                .padding(11)
                .style(theme::button_style(ButtonKind::Primary)),
                text(format!("Inject  {}", self.inject_backend))
                    .size(12)
                    .color(theme::SLATE_400),
                checkbox("Start with session", self.config.autostart)
                    .on_toggle(Message::ToggleAutostart)
                    .text_size(13),
                text("Looks for the Windows host as soon as it starts.")
                    .size(12)
                    .color(theme::SLATE_400),
            ]
            .spacing(10),
        )
        .padding(20)
        .width(320)
        .style(theme::rail_style());

        let outputs = if self.outputs.is_empty() {
            column![text("Waiting for Niri outputs…")
                .size(13)
                .color(theme::SLATE_400)]
        } else {
            column(
                self.outputs
                    .iter()
                    .map(|o| {
                        container(
                            column![
                                text(o.id.clone()).size(15).font(theme::font_semibold()),
                                text(format!("{}×{}  at {},{}", o.w, o.h, o.x, o.y))
                                    .size(12)
                                    .color(theme::SLATE_400),
                            ]
                            .spacing(3),
                        )
                        .padding(14)
                        .width(Length::Fill)
                        .style(theme::card_style())
                        .into()
                    })
                    .collect::<Vec<_>>(),
            )
            .spacing(10)
        };

        let main = container(
            scrollable(
                column![
                    text("Local outputs")
                        .size(18)
                        .font(theme::font_semibold()),
                    text("These sizes are sent to the Windows host for layout.")
                        .size(12)
                        .color(theme::SLATE_400),
                    Space::with_height(4),
                    outputs,
                    Space::with_height(8),
                    host_card(self),
                ]
                .spacing(10),
            )
            .height(Length::Fill),
        )
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::page_style());

        let footer = container(
            row![
                text(format!("Clipboard  {}", self.last_clipboard))
                    .size(12)
                    .color(theme::SLATE_400),
                Space::with_width(Length::Fill),
                text(if self.receiving {
                    "Receiving input"
                } else {
                    "Idle"
                })
                .size(12)
                .color(if self.receiving {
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
                row![form, main].height(Length::Fill),
                footer
            ]
            .height(Length::Fill),
        )
        .style(theme::page_style())
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

fn open_window() -> Task<Message> {
    let (_id, open) = iced::window::open(iced::window::Settings {
        size: iced::Size::new(860.0, 620.0),
        min_size: Some(iced::Size::new(720.0, 500.0)),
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

fn host_card(app: &App) -> Element<'_, Message> {
    let host = app
        .host_name
        .clone()
        .unwrap_or_else(|| "Windows host".into());
    let latency = app
        .latency_ms
        .map(|ms| format!("{ms} ms"))
        .unwrap_or_else(|| "—".into());
    container(
        column![
            text("Host").size(12).color(theme::SLATE_400),
            text(host).size(16).font(theme::font_semibold()),
            text(format!("Latency  {latency}"))
                .size(12)
                .color(theme::SLATE_400),
            text(format!("Motion packets  {}", app.motion_pkts))
                .size(12)
                .color(if app.motion_pkts > 0 {
                    theme::EMERALD
                } else {
                    theme::SLATE_400
                }),
            text(app.error.clone().unwrap_or_else(|| app.config.host_addr()))
                .size(12)
                .color(if app.error.is_some() {
                    theme::ROSE
                } else {
                    theme::SLATE_400
                }),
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
