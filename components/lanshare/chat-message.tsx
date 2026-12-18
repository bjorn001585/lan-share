'use client'

import { Check, Download, FileText, FolderOpen, Loader2, X } from 'lucide-react'
import { formatBytes, formatDuration, formatSpeed, percent } from '@/lib/format'
import type { MessageView, TransferView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { Avatar, ProgressBar } from './primitives'

const time = (ts: number) => new Date(ts).toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' })

function mimeOf(src: string) {
  if (src.startsWith('data:')) return src.slice(5).split(/[;,]/)[0]
  const ext = src.split('.').pop()?.toLowerCase()
  if (ext === 'gif') return 'image/gif'
  if (ext === 'mp4' || ext === 'webm') return `video/${ext}`
  if (ext === 'mp3' || ext === 'ogg' || ext === 'wav') return `audio/${ext}`
  return 'image/*'
}

function extension(name: string | null) {
  const ext = name?.split('.').pop()
  return ext && ext !== name ? ext.slice(0, 4).toUpperCase() : 'FILE'
}

function receiptSummary(m: MessageView) {
  const count = (s: string[]) => m.receipts.filter((r) => s.includes(r.status)).length
  const parts = [
    [count(['downloaded']), 'получили'],
    [count(['accepted']), 'загружают'],
    [count(['rejected']), 'отказались'],
    [count(['failed']), 'ошибка'],
  ].filter(([n]) => (n as number) > 0)
  return parts.length ? parts.map(([n, l]) => `${l} ${n}`).join(' · ') : 'Ожидает решения получателей'
}

const INCOMING_STATE: Record<string, string> = {
  none: 'Доступен для загрузки',
  offered: 'Хочет поделиться файлом',
  requested: 'Поиск доступных копий…',
  accepted: 'Загрузка зашифрованных блоков…',
  rejected: 'Вы отказались',
  downloaded: 'Сохранён на этом устройстве',
  failed: 'Ошибка загрузки',
}

function FileCard({
  m,
  transfers,
  onRespond,
  onOpen,
}: {
  m: MessageView
  transfers: TransferView[]
  onRespond: (accept: boolean) => void
  onOpen: (reveal: boolean) => void
}) {
  const active = transfers.filter((t) => t.status === 'active' || t.status === 'accepted')
  const done = active.reduce((s, t) => s + t.transferred, 0)
  const total = active.reduce((s, t) => s + t.size, 0)
  const speed = active.reduce((s, t) => s + t.speed, 0)
  const eta = active.length ? Math.max(...active.map((t) => t.eta_ms ?? 0)) : null
  const canDecide = !m.mine && (m.file_state === 'none' || m.file_state === 'offered' || m.file_state === 'failed')

  return (
    <div className="flex w-72 max-w-full flex-col gap-2.5 rounded-lg border border-border bg-card p-3 text-card-foreground">
      <div className="flex items-center gap-3">
        <span className="flex size-10 shrink-0 items-center justify-center rounded-md bg-accent font-mono text-[10px] font-bold text-accent-foreground">
          {extension(m.file_name)}
        </span>
        <div className="flex min-w-0 flex-col">
          <span className="truncate font-medium" title={m.file_name ?? ''}>
            {m.file_name}
          </span>
          <span className="text-xs text-muted-foreground">{formatBytes(m.file_size ?? 0)}</span>
        </div>
      </div>

      {active.length > 0 && (
        <div className="flex flex-col gap-1">
          <ProgressBar value={percent(done, total)} className="h-1.5" />
          <div className="flex justify-between font-mono text-[11px] text-muted-foreground tabular-nums">
            <span>{percent(done, total).toFixed(0)}%</span>
            <span>{formatSpeed(speed)}</span>
            <span>осталось {formatDuration(eta)}</span>
          </div>
        </div>
      )}

      <p className="text-xs text-muted-foreground">
        {m.mine ? receiptSummary(m) : INCOMING_STATE[m.file_state] ?? m.file_state}
      </p>

      {canDecide && (
        <div className="flex gap-2">
          <button type="button" className="ui-btn ui-btn-success flex-1" onClick={() => onRespond(true)}>
            {m.file_state === 'offered' ? <Check className="size-3.5" aria-hidden="true" /> : <Download className="size-3.5" aria-hidden="true" />}
            {m.file_state === 'offered' ? 'Принять' : 'Скачать'}
          </button>
          <button type="button" className="ui-btn" onClick={() => onRespond(false)} aria-label="Отказаться от файла">
            <X className="size-3.5" aria-hidden="true" />
            Отказаться
          </button>
        </div>
      )}
      {m.file_state === 'requested' && (
        <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
          Ищем доступные блоки
        </span>
      )}
      {m.file_state === 'downloaded' && m.local_path && (
        <div className="flex gap-2">
          <button type="button" className="ui-btn flex-1" onClick={() => onOpen(false)}>
            <FileText className="size-3.5" aria-hidden="true" />
            Открыть
          </button>
          <button type="button" className="ui-btn" onClick={() => onOpen(true)}>
            <FolderOpen className="size-3.5" aria-hidden="true" />
            В папке
          </button>
        </div>
      )}
    </div>
  )
}

export function ChatMessage({
  m,
  showAuthor,
  isGroup,
  transfers,
  onRespondFile,
  onOpenFile,
  onOpenImage,
}: {
  m: MessageView
  showAuthor: boolean
  isGroup: boolean
  transfers: TransferView[]
  onRespondFile: (m: MessageView, accept: boolean) => void
  onOpenFile: (path: string, reveal: boolean) => void
  onOpenImage: (src: string) => void
}) {
  if (m.kind === 'system') {
    return (
      <div className="flex justify-center py-1">
        <span className="rounded-full bg-muted px-3 py-1 text-xs text-muted-foreground">{m.body}</span>
      </div>
    )
  }

  const showAvatar = !m.mine && showAuthor
  return (
    <div className={cn('flex items-end gap-2', m.mine ? 'justify-end' : 'justify-start', showAuthor && 'mt-2')}>
      {!m.mine && (
        <div className="w-8 shrink-0">
          {showAvatar && <Avatar src={m.author_avatar} name={m.author_nickname} size={32} />}
        </div>
      )}
      <div className={cn('flex max-w-[78%] flex-col gap-1', m.mine ? 'items-end' : 'items-start')}>
        {showAuthor && !m.mine && (
          <span className="px-1 text-xs">
            <span className="font-semibold">{m.author_nickname}</span>
            {isGroup && <span className="text-muted-foreground"> · {m.author_device_name}</span>}
          </span>
        )}

        {m.kind === 'file' ? (
          <FileCard
            m={m}
            transfers={transfers}
            onRespond={(accept) => onRespondFile(m, accept)}
            onOpen={(reveal) => m.local_path && onOpenFile(m.local_path, reveal)}
          />
        ) : (
          <div
            className={cn(
              'flex flex-col overflow-hidden rounded-2xl',
              m.mine ? 'rounded-br-md bg-primary text-primary-foreground' : 'rounded-bl-md bg-card text-card-foreground ring-1 ring-border',
            )}
          >
            {m.kind === 'image' && m.image && (
              <button type="button" onClick={() => onOpenImage(m.image!)} className="relative block" aria-label="Открыть изображение">
                {/* eslint-disable-next-line @next/next/no-img-element -- chat images are local data URLs */}
                <img
                  src={m.image}
                  alt={m.body || `Изображение от ${m.author_nickname}`}
                  className="max-h-72 w-full max-w-sm object-cover"
                />
                {mimeOf(m.image) === 'image/gif' && (
                  <span className="absolute top-2 left-2 rounded-md bg-foreground/70 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-background">
                    GIF
                  </span>
                )}
              </button>
            )}
            {m.kind === 'media' && m.image && mimeOf(m.image).startsWith('video/') && (
              <video src={m.image} controls playsInline preload="metadata" className="max-h-80 w-full max-w-sm bg-foreground">
                <track kind="captions" />
              </video>
            )}
            {m.kind === 'media' && m.image && mimeOf(m.image).startsWith('audio/') && (
              <div className="flex flex-col gap-1.5 px-3 pt-3">
                <span className="text-xs opacity-80">Аудио</span>
                <audio src={m.image} controls preload="metadata" className="w-72 max-w-full" />
              </div>
            )}
            {m.body && <p className="px-3.5 py-2 leading-relaxed text-pretty whitespace-pre-wrap break-words">{m.body}</p>}
          </div>
        )}
        <span className="px-1 font-mono text-[11px] text-muted-foreground tabular-nums">{time(m.created_at)}</span>
      </div>
    </div>
  )
}
