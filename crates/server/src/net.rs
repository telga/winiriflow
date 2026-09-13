use anyhow::{anyhow, Result};
use protocol::{read_msg, spawn_reader, write_msg, Message, PROTOCOL_VERSION};
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Mutex;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::{interval, Duration};

static FAST: Mutex<Option<UnboundedSender<Message>>> = Mutex::new(None);

pub fn bind_fast(tx: UnboundedSender<Message>) {
    *FAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
}

pub fn clear_fast() {
    *FAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn send_fast(msg: Message) -> bool {
    if let Ok(guard) = FAST.lock() {
        if let Some(tx) = guard.as_ref() {
            return tx.send(msg).is_ok();
        }
    }
    false
}

pub enum NetCommand {
    Listen { addr: String, psk: String, name: String },
    Stop,
    Send(Message),
}

pub enum NetEvent {
    Listening(String),
    ClientConnected { name: String, screens: Vec<protocol::Screen> },
    ClientGone,
    Incoming(Message),
    Error(String),
    Latency(u32),
}

pub fn spawn(cmd_rx: Receiver<NetCommand>, ev_tx: Sender<NetEvent>) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(run(cmd_rx, ev_tx));
    });
}

async fn run(cmd_rx: Receiver<NetCommand>, ev_tx: Sender<NetEvent>) {
    let mut stop = false;
    while !stop {
        let cmd = cmd_rx.recv();
        match cmd {
            Ok(NetCommand::Listen { addr, psk, name }) => {
                if let Err(err) = listen_once(&addr, &psk, &name, &cmd_rx, &ev_tx).await {
                    let _ = ev_tx.send(NetEvent::Error(err.to_string()));
                }
                let _ = ev_tx.send(NetEvent::ClientGone);
            }
            Ok(NetCommand::Stop) | Err(_) => stop = true,
            Ok(NetCommand::Send(_)) => {}
        }
    }
}

fn is_clean_disconnect(err: &anyhow::Error) -> bool {
    let s = format!("{err:#}");
    s.contains("reader closed")
        || s.contains("read length")
        || s.contains("UnexpectedEof")
        || s.contains("unexpected end of file")
        || s.contains("Connection reset")
        || s.contains("connection reset")
        || s.contains("broken pipe")
        || s.contains("os error 10054")
        || s.contains("os error 10053")
        || s.contains("os error 104")
}

async fn listen_once(
    addr: &str,
    psk: &str,
    name: &str,
    cmd_rx: &Receiver<NetCommand>,
    ev_tx: &Sender<NetEvent>,
) -> Result<()> {
    let listener = TcpListener::bind(addr).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::AddrInUse {
            anyhow!(
                "{addr} already in use — close extra WiniriFlow windows, then in PowerShell: Stop-Process -Name winiriflow-server -Force"
            )
        } else {
            anyhow!(err)
        }
    })?;
    let local: SocketAddr = listener.local_addr()?;
    let _ = ev_tx.send(NetEvent::Listening(local.to_string()));

    loop {
        tokio::select! {
            biased;
            _ = wait_stop(cmd_rx) => return Ok(()),
            accepted = listener.accept() => {
                let (stream, peer) = accepted?;
                tracing::info!("client socket from {peer}");
                match handle_client(stream, psk, name, cmd_rx, ev_tx).await {
                    Ok(true) => {
                        let _ = ev_tx.send(NetEvent::ClientGone);
                        return Ok(());
                    }
                    Ok(false) => {}
                    Err(err) => {
                        if is_clean_disconnect(&err) {
                            tracing::info!("client disconnected");
                        } else {
                            tracing::warn!("client session ended: {err:#}");
                            let _ = ev_tx.send(NetEvent::Error(err.to_string()));
                        }
                    }
                }
                let _ = ev_tx.send(NetEvent::ClientGone);
            }
        }
    }
}

async fn wait_stop(cmd_rx: &Receiver<NetCommand>) {
    loop {
        tokio::time::sleep(Duration::from_millis(40)).await;
        match cmd_rx.try_recv() {
            Ok(NetCommand::Stop) => return,
            Ok(NetCommand::Send(_)) => {}
            Ok(NetCommand::Listen { .. }) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
        }
    }
}

async fn handle_client(
    stream: TcpStream,
    psk: &str,
    name: &str,
    cmd_rx: &Receiver<NetCommand>,
    ev_tx: &Sender<NetEvent>,
) -> Result<bool> {
    stream.set_nodelay(true)?;
    let (mut reader, mut writer) = stream.into_split();

    let hello = match read_msg(&mut reader).await {
        Ok(msg) => msg,
        Err(err) => anyhow::bail!("handshake read: {err}"),
    };
    let (client_name, screens) = match hello {
        Message::Hello {
            name,
            version,
            screens,
            psk: client_psk,
        } => {
            if version != PROTOCOL_VERSION {
                let _ = write_msg(
                    &mut writer,
                    &Message::HelloAck {
                        ok: false,
                        name: name.clone(),
                        screens: Vec::new(),
                        error: Some(format!("unsupported protocol {version}")),
                    },
                )
                .await;
                anyhow::bail!("protocol mismatch");
            }
            if client_psk != psk {
                let _ = write_msg(
                    &mut writer,
                    &Message::HelloAck {
                        ok: false,
                        name: name.clone(),
                        screens: Vec::new(),
                        error: Some("invalid psk".into()),
                    },
                )
                .await;
                anyhow::bail!("invalid psk");
            }
            (name, screens)
        }
        other => anyhow::bail!("expected Hello, got {other:?}"),
    };

    write_msg(
        &mut writer,
        &Message::HelloAck {
            ok: true,
            name: name.to_string(),
            screens: Vec::new(),
            error: None,
        },
    )
    .await?;
    let _ = ev_tx.send(NetEvent::ClientConnected {
        name: client_name,
        screens,
    });

    let (fast_tx, mut fast_rx) = tokio::sync::mpsc::unbounded_channel();
    bind_fast(fast_tx);
    let mut incoming = spawn_reader(reader);
    let mut ping = interval(Duration::from_secs(2));
    let result = async {
    loop {
        tokio::select! {
            msg = incoming.recv() => {
                let msg = msg.ok_or_else(|| anyhow!("reader closed"))??;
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
                        let _ = ev_tx.send(NetEvent::Incoming(other));
                    }
                }
            }
            msg = fast_rx.recv() => {
                let Some(msg) = msg else {
                    anyhow::bail!("fast writer closed");
                };
                write_msg(&mut writer, &msg).await?;
                while let Ok(more) = fast_rx.try_recv() {
                    write_msg(&mut writer, &more).await?;
                }
            }
            _ = ping.tick() => {
                write_msg(&mut writer, &Message::Ping { ts: protocol::now_millis() }).await?;
            }
            _ = tokio::time::sleep(Duration::from_millis(1)) => {
                loop {
                    match cmd_rx.try_recv() {
                        Ok(NetCommand::Send(msg)) => {
                            write_msg(&mut writer, &msg).await?;
                        }
                        Ok(NetCommand::Stop) => return Ok(true),
                        Ok(NetCommand::Listen { .. }) => {}
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(true),
                    }
                }
            }
        }
    }
    }.await;
    clear_fast();
    result
}
