'use client'

import { ArrowLeftRight, Bell, CheckCheck, Link2, MessageSquare, Radar, Trash2, X } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, useNotifications } from '@/hooks/use-lanshare'
import { api, listenEvent } from '@/lib/api'
import { formatRelative } from '@/lib/format'
import type { NotificationCategory, NotificationView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useNotify } from './notify'

const CATEGORY: Record<NotificationCategory, { label: string; icon: typeof Bell; tone: string }> = {
  devices: { label: 'Устройства', icon: Radar, tone: 'bg-primary/12 text-primary' },
  connections: { label: 'Подключения', icon: Link2, tone: 'bg-warning/12 text-warning' },
  transfers: { label: 'Передачи', icon: ArrowLeftRight, tone: 'bg-success/12 text-success' },
  messages: { label: 'Сообщения', icon: MessageSquare, tone: 'bg-accent text-accent-foreground' },
}

export type NavTarget = 'connections' | 'transfers' | 'chat'

const TARGET: Record<NotificationCategory, NavTarget> = {
  devices: 'connections',
  connections: 'connections',
  transfers: 'transfers',
  messages: 'chat',
}

/** Shows an in-app toast for every backend notification. */
export function useNotificationToasts() {
  const notify = useNotify()
  useEffect(() => {
    const unsub = listenEvent<NotificationView>('notification', (n) => {
      const kind = n.kind === 'failed' || n.kind === 'rejected' ? 'error' : n.category === 'transfers' && n.kind !== 'offer' ? 'success' : 'info'
      notify(kind, `${n.title}: ${n.body}`)
    })
    return () => {
      unsub.then((fn) => fn())
    }
  }, [notify])
}

export function NotificationsButton({ onNavigate }: { onNavigate: (t: NavTarget) => void }) {
  const { data } = useNotifications()
  const { mutate } = useSWRConfig()
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState<NotificationCategory | 'all'>('all')
  const panelRef = useRef<HTMLDivElement>(null)
  const unread = data?.unread ?? 0

  useEffect(() => {
    if (!open) return
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false)
    const onDown = (e: MouseEvent) => !panelRef.current?.contains(e.target as Node) && setOpen(false)
    document.addEventListener('keydown', onKey)
    document.addEventListener('mousedown', onDown)
    return () => {
      document.removeEventListener('keydown', onKey)
      document.removeEventListener('mousedown', onDown)
    }
  }, [open])

  const items = (data?.items ?? []).filter((n) => filter === 'all' || n.category === filter)
  const act = async (fn: () => Promise<unknown>) => {
    await fn()
    mutate(KEYS.notifications)
  }

  return (
    <div className="relative" ref={panelRef}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        className="ui-btn ui-btn-ghost relative size-8 px-0"
        aria-label={`Уведомления${unread ? `, непрочитанных: ${unread}` : ''}`}
        aria-expanded={open}
      >
        <Bell className="size-4" aria-hidden="true" />
        {unread > 0 && (
          <span className="absolute -top-0.5 -right-0.5 min-w-4 rounded-full bg-destructive px-1 text-center text-[10px] leading-4 font-semibold text-destructive-foreground">
            {unread > 99 ? '99+' : unread}
          </span>
        )}
      </button>

      {open && (
        <div
          role="dialog"
          aria-label="Уведомления"
          className="fixed inset-x-3 top-16 z-50 flex max-h-[70dvh] flex-col overflow-hidden rounded-xl border border-border bg-popover text-popover-foreground shadow-2xl animate-in fade-in slide-in-from-top-1 md:absolute md:inset-x-auto md:top-10 md:left-0 md:w-96"
        >
          <div className="flex items-center justify-between gap-2 border-b border-border px-3 py-2.5">
            <span className="font-semibold">Уведомления</span>
            <div className="flex gap-1">
              <button type="button" className="ui-btn ui-btn-ghost h-7 px-2 text-xs" onClick={() => act(() => api.markNotificationsRead())} disabled={!unread}>
                <CheckCheck className="size-3.5" aria-hidden="true" />
                Прочитать все
              </button>
              <button type="button" className="ui-btn ui-btn-ghost size-7 px-0" onClick={() => act(api.clearNotifications)} aria-label="Очистить уведомления">
                <Trash2 className="size-3.5" aria-hidden="true" />
              </button>
              <button type="button" className="ui-btn ui-btn-ghost size-7 px-0" onClick={() => setOpen(false)} aria-label="Закрыть">
                <X className="size-3.5" aria-hidden="true" />
              </button>
            </div>
          </div>
          <div className="flex flex-wrap gap-1.5 border-b border-border px-3 py-2.5">
            {(['all', ...Object.keys(CATEGORY)] as const).map((c) => (
              <button
                key={c}
                type="button"
                onClick={() => setFilter(c as NotificationCategory | 'all')}
                className={cn(
                  'shrink-0 rounded-full px-2.5 py-1 text-xs font-medium',
                  filter === c ? 'bg-primary text-primary-foreground' : 'bg-muted text-muted-foreground hover:text-foreground',
                )}
              >
                {c === 'all' ? 'Все' : CATEGORY[c as NotificationCategory].label}
              </button>
            ))}
          </div>
          <ul className="flex flex-1 flex-col overflow-y-auto">
            {items.length === 0 && <li className="px-4 py-10 text-center text-xs text-muted-foreground">Уведомлений нет</li>}
            {items.map((n) => {
              const c = CATEGORY[n.category] ?? CATEGORY.devices
              return (
                <li key={n.id}>
                  <button
                    type="button"
                    onClick={() => {
                      act(() => api.markNotificationsRead([n.id]))
                      onNavigate(TARGET[n.category] ?? 'connections')
                      setOpen(false)
                    }}
                    className={cn('flex w-full items-start gap-3 border-b border-border px-3 py-2.5 text-left hover:bg-muted/60', !n.read && 'bg-accent/40')}
                  >
                    <span className={cn('flex size-8 shrink-0 items-center justify-center rounded-full', c.tone)}>
                      <c.icon className="size-4" aria-hidden="true" />
                    </span>
                    <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                      <span className="flex min-w-0 items-center gap-2">
                        <span className="min-w-0 flex-1 truncate font-medium">{n.title}</span>
                        <span className="ml-auto shrink-0 text-[11px] text-muted-foreground">{formatRelative(n.created_at)}</span>
                      </span>
                      <span className="line-clamp-2 text-xs leading-relaxed text-muted-foreground">{n.body}</span>
                    </span>
                    {!n.read && <span className="mt-1.5 size-2 shrink-0 rounded-full bg-primary" aria-label="Не прочитано" />}
                  </button>
                </li>
              )
            })}
          </ul>
        </div>
      )}
    </div>
  )
}
