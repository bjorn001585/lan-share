'use client'

import { FolderOpen, ImageUp, RotateCcw, Save, X } from 'lucide-react'
import { useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, useLocalInfo, useProfile, useSettings } from '@/hooks/use-lanshare'
import { api, errorMessage, isTauri, pickDirectory } from '@/lib/api'
import type { Profile, Settings } from '@/lib/types'
import { useNotify } from './notify'
import { Avatar, OsLabel, Section } from './primitives'

function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <tr>
      <th scope="row" className="w-28 align-top font-medium max-lg:whitespace-normal sm:w-32 lg:w-40">
        {label}
        {hint && <span className="block text-xs font-normal text-muted-foreground">{hint}</span>}
      </th>
      <td>{children}</td>
    </tr>
  )
}

function resizeAvatar(file: File, size = 128): Promise<string> {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file)
    const img = new Image()
    img.crossOrigin = 'anonymous'
    img.onload = () => {
      const canvas = document.createElement('canvas')
      canvas.width = size
      canvas.height = size
      const ctx = canvas.getContext('2d')
      if (!ctx) return reject(new Error('Canvas недоступен'))
      const side = Math.min(img.width, img.height)
      ctx.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, size, size)
      URL.revokeObjectURL(url)
      resolve(canvas.toDataURL('image/jpeg', 0.85))
    }
    img.onerror = () => reject(new Error('Не удалось прочитать изображение'))
    img.src = url
  })
}

function ProfileForm({ initial }: { initial: Profile }) {
  const [p, setP] = useState(initial)
  const [saving, setSaving] = useState(false)
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const set = <K extends keyof Profile>(k: K, v: Profile[K]) => setP((s) => ({ ...s, [k]: v }))

  async function onAvatar(file: File | undefined) {
    if (!file) return
    try {
      set('avatar', await resizeAvatar(file))
    } catch (e) {
      notify('error', errorMessage(e))
    }
  }

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (!p.nickname.trim()) return notify('error', 'Ник не может быть пустым')
    setSaving(true)
    try {
      await mutate(KEYS.profile, api.updateProfile({ ...p, nickname: p.nickname.trim(), device_name: p.device_name.trim() }), {
        revalidate: false,
      })
      notify('success', 'Профиль сохранён и разослан в сеть')
    } catch (err) {
      notify('error', errorMessage(err))
    } finally {
      setSaving(false)
    }
  }

  return (
    <form onSubmit={save}>
      <Section
        title="Профиль устройства"
        actions={
          <button type="submit" className="ui-btn ui-btn-primary" disabled={saving}>
            <Save className="size-3.5" aria-hidden="true" />
            Сохранить профиль
          </button>
        }
      >
        <table className="ui-table ui-table-stack">
          <tbody>
            <Row label="Аватар" hint="Квадрат 128×128, хранится в SQLite">
              <div className="flex flex-wrap items-center gap-3">
                <Avatar src={p.avatar} name={p.nickname || '?'} size={64} />
                <label className="ui-btn cursor-pointer">
                  <ImageUp className="size-3.5" aria-hidden="true" />
                  Загрузить
                  <input type="file" accept="image/*" className="sr-only" onChange={(e) => onAvatar(e.target.files?.[0])} />
                </label>
                {p.avatar && (
                  <button type="button" className="ui-btn" onClick={() => set('avatar', null)}>
                    <X className="size-3.5" aria-hidden="true" />
                    Удалить
                  </button>
                )}
              </div>
            </Row>
            <Row label="Ник">
              <input
                className="ui-input w-full max-w-sm"
                value={p.nickname}
                maxLength={32}
                required
                onChange={(e) => set('nickname', e.target.value)}
              />
            </Row>
            <Row label="Название устройства">
              <input
                className="ui-input w-full max-w-sm"
                value={p.device_name}
                maxLength={48}
                onChange={(e) => set('device_name', e.target.value)}
              />
            </Row>
            <Row label="Статус" hint="Видят другие устройства">
              <input
                className="ui-input w-full max-w-sm"
                value={p.status_message}
                maxLength={80}
                placeholder="Например: на работе"
                onChange={(e) => set('status_message', e.target.value)}
              />
            </Row>
            <Row label="ОС">
              <OsLabel os={p.os} />
            </Row>
            <Row label="ID устройства">
              <span className="font-mono text-xs break-all">{p.device_id}</span>
            </Row>
          </tbody>
        </table>
      </Section>
    </form>
  )
}

