use crate::config::Config;
use crate::inject::{Inject, InjectEvent, Injector};
use crate::net::{NetCommand, NetEvent};
use anyhow::Result;
use protocol::Message as Proto;
use std::sync::mpsc;
use std::time::Duration;

pub fn run() -> Result<()> {
    crate::inject::set_headless(true);
    let config = Config::load();
    tracing::info!(
        "headless: looking for host {} (config auto-connect)",
        config.host_addr()
    );

    let (net_tx, net_cmd_rx) = mpsc::channel();
    let (net_ev_tx, net_rx) = mpsc::channel();
    let (inj_tx, inject_rx) = mpsc::channel();
    let inject = Injector::start(inj_tx);
    crate::net::spawn(net_cmd_rx, net_ev_tx, inject.sender());

    let _ = net_tx.send(NetCommand::Connect {
        addr: config.host_addr(),
        psk: config.psk.clone(),
        name: config.name.clone(),
        screens: vec![protocol::Screen {
            id: config.name.clone(),
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        }],
    });

    loop {
        while let Ok(ev) = net_rx.try_recv() {
            match ev {
                NetEvent::Connecting(addr) => tracing::info!("looking for host {addr}"),
                NetEvent::Connected { host } => tracing::info!("connected to {host}"),
                NetEvent::Disconnected => tracing::info!("disconnected; still looking"),
                NetEvent::Error(err) => tracing::warn!("{err}"),
                NetEvent::Incoming(Proto::Clipboard { mime, data, .. }) => {
                    inject.send(Inject::SetClipboard { mime, data });
                }
                NetEvent::Incoming(_) | NetEvent::Latency(_) => {}
            }
        }
        while let Ok(ev) = inject_rx.try_recv() {
            if let InjectEvent::Error(err) = ev {
                tracing::warn!("inject: {err}");
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}
