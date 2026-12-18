'use client'

import { VaultProgress, VaultTab } from './vault-tab'
import { HardDrive, ArrowDownToLine, ArrowLeftRight, ArrowUpFromLine, History, MessagesSquare, Moon, Network, Settings as SettingsIcon, Share2, Sun } from 'lucide-react'
import { useEffect, useEffectEvent, useState } from 'react'
import { AnimatePresence, motion, useReducedMotion } from 'framer-motion'
import { useSWRConfig } from 'swr'
import { ChatTab } from './chat-tab'
import { NotificationsButton, useNotificationToasts } from './notifications-panel'
import {
  KEYS,
  useChats,
  useConnectionRequests,
  useIsTauri,
  useLiveSync,
  useLocalInfo,
  usePeers,
  useProfile,
  useSettings,
  useTransfers,
} from '@/hooks/use-lanshare'
import { api, errorMessage, onFileDrop } from '@/lib/api'
import { formatSpeed } from '@/lib/format'
import { TERMINAL_STATUSES } from '@/lib/types'
import { cn } from '@/lib/utils'
import { ConnectionsTab } from './connections-tab'
import { HistoryTab } from './history-tab'
import { IncomingPrompts } from './incoming-prompts'
import { useNotify } from './notify'
import { Avatar } from './primitives'
import { SettingsTab } from './settings-tab'
import { TransfersTab } from './transfers-tab'

type Tab = 'vault' | 'connections' | 'chat' | 'transfers' | 'history' | 'settings'

const TABS: { id: Tab; label: string; description: string; icon: typeof Network }[] = [
  { id: 'connections', label: 'Подключения', description: 'Устройства в локальной сети и их статус', icon: Network },
  { id: 'chat', label: 'Чаты', description: 'Личные чаты и группы — без сервера, синхронизация между устройствами', icon: MessagesSquare },
  { id: 'transfers', label: 'Передачи', description: 'Текущие отправки и получения файлов', icon: ArrowLeftRight },
  { id: 'vault', label: 'Хранилище', description: 'Зашифрованные файлы и доступность копий в локальной сети', icon: HardDrive },
  { id: 'history', label: 'История', description: 'Все полученные и отправленные файлы', icon: History },
  { id: 'settings', label: 'Настройки', description: 'Профиль устройства и параметры приложения', icon: SettingsIcon },
]

function useApplyTheme() {
  const { data: settings } = useSettings()
  const theme = settings?.theme ?? 'system'
  useEffect(() => {
    const media = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = () => {
      const dark = theme === 'dark' || (theme === 'system' && media.matches)
      document.documentElement.classList.toggle('dark', dark)
    }
    apply()
    media.addEventListener('change', apply)
    return () => media.removeEventListener('change', apply)
  }, [theme])
}

