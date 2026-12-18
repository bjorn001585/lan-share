import type {
  ChatDetail,
  ChatKind,
  ChatView,
  MemberRole,
  MessageView,
  NotificationCategory,
  NotificationView,
  ConnectionRequestView,
  HistoryPage,
  HistoryRow,
  LocalInfo,
  PeerView,
  Profile,
  Settings,
  TransferView,
} from './types'
import { TERMINAL_STATUSES } from './types'

// In-browser stand-in for the Rust backend so the UI can be previewed outside Tauri.

type Handler = (payload: unknown) => void

const listeners = new Map<string, Set<Handler>>()
const emit = (event: string, payload: unknown) => listeners.get(event)?.forEach((h) => h(payload))

const now = () => Date.now()
const uid = () => Math.random().toString(36).slice(2) + now().toString(36)

let profile: Profile = {
  device_id: 'local-demo-device',
  nickname: 'Алексей',
  device_name: 'WORKSTATION-01',
  os: 'Windows 11',
  avatar: null,
  status_message: 'На связи',
  app_version: '0.1.0',
}

let settings: Settings = {
  download_dir: 'C:\\Users\\Алексей\\Downloads',
  host_replicas: false, copies: 3, replica_gib: 5,
  auto_accept_files: false,
  auto_accept_trusted: true,
  auto_reconnect: true,
  overwrite_existing: false,
  discoverable: true,
  theme: 'light',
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

const peers: PeerView[] = [
  {
    device_id: 'p-mac',
    nickname: 'Марина',
    device_name: 'MacBook-Pro-Marina',
    os: 'macOS 15.2',
    avatar: null,
    status_message: 'Дизайн-отдел',
    app_version: '0.1.0',
    ip: '192.168.1.24',
    port: 47701,
    status: 'connected',
    last_seen: now(),
    trusted: true,
  },
  {
    device_id: 'p-linux',
    nickname: 'Денис',
    device_name: 'ubuntu-devbox',
    os: 'Ubuntu 24.04',
    avatar: null,
    status_message: '',
    app_version: '0.1.0',
    ip: '192.168.1.31',
    port: 47701,
    status: 'connected',
    last_seen: now(),
    trusted: true,
  },
  {
    device_id: 'p-win',
    nickname: 'Ирина',
    device_name: 'LAPTOP-IRINA',
    os: 'Windows 10',
    avatar: null,
    status_message: 'Бухгалтерия',
    app_version: '0.1.0',
    ip: '192.168.1.57',
    port: 47701,
    status: 'online',
    last_seen: now(),
    trusted: false,
  },
  {
    device_id: 'p-old',
    nickname: 'Сервер',
    device_name: 'nas-storage',
    os: 'Debian 12',
    avatar: null,
    status_message: '',
    app_version: '0.1.0',
    ip: '192.168.1.10',
    port: 47701,
    status: 'offline',
    last_seen: now() - 1000 * 60 * 42,
    trusted: true,
  },
]

let requests: ConnectionRequestView[] = []
const transfers = new Map<string, TransferView>()

const fileNames = [
  'Отчёт_Q3_2026.xlsx',
  'presentation-final.pptx',
  'photo_2026_10_14.jpg',
  'backup.tar.gz',
  'ubuntu-24.04-desktop-amd64.iso',
  'Договор №418.pdf',
  'design-system.fig',
  'video_meeting.mp4',
  'notes.txt',
  'project-src.zip',
]
const statuses: HistoryRow['status'][] = ['completed', 'completed', 'completed', 'completed', 'rejected', 'cancelled', 'failed']

let history: HistoryRow[] = Array.from({ length: 64 }, (_, i) => {
  const peer = peers[i % peers.length]
  const size = Math.round(Math.random() * 900_000_000) + 12_000
  const status = statuses[i % statuses.length]
  const duration = Math.round(size / (20_000_000 + Math.random() * 60_000_000)) * 1000 + 800
  const finished = now() - i * 1000 * 60 * 47
  return {
    id: `h-${i}`,
    direction: i % 3 === 0 ? 'outgoing' : 'incoming',
    peer_id: peer.device_id,
    peer_nickname: peer.nickname,
    peer_device_name: peer.device_name,
    peer_ip: peer.ip,
    file_name: fileNames[i % fileNames.length],
    file_path: `C:\\Users\\Алексей\\Downloads\\${fileNames[i % fileNames.length]}`,
    size,
    transferred: status === 'completed' ? size : Math.round(size * 0.4),
    status,
    error: status === 'failed' ? 'Соединение разорвано отправителем' : null,
    created_at: finished - duration,
    finished_at: finished,
    duration_ms: duration,
    avg_speed: (size / duration) * 1000,
  }
})

const transferList = () => [...transfers.values()].sort((a, b) => b.created_at - a.created_at)

function pushHistory(t: TransferView) {
  const finished = t.finished_at ?? now()
  history = [
    {
      id: t.id,
      direction: t.direction,
      peer_id: t.peer_id,
      peer_nickname: t.peer_nickname,
      peer_device_name: t.peer_device_name,
      peer_ip: t.peer_ip,
      file_name: t.file_name,
      file_path: t.file_path,
      size: t.size,
      transferred: t.transferred,
      status: t.status,
      error: t.error,
      created_at: t.created_at,
      finished_at: finished,
      duration_ms: t.elapsed_ms,
      avg_speed: t.elapsed_ms > 0 ? (t.transferred / t.elapsed_ms) * 1000 : 0,
    },
    ...history,
  ]
  emit('history-updated', null)
}

function finish(t: TransferView, status: TransferView['status'], error: string | null = null) {
  if (TERMINAL_STATUSES.includes(t.status)) return
  t.status = status
  t.error = error
  t.finished_at = now()
  t.eta_ms = null
  t.speed = t.elapsed_ms > 0 ? (t.transferred / t.elapsed_ms) * 1000 : 0
  pushHistory(t)
  onTransferFinished(t)
}

function makeTransfer(direction: TransferView['direction'], peer: PeerView, name: string, size: number): TransferView {
  return {
    id: uid(),
    direction,
    peer_id: peer.device_id,
    peer_nickname: peer.nickname,
    peer_device_name: peer.device_name,
    peer_ip: peer.ip,
    file_name: name,
    file_path: direction === 'incoming' ? `${settings.download_dir}\\${name}` : name,
    size,
    transferred: 0,
    speed: 0,
    elapsed_ms: 0,
    eta_ms: null,
    status: direction === 'incoming' ? 'pending' : 'waiting',
    error: null,
    created_at: now(),
    finished_at: null,
  }
}

let started = false
function boot() {
  if (started || typeof window === 'undefined') return
  started = true
  const linux = peers[1]
  const out = makeTransfer('outgoing', linux, 'ubuntu-24.04-desktop-amd64.iso', 6_114_656_256)
  out.status = 'active'
  out.transferred = 1_840_000_000
  out.elapsed_ms = 31_000
  transfers.set(out.id, out)

  setInterval(() => {
    for (const t of transfers.values()) {
      if (t.status !== 'active') continue
      const speed = (t.direction === 'incoming' ? 48 : 92) * 1024 * 1024 * (0.85 + Math.random() * 0.3)
      t.speed = t.speed ? t.speed * 0.7 + speed * 0.3 : speed
      t.transferred = Math.min(t.size, t.transferred + speed / 4)
      t.elapsed_ms += 250
      t.eta_ms = ((t.size - t.transferred) / t.speed) * 1000
      if (t.transferred >= t.size) finish(t, 'completed')
    }
    for (const p of peers) if (p.status !== 'offline') p.last_seen = now()
    emit('transfers-updated', transferList())
  }, 250)

  setTimeout(() => {
    const win = peers[2]
    requests = [
      {
        device_id: win.device_id,
        nickname: win.nickname,
        device_name: win.device_name,
        os: win.os,
        avatar: null,
        ip: win.ip,
        port: win.port,
        created_at: now(),
      },
    ]
    win.status = 'pending'
    emit('connection-requests', requests)
    emit('peers-updated', peers)
    pushNotification('connections', 'request', 'Запрос на подключение', `${win.nickname} (${win.device_name}, ${win.ip})`, win.device_id)
  }, 5000)

  seedChats()
  setTimeout(() => {
    pushNotification('devices', 'found', 'Найдено новое устройство', `${peers[2].nickname} · ${peers[2].device_name} · ${peers[2].ip}`, peers[2].device_id)
  }, 1500)

  setTimeout(() => {
    const group = [...chats.values()].find((c) => c.kind === 'group')
    if (!group) return
    const m = makeMessage(group, 'p-linux', 'file', { file_name: 'Отчёт_спринт_48.xlsx', file_size: 2_481_334 })
    m.file_state = 'offered'
    pushMessage(group, m)
    const t = makeTransfer('incoming', peers[1], m.file_name!, m.file_size!)
    t.chat_id = group.id
    t.chat_msg_id = m.id
    transfers.set(t.id, t)
    emit('transfers-updated', transferList())
  }, 7000)

  setTimeout(() => {
    const offer = makeTransfer('incoming', peers[0], 'Макет_главной_v4.png', 18_404_221)
    transfers.set(offer.id, offer)
    emit('transfers-updated', transferList())
    pushNotification('transfers', 'offer', 'Входящий файл', `${peers[0].nickname} хочет отправить «${offer.file_name}»`, offer.id)
  }, 9000)
}

function startTransfer(t: TransferView) {
  t.status = 'active'
  if (t.direction === 'incoming' && t.chat_msg_id) {
    const m = findMessage(t.chat_id, t.chat_msg_id)
    if (m) {
      m.file_state = 'accepted'
      emit('chat-messages-updated', t.chat_id)
    }
  }
  emit('transfers-updated', transferList())
}

// ---------- chat demo: each device keeps its own replica; here it's all simulated in memory ----------

interface MockChat {
  id: string
  kind: ChatKind
  name: string
  avatar: string | null
  peer_id: string | null
  created_by: string
  created_at: number
  members: { device_id: string; role: MemberRole }[]
  muted: boolean
  unread: number
  left: boolean
  messages: MessageView[]
}

const chats = new Map<string, MockChat>()
let notifications: NotificationView[] = []
let lamport = 0
let activeChat: string | null = null

const ME = () => profile.device_id
const peerById = (id: string | null) => peers.find((p) => p.device_id === id)

function memberInfo(id: string) {
  if (id === ME()) {
    return { nickname: profile.nickname, device_name: profile.device_name, os: profile.os, avatar: profile.avatar, ip: '192.168.1.15', status: 'self' }
  }
  const p = peerById(id)
  if (!p) return { nickname: 'Неизвестно', device_name: '', os: '', avatar: null, ip: '', status: 'offline' }
  const status = p.status === 'connected' ? 'connected' : p.status === 'offline' ? 'offline' : 'online'
  return { nickname: p.nickname, device_name: p.device_name, os: p.os, avatar: p.avatar, ip: p.ip, status }
}

function findMessage(chatId: string | null | undefined, msgId: string) {
  return chatId ? chats.get(chatId)?.messages.find((m) => m.id === msgId) : undefined
}

function makeMessage(chat: MockChat, authorId: string, kind: MessageView['kind'], extra: Partial<MessageView> = {}, at = now()): MessageView {
  const a = memberInfo(authorId)
  return {
    id: uid(),
    chat_id: chat.id,
    author_id: authorId,
    author_nickname: a.nickname,
    author_device_name: a.device_name,
    author_avatar: a.avatar,
    kind,
    body: '',
    image: null,
    file_name: null,
    file_size: null,
    created_at: at,
    lamport: ++lamport,
    mine: authorId === ME(),
    file_state: kind === 'file' ? (authorId === ME() ? 'sent' : 'none') : 'none',
    local_path: null,
    receipts: [],
    ...extra,
  }
}

function previewText(m: MessageView) {
  if (m.kind === 'image' || m.kind === 'media') {
    const mime = m.image?.startsWith('data:') ? m.image.slice(5).split(/[;,]/)[0] : ''
    const label = mime === 'image/gif' ? 'GIF' : mime.startsWith('video/') ? 'Видео' : mime.startsWith('audio/') ? 'Аудио' : 'Изображение'
    return m.body ? `${label}: ${m.body}` : label
  }
  if (m.kind === 'file') return `Файл: ${m.file_name}`
  return m.body
}

function pushMessage(chat: MockChat, m: MessageView) {
  chat.messages.push(m)
  if (!m.mine && m.kind !== 'system' && activeChat !== chat.id) {
    chat.unread++
    if (!chat.muted) {
      const title = chat.kind === 'group' ? `${m.author_nickname} · ${chat.name}` : m.author_nickname
      pushNotification('messages', m.kind === 'file' ? 'file' : 'message', title, previewText(m), chat.id, m.author_avatar)
    }
  }
  emit('chat-messages-updated', chat.id)
  emit('chats-updated', null)
}

function systemMessage(chat: MockChat, text: string) {
  pushMessage(chat, makeMessage(chat, ME(), 'system', { body: text, mine: false }))
}

function pushNotification(category: NotificationCategory, kind: string, title: string, body: string, refId: string | null = null, avatar: string | null = null) {
  const enabled = { devices: settings.notify_devices, connections: settings.notify_connections, transfers: settings.notify_transfers, messages: settings.notify_messages }
  if (!settings.notifications_enabled || !enabled[category]) return
  const n: NotificationView = { id: uid(), category, kind, title, body, ref_id: refId, avatar, created_at: now(), read: false }
  notifications = [n, ...notifications].slice(0, 200)
  emit('notification', n)
  showWebNotification(title, body)
}

/** In the browser demo, the Web Notifications API stands in for the OS notifications Tauri sends. */
function showWebNotification(title: string, body: string) {
  if (!settings.os_notifications || typeof Notification === 'undefined') return
  try {
    if (Notification.permission === 'granted') new Notification(title, { body })
    else if (Notification.permission === 'default') Notification.requestPermission().catch(() => {})
  } catch {
    // Notifications are unavailable inside some sandboxed iframes.
  }
}

function onTransferFinished(t: TransferView) {
  if (t.direction === 'incoming' && t.status === 'completed') {
    pushNotification('transfers', 'completed', 'Файл получен', `«${t.file_name}» от ${t.peer_nickname}`, t.id)
  } else if (t.direction === 'outgoing' && t.status === 'rejected') {
    pushNotification('transfers', 'rejected', 'Получатель отказался', `${t.peer_nickname} отклонил «${t.file_name}»`, t.id)
  } else if (t.direction === 'outgoing' && t.status === 'completed') {
    pushNotification('transfers', 'sent', 'Файл доставлен', `«${t.file_name}» → ${t.peer_nickname}`, t.id)
  } else if (t.status === 'failed') {
    pushNotification('transfers', 'failed', 'Ошибка передачи', `«${t.file_name}»: ${t.error ?? 'соединение прервано'}`, t.id)
  }
  if (!t.chat_msg_id) return
  const m = findMessage(t.chat_id, t.chat_msg_id)
  if (!m) return
  const outcome = t.status === 'completed' ? 'downloaded' : t.status === 'rejected' ? 'rejected' : 'failed'
  if (t.direction === 'incoming') {
    m.file_state = outcome
    if (outcome === 'downloaded') m.local_path = t.file_path
  } else {
    m.receipts = [...m.receipts.filter((r) => r.device_id !== t.peer_id), { device_id: t.peer_id, nickname: t.peer_nickname, status: outcome, ts: now() }]
  }
  emit('chat-messages-updated', t.chat_id)
}

function chatView(c: MockChat): ChatView {
  const others = c.members.filter((m) => m.device_id !== ME()).map((m) => memberInfo(m.device_id).status)
  const peer = c.kind === 'direct' ? peerById(c.peer_id) : undefined
  const last = c.messages[c.messages.length - 1]
  const peerStatus = peer ? memberInfo(peer.device_id).status : ''
  return {
    id: c.id,
    kind: c.kind,
    name: peer?.nickname ?? c.name,
    avatar: c.kind === 'direct' ? (peer?.avatar ?? null) : c.avatar,
    peer_id: c.peer_id,
    peer_status: peerStatus,
    member_count: c.members.length,
    online_count: others.filter((s) => s !== 'offline').length + (c.left ? 0 : 1),
    my_role: c.members.find((m) => m.device_id === ME())?.role ?? 'member',
    left: c.left,
    muted: c.muted,
    can_post: !c.left && (c.kind === 'group' || peerStatus === 'connected'),
    unread: c.unread,
    last_message: last ? { author_nickname: last.author_nickname, kind: last.kind, text: previewText(last), created_at: last.created_at, mine: last.mine } : null,
    last_activity: last?.created_at ?? c.created_at,
  }
}

function chatDetail(c: MockChat): ChatDetail {
  const myRole = c.members.find((m) => m.device_id === ME())?.role
  return {
    chat: chatView(c),
    members: c.members
      .map((m) => {
        const i = memberInfo(m.device_id)
        return { device_id: m.device_id, nickname: i.nickname, device_name: i.device_name, os: i.os, avatar: i.avatar, role: m.role, status: i.status, ip: i.ip, is_me: m.device_id === ME() }
      })
      .sort((a, b) => ROLE_ORDER[a.role] - ROLE_ORDER[b.role]),
    created_by: c.created_by,
    created_at: c.created_at,
    can_manage: !c.left && (myRole === 'owner' || myRole === 'admin'),
    is_owner: myRole === 'owner',
  }
}

const ROLE_ORDER: Record<string, number> = { owner: 0, admin: 1, member: 2 }

function getChat(id: unknown) {
  const c = chats.get(id as string)
  if (!c) throw 'Чат не найден'
  return c
}

function requireManage(c: MockChat) {
  if (!chatDetail(c).can_manage) throw 'Только владелец или администратор может изменять группу'
}

function newChat(kind: ChatKind, name: string, members: MockChat['members'], peerId: string | null = null, at = now()): MockChat {
  const c: MockChat = { id: uid(), kind, name, avatar: null, peer_id: peerId, created_by: ME(), created_at: at, members, muted: false, unread: 0, left: false, messages: [] }
  chats.set(c.id, c)
  return c
}

function seedChats() {
  const min = 60_000
  const t0 = now()
  const marina = newChat('direct', 'Марина', [{ device_id: ME(), role: 'member' }, { device_id: 'p-mac', role: 'member' }], 'p-mac', t0 - 300 * min)
  const seed = (c: MockChat, m: MessageView) => c.messages.push(m)
  seed(marina, makeMessage(marina, 'p-mac', 'text', { body: 'Привет! Скинешь макеты главной?' }, t0 - 52 * min))
  seed(marina, makeMessage(marina, ME(), 'text', { body: 'Да, сейчас отправлю последнюю версию' }, t0 - 50 * min))
  seed(
    marina,
    makeMessage(marina, ME(), 'file', {
      file_name: 'Макеты_главной_v3.fig',
      file_size: 31_457_280,
      receipts: [{ device_id: 'p-mac', nickname: 'Марина', status: 'downloaded', ts: t0 - 48 * min }],
    }, t0 - 49 * min),
  )
  seed(marina, makeMessage(marina, 'p-mac', 'image', { image: '/demo/chat-photo.png', body: 'Вот так выглядит на проекторе' }, t0 - 31 * min))
  seed(marina, makeMessage(marina, 'p-mac', 'text', { body: 'Отлично получилось, спасибо!' }, t0 - 30 * min))
  marina.unread = 2

  const denis = newChat('direct', 'Денис', [{ device_id: ME(), role: 'member' }, { device_id: 'p-linux', role: 'member' }], 'p-linux', t0 - 900 * min)
  seed(denis, makeMessage(denis, 'p-linux', 'text', { body: 'Сборка под Linux готова, проверь когда будет время' }, t0 - 190 * min))
  seed(denis, makeMessage(denis, ME(), 'text', { body: 'Ок, гляну после обеда' }, t0 - 185 * min))

  const group = newChat('group', 'Дизайн-команда', [
    { device_id: ME(), role: 'owner' },
    { device_id: 'p-mac', role: 'admin' },
    { device_id: 'p-linux', role: 'member' },
    { device_id: 'p-old', role: 'member' },
  ], null, t0 - 1440 * min)
  seed(group, makeMessage(group, ME(), 'system', { body: 'Алексей создал группу «Дизайн-команда»', mine: false }, t0 - 1440 * min))
  seed(group, makeMessage(group, 'p-mac', 'text', { body: 'Всем привет! Здесь будем делиться материалами по проекту' }, t0 - 1400 * min))
  seed(group, makeMessage(group, 'p-mac', 'file', { file_name: 'Брендбук_2026.pdf', file_size: 24_117_248, file_state: 'downloaded', local_path: `${settings.download_dir}\\Брендбук_2026.pdf` }, t0 - 1390 * min))
  seed(group, makeMessage(group, 'p-linux', 'file', { file_name: 'assets-pack.zip', file_size: 327_155_712 }, t0 - 140 * min))
  seed(group, makeMessage(group, 'p-linux', 'text', { body: 'Кто ещё не скачал ассеты — забирайте, пока я в сети' }, t0 - 139 * min))
  group.unread = 1
}

const REPLIES = ['Принято!', 'Сейчас посмотрю', 'Отлично, спасибо', 'Ок', 'Да, согласен', 'Получил, всё открывается']

function simulateReply(c: MockChat) {
  const online = c.members.filter((m) => m.device_id !== ME() && memberInfo(m.device_id).status === 'connected')
  if (!online.length) return
  const who = online[Math.floor(Math.random() * online.length)].device_id
  setTimeout(() => {
    if (!chats.has(c.id)) return
    pushMessage(c, makeMessage(c, who, 'text', { body: REPLIES[Math.floor(Math.random() * REPLIES.length)] }))
  }, 1800 + Math.random() * 1500)
}

const chatHandlers: Record<string, (args: Args) => unknown> = {
  get_chats: () => [...chats.values()].map(chatView).sort((a, b) => b.last_activity - a.last_activity),
  get_chat_detail: (a) => chatDetail(getChat(a?.chatId)),
  get_chat_messages: (a) => [...getChat(a?.chatId).messages].sort((x, y) => x.created_at - y.created_at),
  open_direct_chat: (a) => {
    const id = a?.deviceId as string
    const existing = [...chats.values()].find((c) => c.kind === 'direct' && c.peer_id === id)
    if (existing) return existing.id
    const p = peerById(id)
    if (!p || p.status !== 'connected') throw 'Чат доступен только с подключёнными устройствами'
    const c = newChat('direct', p.nickname, [{ device_id: ME(), role: 'member' }, { device_id: id, role: 'member' }], id)
    emit('chats-updated', null)
    return c.id
  },
  create_group: (a) => {
    const name = String(a?.name ?? '').trim()
    if (!name) throw 'Введите название группы'
    const ids = (a?.memberIds as string[]) ?? []
    if (!ids.length) throw 'Добавьте хотя бы одного участника'
    const c = newChat('group', name, [{ device_id: ME(), role: 'owner' }, ...ids.map((id) => ({ device_id: id, role: 'member' as const }))])
    c.avatar = (a?.avatar as string) ?? null
    systemMessage(c, `${profile.nickname} создал группу «${name}»`)
    return c.id
  },
  update_group: (a) => {
    const c = getChat(a?.chatId)
    requireManage(c)
    const name = String(a?.name ?? '').trim()
    if (!name) throw 'Введите название группы'
    if (name !== c.name) systemMessage(c, `${profile.nickname} переименовал группу в «${name}»`)
    c.name = name
    c.avatar = (a?.avatar as string) ?? null
    emit('chats-updated', null)
  },
  add_group_members: (a) => {
    const c = getChat(a?.chatId)
    requireManage(c)
    for (const id of (a?.memberIds as string[]) ?? []) {
      if (c.members.some((m) => m.device_id === id)) continue
      c.members.push({ device_id: id, role: 'member' })
      systemMessage(c, `${profile.nickname} добавил(а) ${memberInfo(id).nickname}`)
    }
  },
  remove_group_member: (a) => {
    const c = getChat(a?.chatId)
    requireManage(c)
    const target = c.members.find((m) => m.device_id === a?.deviceId)
    if (!target) return
    if (target.role === 'owner') throw 'Нельзя удалить владельца группы'
    if (target.role === 'admin' && !chatDetail(c).is_owner) throw 'Администратора может удалить только владелец'
    c.members = c.members.filter((m) => m !== target)
    systemMessage(c, `${profile.nickname} удалил(а) ${memberInfo(target.device_id).nickname}`)
  },
  set_member_role: (a) => {
    const c = getChat(a?.chatId)
    if (!chatDetail(c).is_owner) throw 'Менять роли может только владелец'
    const target = c.members.find((m) => m.device_id === a?.deviceId)
    const role = a?.role as MemberRole
    if (!target || target.role === 'owner' || (role !== 'admin' && role !== 'member')) return
    target.role = role
    systemMessage(c, `${memberInfo(target.device_id).nickname} ${role === 'admin' ? 'теперь администратор' : 'больше не администратор'}`)
  },
  leave_group: (a) => {
    const c = getChat(a?.chatId)
    const me = c.members.find((m) => m.device_id === ME())
    if (me?.role === 'owner') {
      const heir = c.members.find((m) => m.role === 'admin') ?? c.members.find((m) => m.device_id !== ME())
      if (heir) heir.role = 'owner'
    }
    systemMessage(c, `${profile.nickname} покинул(а) группу`)
    c.members = c.members.filter((m) => m.device_id !== ME())
    c.left = true
    emit('chats-updated', null)
  },
  delete_chat: (a) => {
    chats.delete(a?.chatId as string)
    emit('chats-updated', null)
  },
  send_chat_text: (a) => {
    const c = getChat(a?.chatId)
    if (!chatView(c).can_post) throw 'Собеседник не подключён'
    const text = String(a?.text ?? '').trim()
    if (!text) return
    pushMessage(c, makeMessage(c, ME(), 'text', { body: text }))
    simulateReply(c)
  },
  send_chat_image: (a) => {
    const c = getChat(a?.chatId)
    if (!chatView(c).can_post) throw 'Собеседник не подключён'
    const dataUrl = a?.dataUrl as string
    const kind = /^data:image\//.test(dataUrl) ? 'image' : /^data:(video|audio)\//.test(dataUrl) ? 'media' : null
    if (!kind) throw 'Неподдерживаемый формат'
    pushMessage(c, makeMessage(c, ME(), kind, { image: dataUrl, body: String(a?.caption ?? '') }))
  },
  send_chat_files: (a) => {
    const c = getChat(a?.chatId)
    if (!chatView(c).can_post) throw 'Собеседник не подключён'
    for (const path of (a?.paths as string[]) ?? []) {
      const name = path.split(/[\\/]/).pop() ?? path
      const size = Math.round(Math.random() * 180_000_000) + 40_000
      const m = makeMessage(c, ME(), 'file', { file_name: name, file_size: size })
      pushMessage(c, m)
      for (const member of c.members) {
        const p = peerById(member.device_id)
        if (!p || p.status !== 'connected') continue
        const t = makeTransfer('outgoing', p, name, size)
        t.chat_id = c.id
        t.chat_msg_id = m.id
        transfers.set(t.id, t)
        setTimeout(() => {
          if (TERMINAL_STATUSES.includes(t.status)) return
          if (Math.random() < 0.8) {
            m.receipts = [...m.receipts.filter((r) => r.device_id !== p.device_id), { device_id: p.device_id, nickname: p.nickname, status: 'accepted', ts: now() }]
            startTransfer(t)
          } else {
            finish(t, 'rejected')
          }
          emit('chat-messages-updated', c.id)
          emit('transfers-updated', transferList())
        }, 1500 + Math.random() * 2500)
      }
    }
    emit('transfers-updated', transferList())
  },
  respond_chat_file: (a) => {
    const c = getChat(a?.chatId)
    const m = c.messages.find((x) => x.id === a?.msgId)
    if (!m) throw 'Сообщение не найдено'
    const pending = [...transfers.values()].find((t) => t.chat_msg_id === m.id && t.direction === 'incoming' && t.status === 'pending')
    if (pending) {
      if (a?.accept) startTransfer(pending)
      else {
        finish(pending, 'rejected')
        m.file_state = 'rejected'
      }
    } else if (a?.accept) {
      chatHandlers.request_chat_file(a)
      return
    } else {
      m.file_state = 'rejected'
    }
    emit('chat-messages-updated', c.id)
    emit('transfers-updated', transferList())
  },
  request_chat_file: (a) => {
    const c = getChat(a?.chatId)
    const m = c.messages.find((x) => x.id === a?.msgId)
    if (!m) throw 'Сообщение не найдено'
    const author = peerById(m.author_id)
    if (!author || author.status !== 'connected') throw 'Автор файла сейчас не в сети — попробуйте позже'
    m.file_state = 'requested'
    emit('chat-messages-updated', c.id)
    setTimeout(() => {
      const t = makeTransfer('incoming', author, m.file_name ?? 'file', m.file_size ?? 0)
      t.chat_id = c.id
      t.chat_msg_id = m.id
      transfers.set(t.id, t)
      startTransfer(t)
    }, 900)
  },
  mark_chat_read: (a) => {
    getChat(a?.chatId).unread = 0
    emit('chats-updated', null)
  },
  set_chat_muted: (a) => {
    getChat(a?.chatId).muted = Boolean(a?.muted)
    emit('chats-updated', null)
  },
  set_active_chat: (a) => {
    activeChat = (a?.chatId as string) ?? null
    const c = activeChat ? chats.get(activeChat) : undefined
    if (c && c.unread) {
      c.unread = 0
      emit('chats-updated', null)
    }
  },
  get_notifications: () => ({ items: notifications, unread: notifications.filter((n) => !n.read).length }),
  mark_notifications_read: (a) => {
    const ids = a?.ids as string[] | null
    notifications = notifications.map((n) => (!ids || ids.includes(n.id) ? { ...n, read: true } : n))
  },
  test_notification: async () => {
    if (typeof Notification === 'undefined') throw 'Браузер не поддерживает системные уведомления'
    const perm = Notification.permission === 'default' ? await Notification.requestPermission() : Notification.permission
    if (perm !== 'granted') throw 'Системные уведомления запрещены в браузере (в приложении Tauri они работают через ОС)'
    new Notification('LAN Share', { body: 'Системные уведомления работают' })
  },
  clear_notifications: () => {
    notifications = []
  },
}

type Args = Record<string, unknown> | undefined

const handlers: Record<string, (args: Args) => unknown> = {
  get_local_info: (): LocalInfo => ({
    device_id: profile.device_id,
    hostname: profile.device_name,
    os: profile.os,
    ips: ['192.168.1.15'],
    tcp_port: settings.tcp_port,
    discovery_port: settings.discovery_port,
    app_version: '0.1.0',
    db_path: 'C:\\Users\\Алексей\\AppData\\Roaming\\com.lanshare.desktop\\lanshare.db',
  }),
  get_profile: () => profile,
  update_profile: (a) => {
    profile = { ...profile, ...(a?.profile as Profile) }
    return profile
  },
  get_settings: () => settings,
  update_settings: (a) => {
    settings = { ...settings, ...(a?.settings as Settings) }
    return settings
  },
  get_default_download_dir: () => 'C:\\Users\\Алексей\\Downloads',
  get_peers: () => peers,
  connect_peer: async (a) => {
    const p = peers.find((x) => x.device_id === a?.deviceId)
    if (!p) throw 'Устройство не найдено в сети'
    if (p.status === 'offline') throw `Таймаут подключения к ${p.ip}:${p.port}`
    p.status = 'connecting'
    emit('peers-updated', peers)
    await new Promise((r) => setTimeout(r, 1500))
    p.status = 'connected'
    p.trusted = true
    emit('peers-updated', peers)
  },
  disconnect_peer: (a) => {
    const p = peers.find((x) => x.device_id === a?.deviceId)
    if (p) p.status = 'online'
    emit('peers-updated', peers)
  },
  forget_peer: (a) => {
    const p = peers.find((x) => x.device_id === a?.deviceId)
    if (p) {
      p.trusted = false
      if (p.status === 'connected') p.status = 'online'
    }
    emit('peers-updated', peers)
  },
  get_connection_requests: () => requests,
  respond_connection: (a) => {
    const p = peers.find((x) => x.device_id === a?.deviceId)
    requests = requests.filter((r) => r.device_id !== a?.deviceId)
    if (p) {
      p.status = a?.accept ? 'connected' : 'online'
      if (a?.accept) p.trusted = true
    }
    emit('connection-requests', requests)
    emit('peers-updated', peers)
  },
  send_files: (a) => {
    const p = peers.find((x) => x.device_id === a?.deviceId)
    if (!p || p.status !== 'connected') throw 'Устройство не подключено'
    return (a?.paths as string[]).map((name) => {
      const t = makeTransfer('outgoing', p, name.split(/[\\/]/).pop() ?? name, Math.round(Math.random() * 400_000_000) + 50_000)
      transfers.set(t.id, t)
      setTimeout(() => startTransfer(t), 1200)
      return t.id
    })
  },
  respond_offer: (a) => {
    const t = transfers.get(a?.transferId as string)
    if (!t) throw 'Передача не найдена'
    if (a?.accept) startTransfer(t)
    else finish(t, 'rejected')
    emit('transfers-updated', transferList())
  },
  cancel_transfer: (a) => {
    const t = transfers.get(a?.transferId as string)
    if (t) finish(t, t.status === 'pending' ? 'rejected' : 'cancelled')
    emit('transfers-updated', transferList())
  },
  get_transfers: () => transferList(),
  clear_finished_transfers: () => {
    for (const [id, t] of transfers) if (TERMINAL_STATUSES.includes(t.status)) transfers.delete(id)
    emit('transfers-updated', transferList())
  },
  get_history: (a): HistoryPage => {
    const search = ((a?.search as string) ?? '').toLowerCase()
    const filtered = history.filter(
      (h) =>
        (!a?.direction || h.direction === a.direction) &&
        (!a?.status || h.status === a.status) &&
        (!search ||
          h.file_name.toLowerCase().includes(search) ||
          h.peer_nickname.toLowerCase().includes(search) ||
          h.peer_ip.includes(search)),
    )
    const offset = (a?.offset as number) ?? 0
    const limit = (a?.limit as number) ?? 25
    const sumBy = (dir: string) =>
      history.filter((h) => h.direction === dir && h.status === 'completed').reduce((s, h) => s + h.size, 0)
    return {
      rows: filtered.slice(offset, offset + limit),
      total: filtered.length,
      total_sent_bytes: sumBy('outgoing'),
      total_received_bytes: sumBy('incoming'),
    }
  },
  delete_history: (a) => {
    history = history.filter((h) => h.id !== a?.id)
  },
  clear_history: () => {
    history = []
  },
  open_path: () => undefined,
}

export const mockBackend = {
  async invoke(cmd: string, args?: Args): Promise<unknown> {
    boot()
    const handler = handlers[cmd] ?? chatHandlers[cmd]
    if (!handler) throw `Неизвестная команда: ${cmd}`
    const result = await handler(args)
    return structuredClone(result)
  },
  on(event: string, handler: Handler): () => void {
    boot()
    const set = listeners.get(event) ?? new Set()
    const wrapped: Handler = (p) => handler(structuredClone(p))
    set.add(wrapped)
    listeners.set(event, set)
    return () => set.delete(wrapped)
  },
}
