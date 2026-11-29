'use client'

import { BellOff, FileText, ImageIcon, MessageSquarePlus, MessagesSquare, Search, Users } from 'lucide-react'
import { useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, useChats, usePeers } from '@/hooks/use-lanshare'
import { api, errorMessage } from '@/lib/api'
import type { ChatView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { ChatConversation } from './chat-conversation'
import { CreateGroupDialog } from './group-dialogs'
import { useNotify } from './notify'
import { Avatar, EmptyState } from './primitives'

function shortTime(ts: number) {
  const d = new Date(ts)
  return d.toDateString() === new Date().toDateString()
    ? d.toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleDateString('ru-RU', { day: '2-digit', month: '2-digit' })
}

function ChatRow({ chat, selected, onSelect }: { chat: ChatView; selected: boolean; onSelect: () => void }) {
  const last = chat.last_message
  const KindIcon = last?.kind === 'image' ? ImageIcon : last?.kind === 'file' ? FileText : null
  const online = chat.kind === 'direct' ? chat.peer_status === 'connected' : chat.online_count > 1
  return (
    <li>
      <button
        type="button"
        onClick={onSelect}
        aria-current={selected ? 'true' : undefined}
        className={cn(
          'flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left transition-colors',
          selected ? 'bg-accent text-accent-foreground' : 'hover:bg-muted',
        )}
      >
        <span className="relative">
          <Avatar src={chat.avatar} name={chat.name} size={44} />
          {chat.kind === 'direct' && (
            <span
              className={cn('absolute -right-0.5 -bottom-0.5 size-3 rounded-full ring-2 ring-card', online ? 'bg-success' : 'bg-muted-foreground/40')}
              aria-hidden="true"
            />
          )}
        </span>
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="flex items-center gap-1.5">
            {chat.kind === 'group' && <Users className="size-3.5 shrink-0 text-muted-foreground" aria-label="Группа" />}
            <span className="truncate font-semibold">{chat.name}</span>
            {chat.muted && <BellOff className="size-3 shrink-0 text-muted-foreground" aria-label="Без звука" />}
            {last && <span className="ml-auto shrink-0 font-mono text-[11px] text-muted-foreground tabular-nums">{shortTime(last.created_at)}</span>}
          </span>
          <span className="flex items-center gap-1.5">
            <span className="flex min-w-0 flex-1 items-center gap-1 truncate text-xs text-muted-foreground">
              {last && (last.mine || chat.kind === 'group') && last.kind !== 'system' && (
                <span className="shrink-0 font-medium text-foreground/80">{last.mine ? 'Вы:' : `${last.author_nickname}:`}</span>
              )}
              {KindIcon && <KindIcon className="size-3 shrink-0" aria-hidden="true" />}
              <span className="truncate">{last?.text ?? 'Нет сообщений'}</span>
            </span>
            {chat.unread > 0 && (
              <span className={cn('min-w-5 rounded-full px-1.5 text-center text-[11px] leading-5 font-semibold', chat.muted ? 'bg-muted-foreground/30 text-foreground' : 'bg-primary text-primary-foreground')}>
                {chat.unread}
              </span>
            )}
          </span>
        </span>
      </button>
    </li>
  )
}

export function ChatTab() {
  const { data: chats } = useChats()
  const { data: peers } = usePeers()
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [query, setQuery] = useState('')
  const [creating, setCreating] = useState(false)

  const all = chats ?? []
  const filtered = all.filter((c) => c.name.toLowerCase().includes(query.trim().toLowerCase()))
  const selected = all.find((c) => c.id === selectedId) ?? null
  const withoutChat = (peers ?? []).filter(
    (p) => p.status === 'connected' && !all.some((c) => c.kind === 'direct' && c.peer_id === p.device_id),
  )

  async function openDirect(deviceId: string) {
    try {
      const id = await api.openDirectChat(deviceId)
      await mutate(KEYS.chats)
      setSelectedId(id)
    } catch (err) {
      notify('error', errorMessage(err))
    }
  }

  return (
    <div className="flex h-[calc(100dvh-14rem)] min-h-[360px] overflow-hidden rounded-xl border border-border bg-card shadow-xs sm:h-[calc(100dvh-9.5rem)] sm:min-h-[480px]">
      <aside className={cn('flex w-full flex-col border-border lg:w-80 lg:shrink-0 lg:border-r', selected && 'hidden lg:flex')}>
        <div className="flex flex-col gap-2 border-b border-border p-3">
          <div className="flex gap-2">
            <label className="relative flex-1">
              <span className="sr-only">Поиск чатов</span>
              <Search className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
              <input className="ui-input w-full pl-8" placeholder="Поиск" value={query} onChange={(e) => setQuery(e.target.value)} />
            </label>
            <button type="button" className="ui-btn ui-btn-primary" onClick={() => setCreating(true)} title="Новая группа">
              <MessageSquarePlus className="size-4" aria-hidden="true" />
              <span className="sr-only sm:not-sr-only">Группа</span>
            </button>
          </div>
          {withoutChat.length > 0 && (
            <div className="flex flex-col gap-1.5">
              <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">Начать чат</span>
              <div className="flex gap-2 overflow-x-auto pb-1">
                {withoutChat.map((p) => (
                  <button
                    key={p.device_id}
                    type="button"
                    onClick={() => openDirect(p.device_id)}
                    className="flex w-16 shrink-0 flex-col items-center gap-1 rounded-lg p-1 text-xs hover:bg-muted"
                  >
                    <Avatar src={p.avatar} name={p.nickname} size={40} />
                    <span className="w-full truncate text-center">{p.nickname}</span>
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
        <ul className="flex flex-1 flex-col gap-0.5 overflow-y-auto p-2">
          {filtered.map((c) => (
            <ChatRow key={c.id} chat={c} selected={c.id === selectedId} onSelect={() => setSelectedId(c.id)} />
          ))}
          {chats && filtered.length === 0 && (
            <EmptyState icon={MessagesSquare} title={query ? 'Ничего не найдено' : 'Чатов пока нет'}>
              {query ? 'Попробуйте другой запрос.' : 'Подключитесь к устройству и начните переписку или создайте группу.'}
            </EmptyState>
          )}
        </ul>
      </aside>

      {selected ? (
        <ChatConversation key={selected.id} chat={selected} onBack={() => setSelectedId(null)} onClosed={() => setSelectedId(null)} />
      ) : (
        <div className="hidden flex-1 items-center justify-center lg:flex">
          <EmptyState icon={MessagesSquare} title="Выберите чат">
            Сообщения не хранятся на сервере: каждое устройство держит свою копию, а при подключении копии синхронизируются между участниками.
          </EmptyState>
        </div>
      )}

      {creating && (
        <CreateGroupDialog
          onClose={() => setCreating(false)}
          onCreated={(id) => {
            setCreating(false)
            setSelectedId(id)
          }}
        />
      )}
    </div>
  )
}