function SettingsForm({ initial }: { initial: Settings }) {
  const [s, setS] = useState(initial)
  const [saving, setSaving] = useState(false)
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => setS((x) => ({ ...x, [k]: v }))
  const portsChanged = s.tcp_port !== initial.tcp_port || s.discovery_port !== initial.discovery_port

  async function browse() {
    const dir = await pickDirectory(s.download_dir)
    if (dir) set('download_dir', dir)
    else if (!isTauri()) notify('info', 'Выбор папки доступен в десктопном приложении')
  }

  async function save(e: React.FormEvent) {
    e.preventDefault()
    setSaving(true)
    try {
      await mutate(KEYS.settings, api.updateSettings(s), { revalidate: false })
      notify('success', portsChanged ? 'Сохранено. Перезапустите приложение, чтобы применить новые порты.' : 'Настройки сохранены')
    } catch (err) {
      notify('error', errorMessage(err))
    } finally {
      setSaving(false)
    }
  }

  const check = (k: keyof Settings, label: string) => (
    <label className="flex min-w-0 items-center gap-2 max-lg:items-start">
      <input type="checkbox" className="mt-0.5 size-4 shrink-0 accent-primary lg:mt-0" checked={Boolean(s[k])} onChange={(e) => set(k, e.target.checked as never)} />
      <span className="min-w-0 break-words">{label}</span>
    </label>
  )

  return (
    <form onSubmit={save}>
      <Section
        title="Настройки приложения"
        actions={
          <button type="submit" className="ui-btn ui-btn-primary" disabled={saving}>
            <Save className="size-3.5" aria-hidden="true" />
            Сохранить настройки
          </button>
        }
      >
        <table className="ui-table ui-table-stack">
          <tbody>
            <Row label="Папка загрузок" hint="По умолчанию — системная папка «Загрузки»">
              <div className="flex flex-wrap gap-1.5">
                <input
                  className="ui-input min-w-0 flex-1 font-mono text-xs"
                  value={s.download_dir}
                  onChange={(e) => set('download_dir', e.target.value)}
                />
                <button type="button" className="ui-btn" onClick={browse}>
                  <FolderOpen className="size-3.5" aria-hidden="true" />
                  Обзор…
                </button>
                <button
                  type="button"
                  className="ui-btn"
                  onClick={async () => set('download_dir', await api.getDefaultDownloadDir())}
                >
                  <RotateCcw className="size-3.5" aria-hidden="true" />
                  По умолчанию
                </button>
              </div>
            </Row>
            <Row label="Приём файлов">
              <div className="flex flex-col gap-1.5">
                {check('auto_accept_files', 'Автоматически принимать файлы от всех подключённых')}
                {check('auto_accept_trusted', 'Принимать подключения от устройств с проверенным ключом')}
                {check('overwrite_existing', 'Перезаписывать файлы с одинаковым именем (иначе — «имя (1).ext»)')}
              </div>
            </Row>
            <Row label="Сеть">
              <div className="flex flex-col gap-1.5">
                {check('discoverable', 'Видимость в сети (UDP broadcast)')}
                {check('auto_reconnect', 'Автоматически переподключаться к доверенным устройствам')}
              </div>
            </Row>
            <Row label="Уведомления" hint="Системные уведомления ОС, продублированные в приложении">
              <div className="flex flex-col gap-1.5">
                {check('notifications_enabled', 'Включить уведомления')}
                <div className="flex flex-wrap items-center gap-2">
                  {check('os_notifications', 'Системные уведомления (Windows / macOS / Linux)')}
                  <button
                    type="button"
                    className="ui-btn ui-btn-ghost h-7 px-2 text-xs"
                    onClick={() => api.testNotification().catch((e) => notify('error', errorMessage(e)))}
                  >
                    Проверить
                  </button>
                </div>
                <div className="flex flex-col gap-1.5 border-l-2 border-border pl-3">
                  {check('notify_devices', 'Найдено новое устройство / устройство вышло из сети')}
                  {check('notify_connections', 'Запросы на подключение, разрешения и отказы')}
                  {check('notify_transfers', 'Входящие файлы, завершение, отказ и ошибки передачи')}
                  {check('notify_messages', 'Новые сообщения в чатах и группах')}
                </div>
              </div>
            </Row>
            <Row label="Тема оформления">
              <select className="ui-input" value={s.theme} onChange={(e) => set('theme', e.target.value as Settings['theme'])}>
                <option value="system">Как в системе</option>
                <option value="light">Светлая</option>
                <option value="dark">Тёмная</option>
              </select>
            </Row>
            <Row label="TCP-порт" hint="Подключения и передача файлов">
              <input
                type="number"
                min={1024}
                max={65535}
                className="ui-input w-32 font-mono"
                value={s.tcp_port}
                onChange={(e) => set('tcp_port', Number(e.target.value))}
              />
            </Row>
            <Row label="UDP-порт обнаружения" hint="Должен совпадать на всех устройствах">
              <input
                type="number"
                min={1024}
                max={65535}
                className="ui-input w-32 font-mono"
                value={s.discovery_port}
                onChange={(e) => set('discovery_port', Number(e.target.value))}
              />
            </Row>
            <Row label="Интервал анонса, сек">
              <input
                type="number"
                min={1}
                max={60}
                className="ui-input w-32 font-mono"
                value={s.broadcast_interval}
                onChange={(e) => set('broadcast_interval', Number(e.target.value))}
              />
            </Row>
          </tbody>
        </table>
      </Section>
    </form>
  )
}

export function SettingsTab() {
  const { data: profile } = useProfile()
  const { data: settings } = useSettings()
  const { data: info } = useLocalInfo()

  return (
    <div className="space-y-4">
      {profile ? <ProfileForm key={profile.device_id} initial={profile} /> : <Section title="Профиль">Загрузка…</Section>}
      {info && (
        <Section title="Информация о системе">
          <table className="ui-table ui-table-stack">
            <tbody>
              <Row label="Имя хоста">{info.hostname}</Row>
              <Row label="IP-адреса">
                <span className="font-mono">{info.ips.join(', ') || '—'}</span>
              </Row>
              <Row label="Порты">
                <span className="font-mono">
                  TCP {info.tcp_port} · UDP {info.discovery_port}
                </span>
              </Row>
              <Row label="База данных">
                <span className="font-mono text-xs break-all">{info.db_path}</span>
              </Row>
              <Row label="Версия">{info.app_version}</Row>
            </tbody>
          </table>
        </Section>
      )}
      {settings ? <SettingsForm initial={settings} /> : <Section title="Настройки">Загрузка…</Section>}
    </div>
  )
}
