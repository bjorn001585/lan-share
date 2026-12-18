'use client'

import { useEffect, useState } from 'react'
import { Plus, Database, Download, FileLock2, HardDrive, LockKeyhole, Network, ShieldCheck, Trash2 } from 'lucide-react'
import useSWR from 'swr'
import { useIsTauri, useSettings } from '@/hooks/use-lanshare'
import { api, errorMessage, listenEvent } from '@/lib/api'
import { formatBytes } from '@/lib/format'
import { useNotify } from './notify'
import type { Settings, VaultJob } from '@/lib/types'
import { ProgressBar } from './primitives'

export function VaultProgress() {
  const [jobs, setJobs] = useState<VaultJob[]>([])
  useEffect(() => {
    const listeners = [
      listenEvent<VaultJob>('vault-progress', job => setJobs(list => [...list.filter(j => j.id !== job.id), job])),
      listenEvent<string>('vault-finished', id => setJobs(list => list.filter(j => j.id !== id))),
    ]
    return () => { listeners.forEach(p => void p.then(fn => fn())) }
  }, [])
  if (!jobs.length) return null
  return <section aria-label="Обработка файлов" className="fixed bottom-4 right-4 z-40 w-80 space-y-3 rounded-xl border border-border bg-card p-4 shadow-xl">
    {jobs.map(j => {
      const percent = j.total ? Math.floor(100 * j.done / j.total) : 100
      return <div key={j.id} className="space-y-2">
        <div className="flex items-center gap-2 font-semibold"><LockKeyhole className="size-4 text-primary" />{j.phase}<span className="ml-auto font-mono">{percent}%</span></div>
        <p className="truncate text-xs text-muted-foreground" title={j.name}>{j.name}</p>
        <ProgressBar value={percent} className="h-1.5" />
        <p className="text-xs tabular-nums text-muted-foreground">{formatBytes(j.done)} из {formatBytes(j.total)}</p>
      </div>
    })}
  </section>
}

