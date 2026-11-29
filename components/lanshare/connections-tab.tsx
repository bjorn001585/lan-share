'use client'

import { Link2, Radar, Send, Trash2, Unlink } from 'lucide-react'
import { useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, usePeers } from '@/hooks/use-lanshare'
import { api, errorMessage, pickFiles } from '@/lib/api'
import { formatRelative } from '@/lib/format'
import type { PeerView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useNotify } from './notify'
import { Avatar, EmptyState, OsLabel, PeerStatusBadge, SegmentedControl } from './primitives'

type Filter = 'all' | 'online' | 'connected'

export function ConnectionsTab() {
  const { data: peers, isLoading } = usePeers()
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const [busyId, setBusyId] = useState<string | null>(null)
  const [filter, setFilter] = useState<Filter>('all')

  async function run(id: string, action: () => Promise<unknown>, success?: string) {
    setBusyId(id)
    try {
      await action()
      if (success) notify('success', success)
    } catch (e) {
      notify('error', errorMessage(e))
    } finally {
      setBusyId(null)
      mutate(KEYS.peers)
      mutate(KEYS.transfers)
    }
  }

  async function sendTo(peer: PeerView) {
    const paths = await pickFiles()
    if (paths.length === 0) return
    run(peer.device_id, () => api.sendFiles(peer.device_id, paths), `Отправлено предложений: ${paths.length} → ${peer.nickname}`)
  }

  const all = peers ?? []
  const list = all.filter((p) =>
    filter === 'all' ? true : filter === 'connected' ? p.status === 'connected' : p.status !== 'offline',
  )
  const onlineCount = all.filter((p) => p.status !== 'offline').length
  const connectedCount = all.filter((p) => p.status === 'connected').length

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SegmentedControl
          label="Фильтр устройств"
          value={filter}
          onChange={setFilter}
          options={[
            { value: 'all', label: `Все · ${all.length}` },
            { value: 'online', label: `В сети · ${onlineCount}` },
            { value: 'connected', label: `Подключённые · ${connectedCount}` },
          ]}
        />
        <span className="flex items-center gap-2 text-xs text-muted-foreground">
          <span className="relative flex size-2">
            <span className="absolute inline-flex size-full animate-ping rounded-full bg-success opacity-60" />
            <span className="relative inline-flex size-2 rounded-full bg-success" />
          </span>
          Поиск устройств через UDP broadcast
        </span>
      </div>

      {isLoading ? (
        <div className="ui-fieldset">
          <EmptyState icon={Radar} title="Ищем устройства…" />
        </div>
      ) : list.length === 0 ? (
        <div className="ui-fieldset">
          <EmptyState icon={Radar} title="Устройства не найдены">
            Убедитесь, что LAN Share запущен на других компьютерах в этой же сети, а брандмауэр разрешает UDP и TCP.
          </EmptyState>
        </div>
      ) : (
        <ul className="grid gap-3 lg:grid-cols-2 xl:grid-cols-3">
          {list.map((p) => (
            <PeerCard
              key={p.device_id}
              peer={p}
              busy={busyId === p.device_id}
              onSend={() => sendTo(p)}
              onConnect={() => run(p.device_id, () => api.connectPeer(p.device_id), `Запрос отправлен: ${p.nickname}`)}
              onDisconnect={() => run(p.device_id, () => api.disconnectPeer(p.device_id), 'Отключено')}
              onForget={() => run(p.device_id, () => api.forgetPeer(p.device_id))}
            />
          ))}
        </ul>
      )}
    </div>
  )
}

function PeerCard({
  peer: p,
  busy,
  onSend,
  onConnect,
  onDisconnect,
  onForget,
}: {
  peer: PeerView
  busy: boolean
  onSend: () => void
  onConnect: () => void
  onDisconnect: () => void
  onForget: () => void
}) {
  const offline = p.status === 'offline'
  return (
    <li
      className={cn(
        'flex flex-col gap-4 rounded-xl border border-border bg-card p-4 shadow-xs transition-shadow hover:shadow-md',
        offline && 'opacity-70',
      )}
    >
      <div className="flex items-start gap-3">
        <div className="relative">
          <Avatar src={p.avatar} name={p.nickname} size={44} />
          <span
            aria-hidden="true"
            className={cn(
              'absolute -right-0.5 -bottom-0.5 size-3 rounded-full ring-2 ring-card',
              p.status === 'connected' ? 'bg-success' : offline ? 'bg-muted-foreground/50' : 'bg-primary',
            )}
          />
        </div>
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="truncate font-semibold">{p.nickname}</span>
          <span className="truncate text-xs text-muted-foreground">{p.device_name}</span>
          {p.status_message && <span className="mt-1 truncate text-xs text-muted-foreground italic">{p.status_message}</span>}
        </div>
        <PeerStatusBadge status={p.status} />
      </div>

      <dl className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] gap-x-3 gap-y-2 rounded-lg bg-muted/60 p-3 text-xs">
        <div className="flex min-w-0 flex-col gap-0.5">
          <dt className="text-muted-foreground">IP-адрес</dt>
          <dd className="break-all font-mono">
            {p.ip}:{p.port}
          </dd>
        </div>
        <div className="flex min-w-0 flex-col gap-0.5">
          <dt className="text-muted-foreground">ОС</dt>
          <dd>
            <OsLabel os={p.os} />
          </dd>
        </div>
        <div className="col-span-2 flex flex-col gap-0.5">
          <dt className="text-muted-foreground">Активность</dt>
          <dd>{formatRelative(p.last_seen)}</dd>
        </div>
      </dl>

      <div className="mt-auto flex gap-2">
        {p.status === 'connected' ? (
          <>
            <button type="button" className="ui-btn ui-btn-primary flex-1" disabled={busy} onClick={onSend}>
              <Send className="size-4" aria-hidden="true" />
              Отправить файлы
            </button>
            <button type="button" className="ui-btn" disabled={busy} onClick={onDisconnect} aria-label={`Отключиться от ${p.nickname}`}>
              <Unlink className="size-4" aria-hidden="true" />
            </button>
          </>
        ) : (
          <button
            type="button"
            className="ui-btn flex-1"
            disabled={busy || offline || p.status === 'pending' || p.status === 'connecting'}
            onClick={onConnect}
          >
            <Link2 className="size-4" aria-hidden="true" />
            {p.status === 'pending' ? 'Ждём ответа…' : 'Подключиться'}
          </button>
        )}
        {offline && (
          <button type="button" className="ui-btn ui-btn-danger" aria-label={`Забыть ${p.nickname}`} disabled={busy} onClick={onForget}>
            <Trash2 className="size-4" aria-hidden="true" />
          </button>
        )}
      </div>
    </li>
  )
}
