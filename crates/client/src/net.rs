use crate::inject::Inject;
use anyhow::Result;
use protocol::{read_msg, spawn_reader, write_msg, Message, Screen, PROTOCOL_VERSION};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{interval, sleep};

pub static MOTION_PKTS: AtomicU64 = AtomicU64::new(0);

pub fn motion_pkts() -> u64 {
    MOTION_PKTS.load(Ordering::Relaxed)
}

pub enum NetCommand {
    Connect {
        addr: String,
        psk: String,
        name: String,
        screens: Vec<Screen>,
    },
    Disconnect,
    Send(Message),
}

pub enum NetEvent {
    Connecting(String),
    Connected { host: String },
    Disconnected,
    Incoming(Message),
    Error(String),
    Latency(u32),
}

pub fn spawn(
    cmd_rx: Receiver<NetCommand>,
    ev_tx: Sender<NetEvent>,
    inject_tx: Sender<Inject>,
) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(run(cmd_rx, ev_tx, inject_tx));
    });
}

async fn run(
    cmd_rx: Receiver<NetCommand>,
    ev_tx: Sender<NetEvent>,
    inject_tx: Sender<Inject>,
) {
    loop {
        match cmd_rx.recv() {
            Ok(NetCommand::Connect {
                addr,
                psk,
                name,
                screens,
            }) => {
                loop {
                    if should_stop(&cmd_rx) {
                        break;
                    }
                    let _ = ev_tx.send(NetEvent::Connecting(addr.clone()));
                    tracing::info!("looking for host {addr}");
                    match session(&addr, &psk, &name, &screens, &cmd_rx, &ev_tx, &inject_tx).await {
                        Ok(SessionEnd::Stop) => break,
                        Ok(SessionEnd::Retry) => {
                            let _ = ev_tx.send(NetEvent::Disconnected);
                            if should_stop(&cmd_rx) {
                                break;
                            }
                            sleep(Duration::from_secs(2)).await;
                        }
                        Err(err) => {
                            let _ = ev_tx.send(NetEvent::Error(err.to_string()));
                            let _ = ev_tx.send(NetEvent::Disconnected);
                            if should_stop(&cmd_rx) {
                                break;
                            }
                            sleep(Duration::from_secs(2)).await;
                        }
                    }
                }
                let _ = ev_tx.send(NetEvent::Disconnected);
            }
            Ok(NetCommand::Disconnect) | Ok(NetCommand::Send(_)) => {}
            Err(_) => return,
        }
    }
}

enum SessionEnd {
    Stop,
    #[allow(dead_code)]
    Retry,
}

fn should_stop(cmd_rx: &Receiver<NetCommand>) -> bool {
    match cmd_rx.try_recv() {
        Ok(NetCommand::Disconnect) => true,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => true,
        _ => false,
    }
}

async fn session(
    addr: &str,
    psk: &str,
    name: &str,
    screens: &[Screen],
    cmd_rx: &Receiver<NetCommand>,
    ev_tx: &Sender<NetEvent>,
    inject_tx: &Sender<Inject>,
) -> Result<SessionEnd> {
    let stream = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .map_err(|_| anyhow::anyhow!("timed out connecting to {addr} (firewall or wrong IP)"))?
        .map_err(|err| anyhow::anyhow!("cannot reach {addr}: {err}"))?;
    stream.set_nodelay(true)?;
    let (mut reader, mut writer) = stream.into_split();

    write_msg(
        &mut writer,
        &Message::Hello {
            name: name.to_string(),
            version: PROTOCOL_VERSION,
            screens: screens.to_vec(),
            psk: psk.to_string(),
        },
    )
    .await?;

    match read_msg(&mut reader).await? {
        Message::HelloAck {
            ok: true,
            name: host,
            ..
        } => {
            let _ = ev_tx.send(NetEvent::Connected { host });
        }
        Message::HelloAck {
            ok: false, error, ..
        } => anyhow::bail!(error.unwrap_or_else(|| "handshake rejected".into())),
        other => anyhow::bail!("unexpected handshake {other:?}"),
    }

    let mut incoming = spawn_reader(reader);
    let mut ping = interval(Duration::from_secs(2));
    loop {
        tokio::select! {
            msg = incoming.recv() => {
                let msg = msg.ok_or_else(|| anyhow::anyhow!("reader closed"))??;
                match msg {
                    Message::Ping { ts } => {
                        write_msg(&mut writer, &Message::Pong { ts }).await?;
                    }
                    Message::Pong { ts } => {
                        let now = protocol::now_millis();
                        if now >= ts {
                            let _ = ev_tx.send(NetEvent::Latency((now - ts) as u32));
                        }
                    }
                    other => {
                        if let Some(inj) = Inject::from_input(&other) {
                            if matches!(other, Message::MouseRel { .. }) {
                                MOTION_PKTS.fetch_add(1, Ordering::Relaxed);
                            }
                            let _ = inject_tx.send(inj);
                            if matches!(
                                other,
                                Message::Enter { .. }
                                    | Message::Leave
                                    | Message::Clipboard { .. }
                            ) {
                                let _ = ev_tx.send(NetEvent::Incoming(other));
                            }
                        } else {
                            let _ = ev_tx.send(NetEvent::Incoming(other));
                        }
                    }
                }
            }
            _ = ping.tick() => {
                write_msg(&mut writer, &Message::Ping { ts: protocol::now_millis() }).await?;
            }
            _ = sleep(Duration::from_millis(1)) => {
                loop {
                    match cmd_rx.try_recv() {
                        Ok(NetCommand::Send(msg)) => write_msg(&mut writer, &msg).await?,
                        Ok(NetCommand::Disconnect) => return Ok(SessionEnd::Stop),
                        Ok(NetCommand::Connect { .. }) => {}
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(SessionEnd::Stop),
                    }
                }
            }
        }
    }
}
