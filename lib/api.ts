import { mockBackend } from './mock-backend'
import type {
  ChatDetail,
  ChatView,
  MessageView,
  NotificationList,
  ConnectionRequestView,
  HistoryPage,
  HistoryQuery,
  LocalInfo,
  PeerView,
  Profile,
  Settings,
  TransferView,
  VaultReport,
} from './types'

export const isTauri = () => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri()) {
    const { invoke } = await import('@tauri-apps/api/core')
    return invoke<T>(cmd, args)
  }
  return (await mockBackend.invoke(cmd, args)) as T
}

export async function listenEvent<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
  if (isTauri()) {
    const { listen } = await import('@tauri-apps/api/event')
    return listen<T>(event, (e) => handler(e.payload))
  }
  return mockBackend.on(event, handler as (p: unknown) => void)
}

export function errorMessage(e: unknown): string {
  if (typeof e === 'string') return e
  if (e instanceof Error) return e.message
  return 'Неизвестная ошибка'
}

export const api = {
  vaultResume: (id: string) => call<void>('vault_resume', { id }),
  vaultRemove: (id: string) => call<void>('vault_remove', { id }),
  vaultAdd: (paths: string[]) => call<void>('vault_add', { paths }),
  vaultBackup: () => call<[string, string]>('vault_backup'),
  vaultRecover: (path: string, code: string) => call<number>('vault_recover', { path, code }),
  vaultReport: () => call<VaultReport>('vault_report'),
  vaultExport: (id: string) => call<string>('vault_export', { id }),
  clearReplicas: () => call<void>('clear_replicas'),
  getLocalInfo: () => call<LocalInfo>('get_local_info'),
  getProfile: () => call<Profile>('get_profile'),
  updateProfile: (profile: Profile) => call<Profile>('update_profile', { profile }),
  getSettings: () => call<Settings>('get_settings'),
  updateSettings: (settings: Settings) => call<Settings>('update_settings', { settings }),
  getDefaultDownloadDir: () => call<string>('get_default_download_dir'),
  getPeers: () => call<PeerView[]>('get_peers'),
  connectPeer: (deviceId: string) => call<void>('connect_peer', { deviceId }),
  disconnectPeer: (deviceId: string) => call<void>('disconnect_peer', { deviceId }),
  forgetPeer: (deviceId: string) => call<void>('forget_peer', { deviceId }),
  getConnectionRequests: () => call<ConnectionRequestView[]>('get_connection_requests'),
  respondConnection: (deviceId: string, accept: boolean, code = '') => call<void>('respond_connection', { deviceId, accept, code }),
  sendFiles: (deviceId: string, paths: string[]) => call<string[]>('send_files', { deviceId, paths }),
  respondOffer: (transferId: string, accept: boolean) => call<void>('respond_offer', { transferId, accept }),
  cancelTransfer: (transferId: string) => call<void>('cancel_transfer', { transferId }),
  getTransfers: () => call<TransferView[]>('get_transfers'),
  clearFinishedTransfers: () => call<void>('clear_finished_transfers'),
  getHistory: (q: HistoryQuery) => call<HistoryPage>('get_history', { ...q }),
  deleteHistory: (id: string) => call<void>('delete_history', { id }),
  clearHistory: () => call<void>('clear_history'),
  openPath: (path: string, reveal: boolean) => call<void>('open_path', { path, reveal }),

  getChats: () => call<ChatView[]>('get_chats'),
  getChatDetail: (chatId: string) => call<ChatDetail>('get_chat_detail', { chatId }),
  getChatMessages: (chatId: string, before?: number, limit = 200) =>
    call<MessageView[]>('get_chat_messages', { chatId, before: before ?? null, limit }),
  openDirectChat: (deviceId: string) => call<string>('open_direct_chat', { deviceId }),
  createGroup: (name: string, avatar: string | null, memberIds: string[]) =>
    call<string>('create_group', { name, avatar, memberIds }),
  updateGroup: (chatId: string, name: string, avatar: string | null) =>
    call<void>('update_group', { chatId, name, avatar }),
  addGroupMembers: (chatId: string, memberIds: string[]) => call<void>('add_group_members', { chatId, memberIds }),
  removeGroupMember: (chatId: string, deviceId: string) => call<void>('remove_group_member', { chatId, deviceId }),
  setMemberRole: (chatId: string, deviceId: string, role: string) =>
    call<void>('set_member_role', { chatId, deviceId, role }),
  leaveGroup: (chatId: string) => call<void>('leave_group', { chatId }),
  deleteChat: (chatId: string) => call<void>('delete_chat', { chatId }),
  sendChatText: (chatId: string, text: string) => call<void>('send_chat_text', { chatId, text }),
  sendChatImage: (chatId: string, dataUrl: string, caption?: string) =>
    call<void>('send_chat_image', { chatId, dataUrl, caption: caption ?? null }),
  sendChatFiles: (chatId: string, paths: string[]) => call<void>('send_chat_files', { chatId, paths }),
  respondChatFile: (chatId: string, msgId: string, accept: boolean) =>
    call<void>('respond_chat_file', { chatId, msgId, accept }),
  requestChatFile: (chatId: string, msgId: string) => call<void>('request_chat_file', { chatId, msgId }),
  markChatRead: (chatId: string) => call<void>('mark_chat_read', { chatId }),
  setChatMuted: (chatId: string, muted: boolean) => call<void>('set_chat_muted', { chatId, muted }),
  setActiveChat: (chatId: string | null) => call<void>('set_active_chat', { chatId }),

  getNotifications: () => call<NotificationList>('get_notifications', { limit: 100 }),
  markNotificationsRead: (ids?: string[]) => call<void>('mark_notifications_read', { ids: ids ?? null }),
  clearNotifications: () => call<void>('clear_notifications'),
  testNotification: () => call<void>('test_notification'),
}

