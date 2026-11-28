//! Framing: every control message is `u32 big-endian length` + JSON body.
//! File data connections send one `FileStream` frame, receive `StreamReady`,
//! then raw bytes follow; the receiver answers with a single `1` byte on success.

use std::collections::HashMap;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::models::{Profile, WireChatMeta, WireMessage, WireReceipt};

pub const APP_ID: &str = "lanshare";
pub const PROTOCOL_VERSION: u32 = 1;
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Msg {
    InfoRequest,
    InfoResponse {
        profile: Profile,
    },
    ConnectRequest {
        profile: Profile,
        port: u16,
    },
    ConnectResponse {
        accepted: bool,
        profile: Option<Profile>,
        reason: Option<String>,
    },
    Ping,
    Pong,
    ProfileUpdate {
        profile: Profile,
    },
    FileOffer {
        transfer_id: String,
        file_name: String,
        size: u64,
        #[serde(default)]
        chat_id: Option<String>,
        #[serde(default)]
        chat_msg_id: Option<String>,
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
    ChatReceipts {
        chat_id: String,
        receipts: Vec<WireReceipt>,
    },
    ChatFileRequest {
        chat_id: String,
        msg_id: String,
    },
    FileOfferResponse {
        transfer_id: String,
        accepted: bool,
    },
    TransferCancel {
        transfer_id: String,
    },
    FileStream {
        transfer_id: String,
        device_id: String,
    },
    StreamReady {
        ok: bool,
        reason: Option<String>,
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
    pub device_name: String,
    pub os: String,
    pub status_message: String,
    pub port: u16,
    pub avatar_hash: u64,
    pub app_version: String,
}

pub async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, msg: &Msg) -> Result<()> {
    let data = serde_json::to_vec(msg)?;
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
