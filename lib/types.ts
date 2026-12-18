export interface Profile {
  device_id: string
  nickname: string
  device_name: string
  os: string
  avatar: string | null
  status_message: string
  app_version: string
}

export type Theme = 'light' | 'dark' | 'system'

export interface Settings {
  host_replicas: boolean
  copies: number
  replica_gib: number
  download_dir: string
  auto_accept_files: boolean
  auto_accept_trusted: boolean
  auto_reconnect: boolean
  overwrite_existing: boolean
  discoverable: boolean
  theme: Theme
  tcp_port: number
  discovery_port: number
  broadcast_interval: number
  notifications_enabled: boolean
  os_notifications: boolean
  notify_devices: boolean
  notify_connections: boolean
  notify_transfers: boolean
  notify_messages: boolean
}

export type PeerStatus = 'online' | 'offline' | 'connecting' | 'pending' | 'connected'

export interface PeerView {
  device_id: string
  nickname: string
  device_name: string
  os: string
  avatar: string | null
  status_message: string
  app_version: string
  ip: string
  port: number
  status: PeerStatus
  last_seen: number
  trusted: boolean
}

export type TransferStatus =
  | 'pending'
  | 'waiting'
  | 'accepted'
  | 'active'
  | 'completed'
  | 'rejected'
  | 'cancelled'
  | 'failed'

export interface TransferView {
  id: string
  direction: 'outgoing' | 'incoming'
  peer_id: string
  peer_nickname: string
  peer_device_name: string
  peer_ip: string
  file_name: string
  file_path: string
  size: number
  transferred: number
  speed: number
  elapsed_ms: number
  eta_ms: number | null
  status: TransferStatus
  error: string | null
  created_at: number
  finished_at: number | null
  chat_id?: string | null
  chat_msg_id?: string | null
}

export interface HistoryRow {
  id: string
  direction: 'outgoing' | 'incoming'
  peer_id: string
  peer_nickname: string
  peer_device_name: string
  peer_ip: string
  file_name: string
  file_path: string
  size: number
  transferred: number
  status: TransferStatus
  error: string | null
  created_at: number
  finished_at: number
  duration_ms: number
  avg_speed: number
}

export interface HistoryPage {
  rows: HistoryRow[]
  total: number
  total_sent_bytes: number
  total_received_bytes: number
}

export interface HistoryQuery {
  direction: string | null
  status: string | null
  search: string | null
  limit: number
  offset: number
}

export interface ConnectionRequestView {
  code?: string
  device_id: string
  nickname: string
  device_name: string
  os: string
  avatar: string | null
  ip: string
  port: number
  created_at: number
}

export interface LocalInfo {
  device_id: string
  hostname: string
  os: string
  ips: string[]
  tcp_port: number
  discovery_port: number
  app_version: string
  db_path: string
}

export const TERMINAL_STATUSES: TransferStatus[] = ['completed', 'rejected', 'cancelled', 'failed']

export type ChatKind = 'direct' | 'group'
export type MemberRole = 'owner' | 'admin' | 'member'

export interface ChatPreview {
  author_nickname: string
  kind: string
  text: string
  created_at: number
  mine: boolean
}

export interface ChatView {
  id: string
  kind: ChatKind
  name: string
  avatar: string | null
  peer_id: string | null
  peer_status: string
  member_count: number
  online_count: number
  my_role: MemberRole | string
  left: boolean
  muted: boolean
  can_post: boolean
  unread: number
  last_message: ChatPreview | null
  last_activity: number
}

export interface MemberView {
  device_id: string
  nickname: string
  device_name: string
  os: string
  avatar: string | null
  role: MemberRole | string
  status: 'self' | 'connected' | 'online' | 'offline' | string
  ip: string
  is_me: boolean
}

export interface ChatDetail {
  chat: ChatView
  members: MemberView[]
  created_by: string
  created_at: number
  can_manage: boolean
  is_owner: boolean
}

export interface ReceiptView {
  device_id: string
  nickname: string
  status: string
  ts: number
}

export type FileState = 'none' | 'sent' | 'offered' | 'requested' | 'accepted' | 'rejected' | 'downloaded' | 'failed'

export interface MessageView {
  id: string
  chat_id: string
  author_id: string
  author_nickname: string
  author_device_name: string
  author_avatar: string | null
  /** image = any image/* incl. GIF; media = inline video/audio */
  kind: 'text' | 'image' | 'media' | 'file' | 'system'
  body: string
  image: string | null
  file_name: string | null
  file_size: number | null
  created_at: number
  lamport: number
  mine: boolean
  file_state: FileState | string
  local_path: string | null
  receipts: ReceiptView[]
}

export type NotificationCategory = 'devices' | 'connections' | 'transfers' | 'messages'

export interface NotificationView {
  id: string
  category: NotificationCategory
  kind: string
  title: string
  body: string
  ref_id: string | null
  avatar: string | null
  created_at: number
  read: boolean
}

export interface NotificationList {
  items: NotificationView[]
  unread: number
}

export interface VaultJob { id: string; name: string; phase: string; done: number; total: number }
export interface VaultReport {
  used: number
  foreign: number
  free: number
  peers: number
  root: string
  fingerprint: string
  error: string | null
  jobs: VaultJob[]
  files: { id: string; name: string; size: number; blocks: number; local: number; paused: boolean; copies: number; confirmed: number }[]
}