/** Max raw size for media embedded into the chat log (~6 MB as base64 data URL). */
export const MAX_INLINE_MEDIA = Math.floor(4.5 * 1024 * 1024)

/** Formats that must be kept byte-for-byte (animation, vector, or already compact). */
const KEEP_AS_IS = new Set(['image/gif', 'image/webp', 'image/avif', 'image/svg+xml', 'image/apng'])

export function isInlineMedia(file: File) {
  return /^(image|video|audio)\//.test(file.type)
}

function readAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result))
    reader.onerror = () => reject(new Error('Не удалось прочитать файл'))
    reader.readAsDataURL(file)
  })
}

/**
 * Prepares any image (PNG, JPEG, GIF, WebP, AVIF, SVG, BMP...), short video or audio for the chat.
 * Static raster photos are downscaled; animated/vector formats, video and audio are kept intact.
 */
export async function resolveMediaFile(file: File): Promise<string> {
  if (!isInlineMedia(file)) throw new Error('Этот формат нельзя встроить в чат — отправьте его как файл')
  const keep = KEEP_AS_IS.has(file.type) || !file.type.startsWith('image/')
  if (keep || (file.size <= 1024 * 1024 && (file.type === 'image/png' || file.type === 'image/jpeg'))) {
    if (file.size > MAX_INLINE_MEDIA) {
      throw new Error(`Файл слишком большой для встраивания (${(file.size / 1048576).toFixed(1)} МБ, максимум 4.5 МБ). Отправьте его как файл.`)
    }
    return readAsDataUrl(file)
  }
  return resolveImageFile(file, 1920)
}

/** Opens a picker for images, GIF, video and audio to embed into the chat. */
export function pickMedia(): Promise<File | null> {
  return new Promise((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = 'image/*,video/*,audio/*,.gif,.webp,.avif,.svg,.apng'
    input.onchange = () => resolve(input.files?.[0] ?? null)
    input.click()
  })
}

/** Reads an image chosen by the user, downscaled (used for avatars). */
export function pickImage(maxSide = 1600): Promise<string | null> {
  return new Promise((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.accept = 'image/*'
    input.onchange = () => {
      const file = input.files?.[0]
      if (!file) return resolve(null)
      resolveImageFile(file, maxSide).then(resolve, () => resolve(null))
    }
    input.click()
  })
}

export function resolveImageFile(file: File, maxSide = 1600): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file)
    const img = new Image()
    img.crossOrigin = 'anonymous'
    img.onload = () => {
      const scale = Math.min(1, maxSide / Math.max(img.width, img.height))
      const canvas = document.createElement('canvas')
      canvas.width = Math.round(img.width * scale)
      canvas.height = Math.round(img.height * scale)
      canvas.getContext('2d')?.drawImage(img, 0, 0, canvas.width, canvas.height)
      URL.revokeObjectURL(url)
      resolve(canvas.toDataURL(file.type === 'image/png' ? 'image/png' : 'image/jpeg', 0.85))
    }
    img.onerror = () => {
      URL.revokeObjectURL(url)
      reject(new Error('Не удалось прочитать изображение'))
    }
    img.src = url
  })
}

/** Native multi-file picker in Tauri; a plain file input in the browser demo. */
export async function pickFiles(): Promise<string[]> {
  if (isTauri()) {
    const { open } = await import('@tauri-apps/plugin-dialog')
    const result = await open({ multiple: true, directory: false, title: 'Выберите файлы для отправки' })
    if (!result) return []
    return Array.isArray(result) ? result : [result]
  }
  return new Promise((resolve) => {
    const input = document.createElement('input')
    input.type = 'file'
    input.multiple = true
    input.onchange = () => resolve(Array.from(input.files ?? []).map((f) => f.name))
    input.click()
  })
}

export async function pickDirectory(current: string): Promise<string | null> {
  if (!isTauri()) return null
  const { open } = await import('@tauri-apps/plugin-dialog')
  const result = await open({ directory: true, multiple: false, defaultPath: current || undefined })
  return typeof result === 'string' ? result : null
}

/** Subscribes to OS file drag & drop over the window (Tauri only). */
export async function onFileDrop(handlers: {
  onHover: (hovering: boolean) => void
  onDrop: (paths: string[]) => void
}): Promise<() => void> {
  if (!isTauri()) return () => {}
  const { getCurrentWebview } = await import('@tauri-apps/api/webview')
  return getCurrentWebview().onDragDropEvent((event) => {
    const p = event.payload
    if (p.type === 'enter' || p.type === 'over') handlers.onHover(true)
    else if (p.type === 'leave') handlers.onHover(false)
    else if (p.type === 'drop') {
      handlers.onHover(false)
      handlers.onDrop(p.paths)
    }
  })
}
