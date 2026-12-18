use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Profile {
    pub device_id: String,
    pub nickname: String,
    pub device_name: String,
    pub os: String,
    /// Avatar as a data URL (image/jpeg or image/png, resized on the frontend).
    pub avatar: Option<String>,
    pub status_message: String,
    pub app_version: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub host_replicas: bool,
    pub replica_gib: u32,
    pub copies: u32,
    pub download_dir: String,
    pub auto_accept_files: bool,
    pub auto_accept_trusted: bool,
    pub auto_reconnect: bool,
    pub overwrite_existing: bool,
    pub discoverable: bool,
    pub theme: String,
    pub tcp_port: u16,
    pub discovery_port: u16,
    pub broadcast_interval: u64,
    pub notifications_enabled: bool,
    pub os_notifications: bool,
    pub notify_devices: bool,
    pub notify_connections: bool,
    pub notify_transfers: bool,
    pub notify_messages: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            host_replicas: false,
            replica_gib: 5,
            copies: 3,
            download_dir: crate::util::default_download_dir(),
            auto_accept_files: false,
            auto_accept_trusted: true,
            auto_reconnect: true,
            overwrite_existing: false,
            discoverable: true,
            theme: "light".into(),
            tcp_port: 47701,
            discovery_port: 47700,
            broadcast_interval: 2,
            notifications_enabled: true,
            os_notifications: true,
            notify_devices: true,
            notify_connections: true,
            notify_transfers: true,
            notify_messages: true,
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct PeerView {
    pub device_id: String,
    pub nickname: String,
    pub device_name: String,
    pub os: String,
    pub avatar: Option<String>,
    pub status_message: String,
    pub app_version: String,
    pub ip: String,
    pub port: u16,
    /// online | offline | connecting | pending | connected
    pub status: String,
    pub last_seen: i64,
    pub trusted: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct TransferView {
    pub id: String,
    /// outgoing | incoming
    pub direction: String,
    pub peer_id: String,
    pub peer_nickname: String,
    pub peer_device_name: String,
    pub peer_ip: String,
    pub file_name: String,
    pub file_path: String,
    pub size: u64,
    pub transferred: u64,
    /// bytes per second
    pub speed: f64,
    pub elapsed_ms: u64,
    pub eta_ms: Option<u64>,
    /// pending | waiting | accepted | active | completed | rejected | cancelled | failed
    pub status: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    pub chat_id: Option<String>,
    pub chat_msg_id: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct HistoryRow {
    pub id: String,
    pub direction: String,
    pub peer_id: String,
    pub peer_nickname: String,
    pub peer_device_name: String,
    pub peer_ip: String,
    pub file_name: String,
    pub file_path: String,
    pub size: u64,
    pub transferred: u64,
    pub status: String,
    pub error: Option<String>,
    pub created_at: i64,
    pub finished_at: i64,
    pub duration_ms: u64,
    pub avg_speed: f64,
}

#[derive(Serialize, Clone, Debug)]
pub struct HistoryPage {
    pub rows: Vec<HistoryRow>,
    pub total: i64,
    pub total_sent_bytes: i64,
    pub total_received_bytes: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct ConnectionRequestView {
    pub code: String,
    pub device_id: String,
    pub nickname: String,
    pub device_name: String,
    pub os: String,
    pub avatar: Option<String>,
    pub ip: String,
    pub port: u16,
    pub created_at: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct LocalInfo {
    pub device_id: String,
    pub hostname: String,
    pub os: String,
    pub ips: Vec<String>,
    pub tcp_port: u16,
    pub discovery_port: u16,
    pub app_version: String,
    pub db_path: String,
}

// ---------- chat: wire types (replicated between devices) ----------

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct WireMember {
    pub device_id: String,
    pub nickname: String,
    pub device_name: String,
    pub os: String,
    pub avatar: Option<String>,
    /// owner | admin | member
    pub role: String,
    pub added_by: String,
    pub added_at: i64,
}

/// Group metadata. Every change bumps `version`; peers keep the highest
/// (version, updated_by) that passes permission validation.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct WireChatMeta {
    pub keys: std::collections::BTreeMap<String, String>,
    pub signature: String,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub avatar: Option<String>,
    pub created_by: String,
    pub created_at: i64,
    pub version: i64,
    pub updated_by: String,
    pub updated_at: i64,
    pub members: Vec<WireMember>,
}

/// A chat message. Identity is (chat_id, author_id, seq); seq is a per-author counter
/// which lets peers describe what they hold as compact per-author "heads".
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct WireMessage {
    pub signature: String,
    pub manifest: Option<crate::vault::Manifest>,
    pub id: String,
    pub chat_id: String,
    pub author_id: String,
    pub author_nickname: String,
    pub author_device_name: String,
    pub seq: i64,
    pub lamport: i64,
    /// text | image | file | system
    pub kind: String,
    pub body: String,
    pub image: Option<String>,
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct WireReceipt {
    pub signature: String,
    pub msg_id: String,
    pub chat_id: String,
    pub device_id: String,
    /// accepted | rejected | downloaded | failed
    pub status: String,
    pub ts: i64,
}

// ---------- chat: views for the UI ----------

#[derive(Serialize, Clone, Debug)]
pub struct ChatPreview {
    pub author_nickname: String,
    pub kind: String,
    pub text: String,
    pub created_at: i64,
    pub mine: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct ChatView {
    pub id: String,
    /// direct | group
    pub kind: String,
    pub name: String,
    pub avatar: Option<String>,
    pub peer_id: Option<String>,
    /// For direct chats: connected | online | offline
    pub peer_status: String,
    pub member_count: usize,
    pub online_count: usize,
    pub my_role: String,
    pub left: bool,
    pub muted: bool,
    pub can_post: bool,
    pub unread: i64,
    pub last_message: Option<ChatPreview>,
    pub last_activity: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct MemberView {
    pub device_id: String,
    pub nickname: String,
    pub device_name: String,
    pub os: String,
    pub avatar: Option<String>,
    pub role: String,
    /// self | connected | online | offline
    pub status: String,
    pub ip: String,
    pub is_me: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct ChatDetail {
    pub chat: ChatView,
    pub members: Vec<MemberView>,
    pub created_by: String,
    pub created_at: i64,
    pub can_manage: bool,
    pub is_owner: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct ReceiptView {
    pub device_id: String,
    pub nickname: String,
    pub status: String,
    pub ts: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct MessageView {
    pub id: String,
    pub chat_id: String,
    pub author_id: String,
    pub author_nickname: String,
    pub author_device_name: String,
    pub author_avatar: Option<String>,
    pub kind: String,
    pub body: String,
    pub image: Option<String>,
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
    pub created_at: i64,
    pub lamport: i64,
    pub mine: bool,
    /// none | sent | offered | requested | accepted | rejected | downloaded | failed
    pub file_state: String,
    pub local_path: Option<String>,
    pub receipts: Vec<ReceiptView>,
}

#[derive(Serialize, Clone, Debug)]
pub struct NotificationView {
    pub id: String,
    /// devices | connections | transfers | messages
    pub category: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub ref_id: Option<String>,
    pub avatar: Option<String>,
    pub created_at: i64,
    pub read: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct NotificationList {
    pub items: Vec<NotificationView>,
    pub unread: i64,
}

#[derive(Clone, Debug)]
pub struct TrustedPeer {
    pub profile: Profile,
    pub last_ip: String,
    pub last_port: u16,
    pub last_connected: i64,
}
