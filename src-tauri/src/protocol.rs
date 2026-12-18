//! Length-prefixed JSON inside a Noise channel.
use std::collections::HashMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::models::{Profile, WireChatMeta, WireMessage, WireReceipt};

pub const APP_ID: &str = "lanshare";
pub const PROTOCOL_VERSION: u32 = 2;
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Msg {
    Hello {
        profile: Profile,
        port: u16,
        known: bool,
    },
    Confirm {
        accepted: bool,
    },
    Ping,
    Pong,
    ProfileUpdate {
        profile: Profile,
    },
    Mail {
        recipient: String,
        body: String,
        expires: i64,
    },
    MailAck {
        token: String,
    },
    DirectReady {
        chat_id: String,
    },
    FileOffer {
        transfer_id: String,
        file_name: String,
        manifest: crate::vault::Manifest,
    },
    FileProgress {
        transfer_id: String,
        done: u64,
        complete: bool,
    },
    Capacity {
        available: bool,
    },
    Lost {
        hashes: Vec<String>,
    },
    Have {
        hashes: Vec<String>,
    },
    Need {
        hash: String,
    },
    Replicate {
        hash: String,
    },
    Block {
        hash: String,
        data: String,
    },
    ChatMeta {
        meta: WireChatMeta,
    },
    ChatMessages {
        chat_id: String,
        messages: Vec<WireMessage>,
    },
    ChatSyncRequest {
        chat_id: String,
        heads: HashMap<String, i64>,
    },
    SyncNext {
        chat_id: String,
        heads: HashMap<String, i64>,
    },
    ChatReceipts {
        chat_id: String,
        receipts: Vec<WireReceipt>,
    },
    FileOfferResponse {
        transfer_id: String,
        accepted: bool,
    },
    TransferCancel {
        transfer_id: String,
    },
    Disconnect,
}

/// UDP discovery datagram.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Announce {
    pub app: String,
    pub v: u32,
    /// announce | bye
    pub kind: String,
    pub device_id: String,
    pub nickname: String,
    pub os: String,
    pub port: u16,
    pub app_version: String,
}

pub async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, msg: &Msg) -> Result<()> {
    let data = serde_json::to_vec(msg)?;
    if data.len() > MAX_FRAME {
        bail!("Слишком большой пакет")
    }
    w.write_u32(data.len() as u32).await?;
    w.write_all(&data).await?;
    w.flush().await?;
    Ok(())
}

pub async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> Result<Msg> {
    let len = r.read_u32().await? as usize;
    if len > MAX_FRAME {
        bail!("frame too large: {len}");
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}
