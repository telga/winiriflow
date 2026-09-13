use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 24808;
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// Mouse buttons aligned with Linux evdev BTN_* low bytes.
pub const BTN_LEFT: u8 = 1;
pub const BTN_RIGHT: u8 = 2;
pub const BTN_MIDDLE: u8 = 3;
pub const BTN_BACK: u8 = 8;
pub const BTN_FORWARD: u8 = 9;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Screen {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Message {
    Hello {
        name: String,
        version: u32,
        screens: Vec<Screen>,
        psk: String,
    },
    HelloAck {
        ok: bool,
        name: String,
        screens: Vec<Screen>,
        error: Option<String>,
    },
    Enter {
        screen: String,
        x: f32,
        y: f32,
    },
    Leave,
    MouseRel {
        dx: f32,
        dy: f32,
    },
    MouseButton {
        button: u8,
        pressed: bool,
    },
    MouseWheel {
        dx: f32,
        dy: f32,
    },
    Key {
        code: u16,
        pressed: bool,
    },
    Modifiers {
        depressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    },
    Clipboard {
        seq: u64,
        mime: String,
        data: Vec<u8>,
    },
    Ping {
        ts: u64,
    },
    Pong {
        ts: u64,
    },
    Error {
        msg: String,
    },
}

pub async fn write_msg<W: AsyncWrite + Unpin>(writer: &mut W, msg: &Message) -> Result<()> {
    let bytes = bincode::serialize(msg).context("serialize message")?;
    if bytes.len() > MAX_MESSAGE_BYTES {
        bail!("message too large ({} bytes)", bytes.len());
    }
    let len = u32::try_from(bytes.len()).context("message length")?;
    writer.write_all(&len.to_le_bytes()).await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

pub async fn read_msg<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Message> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await.context("read length")?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_MESSAGE_BYTES {
        bail!("invalid message length {len}");
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await.context("read payload")?;
    bincode::deserialize(&buf).context("deserialize message")
}

/// Reads on a dedicated task so `tokio::select!` cannot cancel a mid-frame read.
pub fn spawn_reader<R>(mut reader: R) -> tokio::sync::mpsc::UnboundedReceiver<Result<Message>>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let result = read_msg(&mut reader).await;
            let failed = result.is_err();
            if tx.send(result).is_err() || failed {
                break;
            }
        }
    });
    rx
}

pub fn now_millis() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_hello() {
        let msg = Message::Hello {
            name: "niri".into(),
            version: PROTOCOL_VERSION,
            screens: vec![Screen {
                id: "DP-1".into(),
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            }],
            psk: "secret".into(),
        };
        let mut buf = Vec::new();
        write_msg(&mut buf, &msg).await.unwrap();
        let decoded = read_msg(&mut buf.as_slice()).await.unwrap();
        match decoded {
            Message::Hello { name, psk, .. } => {
                assert_eq!(name, "niri");
                assert_eq!(psk, "secret");
            }
            _ => panic!("wrong variant"),
        }
    }
}
