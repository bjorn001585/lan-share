'use client'

import { ArrowDownToLine, ArrowUpFromLine, FolderOpen, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { useSWRConfig } from 'swr'
import { useHistory } from '@/hooks/use-lanshare'
import { api, errorMessage } from '@/lib/api'
import { formatBytes, formatDateTime, formatDuration, formatSpeed } from '@/lib/format'
import { useNotify } from './notify'
import { EmptyRow, Section, TRANSFER_STATUS_OPTIONS, TransferStatusBadge } from './primitives'

const PAGE_SIZES = [25, 50, 100]

export function HistoryTab() {
  const [direction, setDirection] = useState('')
  const [status, setStatus] = useState('')
  const [search, setSearch] = useState('')
  const [limit, setLimit] = useState(25)
  const [page, setPage] = useState(0)
  const notify = useNotify()
  const { mutate } = useSWRConfig()

  const { data, isLoading } = useHistory({
    direction: direction || null,
    status: status || null,
    search: search.trim() || null,
    limit,
    offset: page * limit,
  })
  const rows = data?.rows ?? []
  const total = data?.total ?? 0
  const pages = Math.max(1, Math.ceil(total / limit))
  const refresh = () => mutate((key) => Array.isArray(key) && key[0] === 'history')

  async function remove(id: string) {
    try {
      await api.deleteHistory(id)
      refresh()
    } catch (e) {
      notify('error', errorMessage(e))
    }
  }

  async function clearAll() {
    if (!window.confirm('Удалить всю историю передач? Файлы на диске не будут затронуты.')) return
    await api.clearHistory()
    refresh()
    notify('success', 'История очищена')
  }

  const resetPage = <T,>(set: (v: T) => void) => (v: T) => {
    set(v)
    setPage(0)
  }

  return (
    <Section
      title={`История передач (${total})`}
      actions={
        <button type="button" className="ui-btn ui-btn-danger" onClick={clearAll} disabled={total === 0}>
          <Trash2 className="size-3.5" aria-hidden="true" />
          Очистить историю
        </button>
      }
    >
      <div className="flex flex-wrap items-end gap-3 border-b border-border p-3 text-xs">
        <label className="flex flex-col gap-1">
          Поиск (файл, ник, IP)
          <input
            className="ui-input w-56"
            value={search}
            onChange={(e) => resetPage(setSearch)(e.target.value)}
            placeholder="Введите текст…"
          />
        </label>
        <label className="flex flex-col gap-1">
          Направление
          <select className="ui-input" value={direction} onChange={(e) => resetPage(setDirection)(e.target.value)}>
            <option value="">Все</option>
            <option value="outgoing">Отправленные</option>
            <option value="incoming">Полученные</option>
          </select>
        </label>
        <label className="flex flex-col gap-1">
          Статус
          <select className="ui-input" value={status} onChange={(e) => resetPage(setStatus)(e.target.value)}>
            <option value="">Все</option>
            {TRANSFER_STATUS_OPTIONS.map((o) => (
              <option key={o.value} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        </label>
        <div className="ml-auto flex gap-4 text-sm">
          <span>
            Отправлено: <b className="font-mono">{formatBytes(data?.total_sent_bytes ?? 0)}</b>
          </span>
          <span>
            Получено: <b className="font-mono">{formatBytes(data?.total_received_bytes ?? 0)}</b>
          </span>
        </div>
      </div>
      <div className="overflow-x-auto">
        <table className="ui-table">
          <thead>
            <tr>
              <th className="w-8" aria-label="Направление" />
              <th>Дата</th>
              <th>Файл</th>
              <th>Устройство</th>
              <th>IP</th>
              <th className="text-right">Размер</th>
              <th className="text-right">Длительность</th>
              <th className="text-right">Ср. скорость</th>
              <th>Статус</th>
              <th className="text-right">Действия</th>
            </tr>
          </thead>
          <tbody>
            {isLoading && !data && <EmptyRow colSpan={10}>Загрузка…</EmptyRow>}
            {data && rows.length === 0 && <EmptyRow colSpan={10}>Записей нет</EmptyRow>}
            {rows.map((r) => (
              <tr key={r.id}>
                <td>
                  {r.direction === 'outgoing' ? (
                    <ArrowUpFromLine className="size-4 text-primary" aria-label="Отправлено" />
                  ) : (
                    <ArrowDownToLine className="size-4 text-success" aria-label="Получено" />
                  )}
                </td>
                <td className="font-mono text-xs whitespace-nowrap">{formatDateTime(r.finished_at || r.created_at)}</td>
                <td className="min-w-48 max-w-72 break-words">
                  {r.file_name}
                  {r.error && <span className="block text-xs text-destructive">{r.error}</span>}
                </td>
                <td className="whitespace-nowrap">
                  {r.peer_nickname}
                  <span className="block text-xs text-muted-foreground">{r.peer_device_name}</span>
                </td>
                <td className="font-mono">{r.peer_ip}</td>
                <td className="text-right font-mono whitespace-nowrap">{formatBytes(r.size)}</td>
                <td className="text-right font-mono">{formatDuration(r.duration_ms)}</td>
                <td className="text-right font-mono whitespace-nowrap">{formatSpeed(r.avg_speed)}</td>
                <td>
                  <TransferStatusBadge status={r.status} />
                </td>
                <td>
                  <div className="flex justify-end gap-1">
                    {r.status === 'completed' && r.file_path && (
                      <button
                        type="button"
                        className="ui-btn"
                        aria-label={`Показать ${r.file_name} в папке`}
                        onClick={() => api.openPath(r.file_path, true).catch((e) => notify('error', errorMessage(e)))}
                      >
                        <FolderOpen className="size-3.5" aria-hidden="true" />
                      </button>
                    )}
                    <button
                      type="button"
                      className="ui-btn ui-btn-danger"
                      aria-label={`Удалить запись ${r.file_name}`}
                      onClick={() => remove(r.id)}
                    >
                      <Trash2 className="size-3.5" aria-hidden="true" />
                    </button>
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="flex flex-wrap items-center gap-2 border-t border-border p-2 text-xs">
        <button type="button" className="ui-btn" disabled={page === 0} onClick={() => setPage(0)}>
          {'<<'}
        </button>
        <button type="button" className="ui-btn" disabled={page === 0} onClick={() => setPage(page - 1)}>
          {'<'}
        </button>
        <span>
          Страница {page + 1} из {pages}
        </span>
        <button type="button" className="ui-btn" disabled={page + 1 >= pages} onClick={() => setPage(page + 1)}>
          {'>'}
        </button>
        <button type="button" className="ui-btn" disabled={page + 1 >= pages} onClick={() => setPage(pages - 1)}>
          {'>>'}
        </button>
        <label className="ml-auto flex items-center gap-1.5">
          Строк на странице:
          <select className="ui-input" value={limit} onChange={(e) => resetPage(setLimit)(Number(e.target.value))}>
            {PAGE_SIZES.map((n) => (
              <option key={n} value={n}>
                {n}
              </option>
            ))}
          </select>
        </label>
      </div>
    </Section>
  )
}