export function VaultTab() {
  const native = useIsTauri()
  const { data: settings, mutate: update } = useSettings()
  const { data, error, mutate } = useSWR(native ? 'vault' : null, api.vaultReport, { refreshInterval: 2500 })
  const [backup, setBackup] = useState<[string, string] | null>(null)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState('')
  const notify = useNotify()
  async function run(id: string, action: () => Promise<unknown>) {
    setBusy(id)
    try { await action(); await mutate() }
    catch (e) { notify('error', errorMessage(e)) }
    finally { setBusy('') }
  }
  function change(patch: Partial<Settings>) {
    if (settings) void run('settings', () => update(api.updateSettings({ ...settings, ...patch }), { revalidate: false }))
  }
  if (!native) return <p className="rounded-xl border p-6 text-muted-foreground">Хранилище и ключи доступны в настольном приложении LAN Share. В браузере данные не записываются.</p>
  if (error) return <p role="alert" className="text-destructive">{errorMessage(error)}</p>
  if (!data || !settings) return <p role="status">Читаем индекс хранилища…</p>
  const quota = settings.replica_gib * 1024 ** 3
  const protectedCount = data.files.filter(f => f.blocks > 0 && f.copies >= settings.copies).length
  return <div className="space-y-5">
    <div className="grid gap-3 lg:grid-cols-3">
      {[
        { icon: HardDrive, label: 'Занято на диске', value: formatBytes(data.used), sub: 'Свободно ' + formatBytes(data.free) + ' · резерв 512 МиБ' },
        { icon: ShieldCheck, label: 'Цель достигнута', value: protectedCount + ' из ' + data.files.length, sub: 'Файлы с нужным числом копий' },
        { icon: Network, label: 'Готовы хранить копии', value: data.peers, sub: 'Подключённые устройства со свободной квотой' },
      ].map(({icon: Icon, label, value, sub}) => <section key={label} className="space-y-2 rounded-xl border border-border bg-card p-4">
        <h2 className="flex items-center gap-2 text-sm text-muted-foreground"><Icon className="size-4 text-primary" />{label}</h2>
        <strong className="block text-2xl tracking-tight tabular-nums">{value}</strong><p className="text-xs text-muted-foreground">{sub}</p>
      </section>)}
    </div>
    {data.error && <p role="alert" className="rounded-lg border border-destructive/40 p-3 text-destructive">Последняя ошибка хранения · {data.error}</p>}
    <section className="rounded-xl border border-border bg-card">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-border p-4">
        <h2 className="flex items-center gap-2 font-semibold"><FileLock2 className="size-4 text-primary" />Мои файлы</h2>
        <button className="ui-btn ui-btn-primary ml-auto" disabled={!!busy} onClick={() => run('add', async () => {
          const { open } = await import('@tauri-apps/plugin-dialog')
          const paths = await open({ multiple: true, directory: false })
          if (paths?.length) { await api.vaultAdd(paths); notify('success', 'Файлы зашифрованы и добавлены') }
        })}><Plus className="size-4" />Добавить файлы</button>
        <label className="flex items-center gap-2 text-xs">Цель на каждый блок
          <select className="rounded-md border bg-background px-2 py-1.5" disabled={!!busy} value={settings.copies} onChange={e => change({ copies: Number(e.target.value) })}>
            {[1,2,3,4,5].map(n => <option key={n} value={n}>{n} {n === 1 ? 'копия' : n === 5 ? 'копий' : 'копии'}</option>)}
          </select>
        </label>
      </div>
      {data.files.length === 0 && <div className="flex flex-col items-center gap-2 p-8 text-center">
        <Database className="mb-1 size-7 text-muted-foreground" />
        <strong>Пока нет сохранённых файлов</strong>
        <p className="max-w-md text-sm text-muted-foreground">Добавьте файл, отправьте его или примите вложение. Здесь появятся его зашифрованная копия и сведения о доступности блоков.</p>
      </div>}
      {data.files.map(f => <div key={f.id} className="flex flex-wrap items-center gap-4 border-b border-border px-4 py-3 last:border-none">
        <div className="min-w-0 flex-1 basis-44"><p className="truncate font-medium" title={f.name}>{f.name}</p>
          <p className="mt-1 text-xs text-muted-foreground">{formatBytes(f.size)} · На диске {f.local} из {f.blocks} блоков</p></div>
        <div className="w-52 space-y-1.5">
          <div className="flex justify-between gap-2 text-xs"><span className={f.copies >= settings.copies ? 'text-success' : 'text-muted-foreground'}>{f.paused ? 'Загрузка отменена' : !f.blocks ? 'Пустой файл' : f.local < f.blocks ? 'Восстановление' : f.copies >= settings.copies ? 'Цель достигнута' : 'Ожидаем копии'}</span>
            {!!f.blocks && <span className="font-mono">{f.copies} / {settings.copies}</span>}</div>
          <ProgressBar value={f.blocks ? 100 * f.confirmed / f.blocks : 100} className="h-1.5" />
        </div>
        {f.paused ? <button className="ui-btn" disabled={!!busy} onClick={() => run('resume', () => api.vaultResume(f.id))}>Докачать</button> : <button type="button" className="ui-btn" disabled={!!busy || f.local !== f.blocks}
          onClick={() => run(f.id, async () => { const path = await api.vaultExport(f.id); notify('success', 'Сохранено в ' + path) })}>
          <Download className="size-4" />{busy === f.id ? 'Проверяем…' : 'Сохранить'}
        </button>}
        <button type="button" className="ui-btn ui-btn-ghost px-2" aria-label={'Удалить из хранилища ' + f.name} disabled={!!busy} onClick={() => {
          if (window.confirm('Удалить «' + f.name + '» из хранилища этого устройства? Можно потерять последнюю копию. Исходный файл, загрузки и копии других участников сохранятся.')) void run('remove', () => api.vaultRemove(f.id))
        }}><Trash2 className="size-4" /></button>
      </div>)}
      <p className="border-t border-border p-4 text-xs leading-relaxed text-muted-foreground">Число копий — минимум по всем блокам файла с учётом этого компьютера и недавних ответов подключённых устройств. Полоса показывает долю блоков, достигших цели. «Сохранить» создаёт обычный файл в папке загрузок.</p>
    </section>
    <section className="space-y-4 rounded-xl border border-border bg-card p-4">
      <label className="flex cursor-pointer items-start gap-3">
        <input type="checkbox" className="mt-1 size-4 accent-primary" checked={settings.host_replicas} disabled={!!busy} onChange={e => change({host_replicas:e.target.checked})} />
        <span><strong>Хранить чужие блоки и доставлять зашифрованные сообщения</strong>
          <span className="mt-1 block text-xs leading-relaxed text-muted-foreground">Только для сопряжённых устройств. Ключи и имена файлов для резервного хранения не передаются. Письма хранятся до 7 дней. Отключение останавливает приём новых копий.</span></span>
      </label>
      <div className="flex flex-wrap items-center gap-3">
        <label className="flex items-center gap-2 text-sm">Квота
          <select className="rounded-md border bg-background px-2 py-1" value={settings.replica_gib} disabled={!!busy} onChange={e => change({replica_gib:Number(e.target.value)})}>
            {[1,5,10,20,50,100,250,500].map(n => <option key={n} value={n}>{n} ГиБ</option>)}
          </select></label>
        <div className="min-w-24 flex-1"><ProgressBar value={Math.min(100, data.foreign * 100 / quota)} className="h-1.5" /></div>
        <span className="text-xs tabular-nums text-muted-foreground">{formatBytes(data.foreign)} из {formatBytes(quota)}</span>
        <button className="ui-btn" disabled={!!busy || !data.foreign} onClick={() => {
          if (window.confirm('Удалить чужие резервные блоки с этого устройства? У других участников может остаться меньше копий.')) void run('clear', api.clearReplicas)
        }}><Trash2 className="size-4" />Очистить копии</button>
      </div>
    </section>
    <section className="space-y-3 rounded-xl border bg-card p-4">
      <h2 className="font-semibold">Восстановление на другом компьютере</h2>
      <p className="max-w-3xl text-xs leading-relaxed text-muted-foreground">Сохраните зашифрованный индекс с именами, ключами и списком блоков. В нём нет самих файлов и истории чатов. Для восстановления понадобятся индекс, код и доступ к устройствам с копиями всех блоков. Обновляйте индекс после добавления файлов.</p>
      {backup ? <div className="space-y-2 rounded-lg border border-primary/30 bg-primary/5 p-3">
        <p className="break-all text-xs">Индекс сохранён · {backup[0]}</p>
        <p className="font-mono text-lg font-semibold select-all">{backup[1].match(/.{1,6}/g)?.join(' ')}</p>
        <p className="text-xs">Запишите код отдельно от файла. После закрытия он больше не показывается.</p>
        <button type="button" className="ui-btn" onClick={() => setBackup(null)}>Код сохранён</button>
      </div> : <button className="ui-btn" disabled={!!busy || !data.files.length} onClick={() => run('backup', async () => setBackup(await api.vaultBackup()))}>Создать индекс и код</button>}
      <details>
        <summary className="cursor-pointer text-sm font-medium">Загрузить сохранённый индекс</summary>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <input className="min-w-52 flex-1 rounded-md border bg-background px-3 py-2" aria-label="Код восстановления" type="password" inputMode="numeric" autoComplete="off" placeholder="48 цифр кода восстановления" value={code} onChange={e => setCode(e.target.value)} />
          <button disabled={!!busy || code.replace(/\D/g,'').length !== 48} className="ui-btn" onClick={() => run('recover', async () => {
            const { open } = await import('@tauri-apps/plugin-dialog')
            const path = await open({ multiple: false, filters: [{name:'LAN Share', extensions:['lanidx']}] })
            if (!path) return
            const count = await api.vaultRecover(path, code)
            setCode('')
            notify('success', 'Файлов в индексе — ' + count + '. Ищем доступные блоки.')
          })}>Выбрать индекс</button>
        </div>
      </details>
    </section>
    <details className="rounded-xl border bg-card p-4 text-xs text-muted-foreground">
      <summary className="cursor-pointer font-medium text-foreground">Защита и расположение данных</summary>
      <p className="mt-3">Канал Noise XX · файлы XChaCha20-Poly1305 · база SQLCipher</p>
      <p className="mt-2 break-all">Папка блоков · {data.root}</p>
      <p className="mt-2 break-all font-mono">Ed25519 · {data.fingerprint}</p>
    </details>
  </div>
}