export function AppShell() {
  useLiveSync()
  useApplyTheme()
  useNotificationToasts()
  const { data: chats } = useChats()
  const unreadChats = (chats ?? []).reduce((s, c) => s + (c.muted ? 0 : c.unread), 0)
  const prefersReducedMotion = useReducedMotion()
  const desktop = useIsTauri()
  const [tab, setTab] = useState<Tab>('connections')
  const [dragging, setDragging] = useState(false)
  const { data: profile } = useProfile()
  const { data: settings } = useSettings()
  const { data: info } = useLocalInfo()
  const { data: peers } = usePeers()
  const { data: transfers } = useTransfers()
  const { data: requests } = useConnectionRequests()
  const { mutate } = useSWRConfig()
  const notify = useNotify()

  const connected = (peers ?? []).filter((p) => p.status === 'connected')
  const active = (transfers ?? []).filter((t) => !TERMINAL_STATUSES.includes(t.status))
  const up = active.filter((t) => t.direction === 'outgoing' && t.status === 'active').reduce((s, t) => s + t.speed, 0)
  const down = active.filter((t) => t.direction === 'incoming' && t.status === 'active').reduce((s, t) => s + t.speed, 0)

  const handleDrop = useEffectEvent(async (paths: string[]) => {
    if (connected.length !== 1) {
      notify(
        'info',
        connected.length === 0
          ? 'Нет подключённых устройств'
          : 'Перетаскивание работает, когда подключено одно устройство. Используйте кнопку «Отправить файлы».',
      )
      return
    }
    try {
      await api.sendFiles(connected[0].device_id, paths)
      notify('success', `Отправлено предложений: ${paths.length} → ${connected[0].nickname}`)
      mutate(KEYS.transfers)
      setTab('transfers')
    } catch (e) {
      notify('error', errorMessage(e))
    }
  })

  // Subscribe exactly once. onFileDrop resolves asynchronously, so a cleanup that runs
  // before it resolves must still detach the listener once it arrives.
  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    let lastDrop = { key: '', at: 0 }
    onFileDrop({
      onHover: setDragging,
      onDrop: (paths) => {
        const key = paths.join('\n')
        const now = Date.now()
        // Some platforms emit the same OS drop twice in quick succession.
        if (key === lastDrop.key && now - lastDrop.at < 1000) return
        lastDrop = { key, at: now }
        handleDrop(paths)
      },
    }).then((fn) => {
      if (disposed) fn()
      else unlisten = fn
    })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [])

  async function toggleTheme() {
    if (!settings) return
    const isDark = document.documentElement.classList.contains('dark')
    const next = { ...settings, theme: isDark ? ('light' as const) : ('dark' as const) }
    await mutate(KEYS.settings, api.updateSettings(next), { optimisticData: next, revalidate: false })
  }

  const badge = (t: Tab) =>
    t === 'connections' ? (requests?.length ?? 0) : t === 'transfers' ? active.length : t === 'chat' ? unreadChats : 0
  const current = TABS.find((t) => t.id === tab)!

 return (
    <div className="flex min-h-dvh flex-col font-sans text-sm text-foreground md:flex-row">
      <aside className="relative z-20 flex shrink-0 flex-col gap-4 border-b border-border bg-sidebar p-3 md:sticky md:top-0 md:h-dvh md:w-64 md:border-r md:border-b-0 md:p-4">
        <div className="flex items-center gap-2.5 px-1">
          <span className="flex size-8 items-center justify-center rounded-lg bg-primary text-primary-foreground">
            <Share2 className="size-4" aria-hidden="true" />
          </span>
          <div className="flex min-w-0 flex-col leading-tight">
            <span className="font-semibold">LAN Share</span>
            <span className="truncate text-xs whitespace-nowrap text-muted-foreground">{desktop ? 'Защищённая сеть' : 'Демо в браузере'}</span>
          </div>
          <div className="ml-auto">
            <NotificationsButton onNavigate={setTab} />
          </div>
          <button
            type="button"
            onClick={toggleTheme}
            className="ui-btn ui-btn-ghost size-8 px-0"
            aria-label="Переключить тему"
          >
            <Sun className="hidden size-4 dark:block" aria-hidden="true" />
            <Moon className="size-4 dark:hidden" aria-hidden="true" />
          </button>
        </div>

        <nav aria-label="Разделы" className="flex gap-1 overflow-x-auto md:flex-col">
          {TABS.map(({ id, label, icon: Icon }) => {
            const n = badge(id)
            const selected = tab === id
            return (
              <button
                key={id}
                type="button"
                onClick={() => setTab(id)}
                aria-current={selected ? 'page' : undefined}
                className={cn(
                  'flex shrink-0 items-center gap-2.5 rounded-lg px-3 py-2 text-left font-medium transition-colors',
                  selected ? 'bg-accent text-accent-foreground' : 'text-muted-foreground hover:bg-muted hover:text-foreground',
                )}
              >
                <Icon className="size-4" aria-hidden="true" />
                {label}
                {n > 0 && (
                  <span className="ml-auto min-w-5 rounded-full bg-primary px-1.5 text-center text-xs leading-5 text-primary-foreground">
                    {n}
                  </span>
                )}
              </button>
            )
          })}
        </nav>

        <div className="mt-auto hidden flex-col gap-3 md:flex">
          <div className="flex flex-col gap-2 rounded-lg bg-muted/60 p-3 text-xs">
            <div className="flex justify-between gap-2">
              <span className="text-muted-foreground">IP</span>
              <span className="truncate font-mono">{info?.ips.join(', ') || '—'}</span>
            </div>
            <div className="flex justify-between gap-2">
              <span className="text-muted-foreground">Порты</span>
              <span className="font-mono">
                TCP {info?.tcp_port ?? '—'} · UDP {info?.discovery_port ?? '—'}
              </span>
            </div>
            <div className="flex justify-between gap-2 border-t border-border pt-2 font-mono tabular-nums">
              <span className="flex items-center gap-1">
                <ArrowUpFromLine className="size-3 text-primary" aria-label="Отправка" />
                {formatSpeed(up)}
              </span>
              <span className="flex items-center gap-1">
                <ArrowDownToLine className="size-3 text-success" aria-label="Приём" />
                {formatSpeed(down)}
              </span>
            </div>
          </div>

          {profile && (
            <button
              type="button"
              onClick={() => setTab('settings')}
              className="flex items-center gap-3 rounded-lg p-2 text-left transition-colors hover:bg-muted"
            >
              <Avatar src={profile.avatar} name={profile.nickname} size={36} />
              <div className="flex min-w-0 flex-col leading-tight">
                <span className="truncate font-semibold">{profile.nickname}</span>
                <span className="truncate text-xs text-muted-foreground">{profile.device_name}</span>
              </div>
            </button>
          )}
        </div>
      </aside>

      <main className="flex min-w-0 flex-1 flex-col gap-5 p-3 md:p-5">
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={tab}
            initial={prefersReducedMotion ? false : { opacity: 0, y: 10, scale: 0.995 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={prefersReducedMotion ? { opacity: 1 } : { opacity: 0, y: -5, scale: 0.995 }}
            transition={{ duration: prefersReducedMotion ? 0 : 0.2, ease: [0.22, 1, 0.36, 1] }}
            className="flex flex-col gap-5"
          >
            <header className="flex flex-wrap items-end justify-between gap-2">
              <div className="flex flex-col gap-1">
                <h1 className="text-balance text-2xl font-semibold tracking-tight">{current.label}</h1>
                <p className="text-muted-foreground">{current.description}</p>
              </div>
              <span className="text-xs text-muted-foreground">
                В сети: {peers?.filter((p) => p.status !== 'offline').length ?? 0} · подключено: {connected.length}
              </span>
            </header>
            <div className="w-full">
              {tab === 'connections' && <ConnectionsTab />}
              {tab === 'chat' && <ChatTab />}
              {tab === 'transfers' && <TransfersTab />}
              {tab === 'history' && <HistoryTab />}
              {tab === 'vault' && <VaultTab />}
              {tab === 'settings' && <SettingsTab />}
            </div>
          </motion.div>
        </AnimatePresence>
      </main>

      {dragging && (
        <div className="pointer-events-none fixed inset-3 z-30 flex items-center justify-center rounded-2xl border-2 border-dashed border-primary bg-primary/10 text-lg font-semibold text-primary backdrop-blur-sm">
          Отпустите файлы, чтобы отправить
        </div>
      )}
      <VaultProgress />
      <IncomingPrompts />
    </div>
  )
}
