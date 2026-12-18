'use client'

import { ArrowDownToLine, ArrowLeftRight, ArrowUpFromLine, Eraser, FolderOpen, X } from 'lucide-react'
import { useSWRConfig } from 'swr'
import { KEYS, useTransfers } from '@/hooks/use-lanshare'
import { api, errorMessage } from '@/lib/api'
import { formatBytes, formatDuration, formatSpeed, percent } from '@/lib/format'
import { TERMINAL_STATUSES, type TransferView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useNotify } from './notify'
import { EmptyState, ProgressBar, Section, TransferStatusBadge } from './primitives'

function useTransferActions() {
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  return {
    cancel: async (id: string) => {
      try {
        await api.cancelTransfer(id)
      } catch (e) {
        notify('error', errorMessage(e))
      } finally {
        mutate(KEYS.transfers)
      }
    },
    reveal: (t: TransferView) => api.openPath(t.file_path, true).catch((e) => notify('error', errorMessage(e))),
  }
}

function DirectionIcon({ t }: { t: TransferView }) {
  const out = t.direction === 'outgoing'
  const Icon = out ? ArrowUpFromLine : ArrowDownToLine
  return (
    <span
      className={cn(
        'flex size-10 shrink-0 items-center justify-center rounded-lg',
        out ? 'bg-primary/12 text-primary' : 'bg-success/12 text-success',
      )}
    >
      <Icon className="size-5" aria-label={out ? 'Отправка' : 'Приём'} />
    </span>
  )
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-xs text-muted-foreground">{label}</span>
      <span className="font-mono text-sm font-medium tabular-nums">{value}</span>
    </div>
  )
}

function ActiveTransfer({ t }: { t: TransferView }) {
  const { cancel } = useTransferActions()
  const pct = percent(t.transferred, t.size)
  const running = t.status === 'active'
  return (
    <li className="flex flex-col gap-4 p-5">
      <div className="flex items-start gap-3">
        <DirectionIcon t={t} />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="truncate font-medium">{t.file_name}</span>
          <span className="truncate text-xs text-muted-foreground">
            {t.direction === 'outgoing' ? 'Кому: ' : 'От: '}
            {t.peer_nickname} · <span className="font-mono">{t.peer_ip}</span>
          </span>
        </div>
        <TransferStatusBadge status={t.status} />
        <button type="button" className="ui-btn ui-btn-ghost size-9 px-0" onClick={() => cancel(t.id)} aria-label={`Отменить ${t.file_name}`}>
          <X className="size-4" aria-hidden="true" />
        </button>
      </div>
      <div className="flex flex-col gap-1.5">
        <div className="text-xs text-muted-foreground">Зашифрованные блоки · {t.direction === 'incoming' ? 'Проверка при получении' : 'Прогресс у получателя'}</div>
        <ProgressBar value={pct} />
        <div className="flex justify-between font-mono text-xs text-muted-foreground tabular-nums">
          <span>
            {formatBytes(t.transferred)} из {formatBytes(t.size)}
          </span>
          <span>{pct.toFixed(1)}%</span>
        </div>
      </div>
      <div className="grid grid-cols-3 gap-3">
        <Stat label="Скорость" value={running ? formatSpeed(t.speed) : '—'} />
        <Stat label="Прошло" value={formatDuration(t.elapsed_ms)} />
        <Stat label="Осталось" value={running ? formatDuration(t.eta_ms) : '—'} />
      </div>
      {t.error && <p className="text-xs text-destructive">{t.error}</p>}
    </li>
  )
}

function FinishedTransfer({ t }: { t: TransferView }) {
  const { reveal } = useTransferActions()
  return (
    <li className="flex items-center gap-3 px-5 py-3">
      <DirectionIcon t={t} />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate font-medium">{t.file_name}</span>
        <span className="truncate text-xs text-muted-foreground">
          {t.peer_nickname} · {formatBytes(t.size)} · {formatDuration(t.elapsed_ms)}
          {t.error && <span className="text-destructive"> · {t.error}</span>}
        </span>
      </div>
      <TransferStatusBadge status={t.status} />
      {t.status === 'completed' && t.direction === 'incoming' && (
        <button type="button" className="ui-btn" onClick={() => reveal(t)}>
          <FolderOpen className="size-4" aria-hidden="true" />
          <span className="hidden sm:inline">Показать</span>
        </button>
      )}
    </li>
  )
}

export function TransfersTab() {
  const { data } = useTransfers()
  const { mutate } = useSWRConfig()
  const all = data ?? []
  const active = all.filter((t) => !TERMINAL_STATUSES.includes(t.status))
  const finished = all.filter((t) => TERMINAL_STATUSES.includes(t.status))
  const sum = (dir: TransferView['direction']) =>
    active.reduce((s, t) => s + (t.status === 'active' && t.direction === dir ? t.speed : 0), 0)

  return (
    <div className="flex flex-col gap-4">
      <div className="grid gap-3 sm:grid-cols-3">
        <div className="ui-fieldset flex flex-col gap-1 p-4">
          <span className="text-xs text-muted-foreground">Активные передачи</span>
          <span className="text-2xl font-semibold tabular-nums">{active.length}</span>
        </div>
        <div className="ui-fieldset flex flex-col gap-1 p-4">
          <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
            <ArrowUpFromLine className="size-3.5 text-primary" aria-hidden="true" />
            Отправка
          </span>
          <span className="font-mono text-2xl font-semibold tabular-nums">{formatSpeed(sum('outgoing'))}</span>
        </div>
        <div className="ui-fieldset flex flex-col gap-1 p-4">
          <span className="flex items-center gap-1.5 text-xs text-muted-foreground">
            <ArrowDownToLine className="size-3.5 text-success" aria-hidden="true" />
            Приём
          </span>
          <span className="font-mono text-2xl font-semibold tabular-nums">{formatSpeed(sum('incoming'))}</span>
        </div>
      </div>

      <Section title="Текущие" description="Отправка и приём идут одновременно, без очереди">
        {active.length === 0 ? (
          <EmptyState icon={ArrowLeftRight} title="Сейчас ничего не передаётся">
            Откройте «Подключения» и отправьте файлы на подключённое устройство или перетащите их в окно.
          </EmptyState>
        ) : (
          <ul className="divide-y divide-border">
            {active.map((t) => (
              <ActiveTransfer key={t.id} t={t} />
            ))}
          </ul>
        )}
      </Section>

      {finished.length > 0 && (
        <Section
          title="Завершённые в этой сессии"
          actions={
            <button type="button" className="ui-btn" onClick={() => api.clearFinishedTransfers().then(() => mutate(KEYS.transfers))}>
              <Eraser className="size-4" aria-hidden="true" />
              Очистить
            </button>
          }
        >
          <ul className="divide-y divide-border">
            {finished.map((t) => (
              <FinishedTransfer key={t.id} t={t} />
            ))}
          </ul>
        </Section>
      )}
    </div>
  )
}
