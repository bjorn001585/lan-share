'use client'

import { Check, FileDown, Link2, X } from 'lucide-react'
import { useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, useConnectionRequests, usePeers, useSettings, useTransfers } from '@/hooks/use-lanshare'
import { api, errorMessage } from '@/lib/api'
import { formatBytes } from '@/lib/format'
import { useNotify } from './notify'
import { Avatar, OsLabel } from './primitives'

function Modal({ title, icon, children }: { title: string; icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-foreground/40 p-4">
      <div role="dialog" aria-modal="true" aria-label={title} className="ui-fieldset w-full max-w-md shadow-xl animate-in fade-in zoom-in-95">
        <div className="flex items-center gap-2 rounded-t-sm bg-header px-3 py-2 text-sm font-semibold text-header-foreground">
          {icon}
          {title}
        </div>
        {children}
      </div>
    </div>
  )
}

/** Shows one prompt at a time: connection requests first, then incoming file offers. */
export function IncomingPrompts() {
  const { data: requests } = useConnectionRequests()
  const { data: transfers } = useTransfers()
  const { data: peers } = usePeers()
  const { data: settings } = useSettings()
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const [busy, setBusy] = useState(false)

  const request = requests?.[0]
  const offers = (transfers ?? []).filter((t) => t.direction === 'incoming' && t.status === 'pending')
  const offer = offers[0]

  async function run(action: () => Promise<void>, success: string) {
    setBusy(true)
    try {
      await action()
      notify('success', success)
    } catch (e) {
      notify('error', errorMessage(e))
    } finally {
      setBusy(false)
      mutate(KEYS.requests)
      mutate(KEYS.transfers)
      mutate(KEYS.peers)
    }
  }

  if (request) {
    return (
      <Modal title="Сопряжение устройств" icon={<Link2 className="size-4" aria-hidden="true" />}>
        <div className="flex flex-col gap-4 p-4">
          <div className="flex items-center gap-3">
            <Avatar src={request.avatar} name={request.nickname} size={56} />
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 text-sm">
              <dt className="text-muted-foreground">Ник</dt>
              <dd className="font-semibold">{request.nickname}</dd>
              <dt className="text-muted-foreground">Устройство</dt>
              <dd>{request.device_name}</dd>
              <dt className="text-muted-foreground">ОС</dt>
              <dd>
                <OsLabel os={request.os} />
              </dd>
              <dt className="text-muted-foreground">IP</dt>
              <dd className="font-mono">
                {request.ip}:{request.port}
              </dd>
            </dl>
          </div>
          {request.code && <div className="rounded-xl border border-primary/20 bg-primary/5 p-4 text-center">
            <p className="text-xs font-medium text-muted-foreground">Код на обоих устройствах</p>
            <p className="my-2 font-mono text-3xl font-semibold tracking-wider tabular-nums">{request.code.match(/.{1,4}/g)?.join(' ')}</p>
            <p className="text-xs leading-relaxed text-muted-foreground">Сверьте все 12 цифр на обоих экранах. Если коды различаются, отклоните запрос.</p>
          </div>}
          <div className="flex flex-wrap justify-end gap-2">
            <button
              type="button"
              className="ui-btn ui-btn-danger"
              disabled={busy}
              onClick={() => run(() => api.respondConnection(request.device_id, false, request.code), 'Запрос отклонён')}
            >
              <X className="size-3.5" aria-hidden="true" />
              Отклонить
            </button>
            <button
              type="button"
              className="ui-btn ui-btn-success"
              disabled={busy}
              onClick={() => run(() => api.respondConnection(request.device_id, true, request.code), 'Подтверждение отправлено')}
            >
              <Check className="size-3.5" aria-hidden="true" />
              {request.code ? 'Коды совпадают' : 'Подключить'}
            </button>
          </div>
        </div>
      </Modal>
    )
  }

  if (offer) {
    const peer = peers?.find((p) => p.device_id === offer.peer_id)
    const totalSize = offers.filter((o) => o.peer_id === offer.peer_id).reduce((s, o) => s + o.size, 0)
    const fromSamePeer = offers.filter((o) => o.peer_id === offer.peer_id)
    return (
      <Modal title="Входящий файл" icon={<FileDown className="size-4" aria-hidden="true" />}>
        <div className="flex flex-col gap-4 p-4">
          <div className="flex items-center gap-3">
            <Avatar src={peer?.avatar} name={offer.peer_nickname} size={48} />
            <div className="flex flex-col">
              <span className="font-semibold">{offer.peer_nickname}</span>
              <span className="text-xs text-muted-foreground">
                {offer.peer_device_name} · <span className="font-mono">{offer.peer_ip}</span>
              </span>
            </div>
          </div>
          <table className="ui-table">
            <thead>
              <tr>
                <th>Файл</th>
                <th className="text-right">Размер</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td className="break-all">{offer.file_name}</td>
                <td className="text-right font-mono whitespace-nowrap">{formatBytes(offer.size)}</td>
              </tr>
            </tbody>
          </table>
          {fromSamePeer.length > 1 && (
            <p className="text-xs text-muted-foreground">
              Ещё файлов от этого отправителя: {fromSamePeer.length - 1} (всего {formatBytes(totalSize)})
            </p>
          )}
          <p className="text-xs text-muted-foreground">
            Сохранить в: <span className="font-mono break-all">{settings?.download_dir}</span>
          </p>
          <div className="flex flex-wrap justify-end gap-2">
            {fromSamePeer.length > 1 && (
              <button
                type="button"
                className="ui-btn"
                disabled={busy}
                onClick={() =>
                  run(
                    async () => {
                      for (const o of fromSamePeer) await api.respondOffer(o.id, true)
                    },
                    `Принято файлов: ${fromSamePeer.length}`,
                  )
                }
              >
                Принять все ({fromSamePeer.length})
              </button>
            )}
            <button
              type="button"
              className="ui-btn ui-btn-danger"
              disabled={busy}
              onClick={() => run(() => api.respondOffer(offer.id, false), 'Файл отклонён')}
            >
              <X className="size-3.5" aria-hidden="true" />
              Отклонить
            </button>
            <button
              type="button"
              className="ui-btn ui-btn-success"
              disabled={busy}
              onClick={() => run(() => api.respondOffer(offer.id, true), `Приём начат: ${offer.file_name}`)}
            >
              <Check className="size-3.5" aria-hidden="true" />
              Принять
            </button>
          </div>
        </div>
      </Modal>
    )
  }

  return null
}
