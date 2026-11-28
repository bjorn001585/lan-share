'use client'

import { useEffect, useSyncExternalStore } from 'react'
import useSWR, { useSWRConfig } from 'swr'
import { api, isTauri, listenEvent } from '@/lib/api'

const noopSubscribe = () => () => {}

/** Hydration-safe: the server and the first client render both report `false`. */
export function useIsTauri() {
  return useSyncExternalStore(noopSubscribe, isTauri, () => false)
}
import type { ConnectionRequestView, HistoryQuery, PeerView, TransferView } from '@/lib/types'

export const KEYS = {
  local: 'local-info',
  profile: 'profile',
  settings: 'settings',
  peers: 'peers',
  transfers: 'transfers',
  requests: 'connection-requests',
  chats: 'chats',
  notifications: 'notifications',
} as const

export const chatKey = (id: string) => ['chat-detail', id] as const
export const messagesKey = (id: string) => ['chat-messages', id] as const

export const useChats = () => useSWR(KEYS.chats, api.getChats)
export const useChatDetail = (id: string | null) => useSWR(id ? chatKey(id) : null, () => api.getChatDetail(id!))
export const useChatMessages = (id: string | null) =>
  useSWR(id ? messagesKey(id) : null, () => api.getChatMessages(id!))
export const useNotifications = () => useSWR(KEYS.notifications, api.getNotifications)

export const useLocalInfo = () => useSWR(KEYS.local, api.getLocalInfo, { refreshInterval: 10000 })
export const useProfile = () => useSWR(KEYS.profile, api.getProfile)
export const useSettings = () => useSWR(KEYS.settings, api.getSettings)
export const usePeers = () => useSWR(KEYS.peers, api.getPeers, { refreshInterval: 4000 })
export const useTransfers = () => useSWR(KEYS.transfers, api.getTransfers)
export const useConnectionRequests = () => useSWR(KEYS.requests, api.getConnectionRequests)

export const useHistory = (q: HistoryQuery) =>
  useSWR(['history', q.direction, q.status, q.search, q.limit, q.offset], () => api.getHistory(q), {
    keepPreviousData: true,
  })

/** Pushes backend events straight into the SWR cache. */
export function useLiveSync() {
  const { mutate } = useSWRConfig()
  useEffect(() => {
    const unsubs: Promise<() => void>[] = [
      listenEvent<PeerView[]>('peers-updated', (p) => mutate(KEYS.peers, p, { revalidate: false })),
      listenEvent<TransferView[]>('transfers-updated', (t) => mutate(KEYS.transfers, t, { revalidate: false })),
      listenEvent<ConnectionRequestView[]>('connection-requests', (r) =>
        mutate(KEYS.requests, r, { revalidate: false }),
      ),
      listenEvent('history-updated', () => mutate((key) => Array.isArray(key) && key[0] === 'history')),
      listenEvent('transfer-offer', () => mutate(KEYS.transfers)),
      listenEvent('chats-updated', () => {
        mutate(KEYS.chats)
        mutate((key) => Array.isArray(key) && key[0] === 'chat-detail')
      }),
      listenEvent<string>('chat-messages-updated', (chatId) => {
        mutate(messagesKey(chatId))
        mutate(chatKey(chatId))
        mutate(KEYS.chats)
      }),
      listenEvent('notification', () => mutate(KEYS.notifications)),
    ]
    return () => {
      unsubs.forEach((u) => u.then((fn) => fn()))
    }
  }, [mutate])
}
