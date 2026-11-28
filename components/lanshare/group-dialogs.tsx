'use client'

import { Crown, ImagePlus, LogOut, Shield, ShieldOff, Trash2, UserMinus, UserPlus, X } from 'lucide-react'
import { useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, chatKey, usePeers } from '@/hooks/use-lanshare'
import { api, errorMessage, pickImage } from '@/lib/api'
import type { ChatDetail, PeerView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useNotify } from './notify'
import { Avatar, OsLabel } from './primitives'

export function Dialog({ title, onClose, children, wide }: { title: string; onClose: () => void; children: React.ReactNode; wide?: boolean }) {
  return (
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-foreground/40 p-4 backdrop-blur-[2px]"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={cn(
          'flex max-h-[90dvh] w-full flex-col overflow-hidden rounded-xl border border-border bg-popover text-popover-foreground shadow-2xl animate-in fade-in zoom-in-95',
          wide ? 'max-w-lg' : 'max-w-md',
        )}
      >
        <div className="flex items-center justify-between gap-2 border-b border-border px-4 py-3">
          <h2 className="font-semibold">{title}</h2>
          <button type="button" className="ui-btn ui-btn-ghost size-8 px-0" onClick={onClose} aria-label="Закрыть">
            <X className="size-4" aria-hidden="true" />
          </button>
        </div>
        <div className="flex flex-col gap-4 overflow-y-auto p-4">{children}</div>
      </div>
    </div>
  )
}

function PeerPicker({ peers, selected, onToggle }: { peers: PeerView[]; selected: string[]; onToggle: (id: string) => void }) {
  if (!peers.length) {
    return <p className="rounded-lg bg-muted px-3 py-4 text-center text-xs text-muted-foreground">Нет подключённых устройств для добавления</p>
  }
  return (
    <ul className="flex flex-col divide-y divide-border rounded-lg border border-border">
      {peers.map((p) => (
        <li key={p.device_id}>
          <label className="flex cursor-pointer items-center gap-3 px-3 py-2 hover:bg-muted/60">
            <input
              type="checkbox"
              className="size-4 accent-primary"
              checked={selected.includes(p.device_id)}
              onChange={() => onToggle(p.device_id)}
            />
            <Avatar src={p.avatar} name={p.nickname} size={32} />
            <span className="flex min-w-0 flex-1 flex-col leading-tight">
              <span className="truncate font-medium">{p.nickname}</span>
              <span className="truncate text-xs text-muted-foreground">
                {p.device_name} · {p.ip}
              </span>
            </span>
            <OsLabel os={p.os} className="hidden text-xs text-muted-foreground sm:inline-flex" />
          </label>
        </li>
      ))}
    </ul>
  )
}

const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id])

export function CreateGroupDialog({ onClose, onCreated }: { onClose: () => void; onCreated: (id: string) => void }) {
  const { data: peers } = usePeers()
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const [name, setName] = useState('')
  const [avatar, setAvatar] = useState<string | null>(null)
  const [selected, setSelected] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const connected = (peers ?? []).filter((p) => p.status === 'connected')

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    try {
      const id = await api.createGroup(name.trim(), avatar, selected)
      await mutate(KEYS.chats)
      notify('success', `Группа «${name.trim()}» создана`)
      onCreated(id)
    } catch (err) {
      notify('error', errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <Dialog title="Новая группа" onClose={onClose} wide>
      <form onSubmit={submit} className="flex flex-col gap-4">
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={async () => setAvatar(await pickImage(256))}
            className="rounded-full"
            aria-label="Выбрать аватар группы"
          >
            {avatar ? (
              <Avatar src={avatar} name={name || 'Группа'} size={56} />
            ) : (
              <span className="flex size-14 items-center justify-center rounded-full bg-muted text-muted-foreground">
                <ImagePlus className="size-5" aria-hidden="true" />
              </span>
            )}
          </button>
          <label className="flex flex-1 flex-col gap-1 text-xs font-medium text-muted-foreground">
            Название группы
            <input className="ui-input text-sm text-foreground" value={name} onChange={(e) => setName(e.target.value)} placeholder="Например, Отдел дизайна" autoFocus />
          </label>
        </div>
        <div className="flex flex-col gap-2">
          <span className="text-xs font-medium text-muted-foreground">Участники · выбрано {selected.length}</span>
          <PeerPicker peers={connected} selected={selected} onToggle={(id) => setSelected((s) => toggle(s, id))} />
          <p className="text-xs leading-relaxed text-muted-foreground">
            Добавлять можно только подключённые устройства. Вы станете владельцем группы.
          </p>
        </div>
        <div className="flex justify-end gap-2">
          <button type="button" className="ui-btn" onClick={onClose}>
            Отмена
          </button>
          <button type="submit" className="ui-btn ui-btn-primary" disabled={busy || !name.trim() || !selected.length}>
            Создать группу
          </button>
        </div>
      </form>
    </Dialog>
  )
}

const ROLE_LABEL: Record<string, string> = { owner: 'Владелец', admin: 'Админ', member: 'Участник' }
const STATUS_LABEL: Record<string, string> = { self: 'Вы', connected: 'Подключён', online: 'В сети', offline: 'Не в сети' }

export function GroupInfoPanel({ detail, onClose, onLeft }: { detail: ChatDetail; onClose: () => void; onLeft: () => void }) {
  const { chat, members, can_manage, is_owner } = detail
  const { data: peers } = usePeers()
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const [name, setName] = useState(chat.name)
  const [adding, setAdding] = useState(false)
  const [selected, setSelected] = useState<string[]>([])

  const run = async (fn: () => Promise<unknown>, ok?: string) => {
    try {
      await fn()
      await Promise.all([mutate(chatKey(chat.id)), mutate(KEYS.chats)])
      if (ok) notify('success', ok)
    } catch (err) {
      notify('error', errorMessage(err))
    }
  }

  const candidates = (peers ?? []).filter((p) => p.status === 'connected' && !members.some((m) => m.device_id === p.device_id))

  return (
    <Dialog title="Информация о группе" onClose={onClose} wide>
      <div className="flex items-center gap-3">
        <button
          type="button"
          disabled={!can_manage}
          onClick={async () => {
            const img = await pickImage(256)
            if (img) run(() => api.updateGroup(chat.id, chat.name, img), 'Аватар группы обновлён')
          }}
          className="rounded-full disabled:cursor-default"
          aria-label="Изменить аватар группы"
        >
          <Avatar src={chat.avatar} name={chat.name} size={56} />
        </button>
        {can_manage ? (
          <form
            className="flex flex-1 gap-2"
            onSubmit={(e) => {
              e.preventDefault()
              run(() => api.updateGroup(chat.id, name.trim(), chat.avatar), 'Название сохранено')
            }}
          >
            <input className="ui-input min-w-0 flex-1" value={name} onChange={(e) => setName(e.target.value)} aria-label="Название группы" />
            <button type="submit" className="ui-btn" disabled={!name.trim() || name.trim() === chat.name}>
              Сохранить
            </button>
          </form>
        ) : (
          <div className="flex flex-col">
            <span className="text-base font-semibold">{chat.name}</span>
            <span className="text-xs text-muted-foreground">
              {chat.member_count} участников · {chat.online_count} в сети
            </span>
          </div>
        )}
      </div>

      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between">
          <span className="text-xs font-medium text-muted-foreground">Участники · {members.length}</span>
          {can_manage && (
            <button type="button" className="ui-btn ui-btn-ghost h-7 text-xs" onClick={() => setAdding((a) => !a)}>
              <UserPlus className="size-3.5" aria-hidden="true" />
              Добавить
            </button>
          )}
        </div>

        {adding && (
          <div className="flex flex-col gap-2 rounded-lg bg-muted/50 p-2">
            <PeerPicker peers={candidates} selected={selected} onToggle={(id) => setSelected((s) => toggle(s, id))} />
            <button
              type="button"
              className="ui-btn ui-btn-primary self-end"
              disabled={!selected.length}
              onClick={() =>
                run(() => api.addGroupMembers(chat.id, selected), 'Участники добавлены').then(() => {
                  setSelected([])
                  setAdding(false)
                })
              }
            >
              Добавить выбранных
            </button>
          </div>
        )}

        <ul className="flex flex-col divide-y divide-border rounded-lg border border-border">
          {members.map((m) => {
            const canRemove = can_manage && !m.is_me && m.role !== 'owner' && (is_owner || m.role === 'member')
            return (
              <li key={m.device_id} className="flex items-center gap-3 px-3 py-2">
                <span className="relative">
                  <Avatar src={m.avatar} name={m.nickname} size={36} />
                  <span
                    className={cn(
                      'absolute -right-0.5 -bottom-0.5 size-3 rounded-full ring-2 ring-popover',
                      m.status === 'connected' || m.status === 'self' ? 'bg-success' : m.status === 'online' ? 'bg-primary' : 'bg-muted-foreground/50',
                    )}
                    aria-hidden="true"
                  />
                </span>
                <span className="flex min-w-0 flex-1 flex-col leading-tight">
                  <span className="flex items-center gap-1.5 truncate font-medium">
                    {m.nickname}
                    {m.role !== 'member' && (
                      <span className="inline-flex items-center gap-1 rounded-full bg-accent px-1.5 text-[10px] font-semibold text-accent-foreground">
                        {m.role === 'owner' ? <Crown className="size-2.5" aria-hidden="true" /> : <Shield className="size-2.5" aria-hidden="true" />}
                        {ROLE_LABEL[m.role]}
                      </span>
                    )}
                  </span>
                  <span className="truncate text-xs text-muted-foreground">
                    {m.device_name} · {m.ip || '—'} · {STATUS_LABEL[m.status] ?? m.status}
                  </span>
                </span>
                <div className="flex shrink-0 gap-1">
                  {is_owner && !m.is_me && m.role !== 'owner' && (
                    <button
                      type="button"
                      className="ui-btn ui-btn-ghost size-8 px-0"
                      title={m.role === 'admin' ? 'Снять права администратора' : 'Назначить администратором'}
                      aria-label={m.role === 'admin' ? `Снять права администратора с ${m.nickname}` : `Назначить ${m.nickname} администратором`}
                      onClick={() => run(() => api.setMemberRole(chat.id, m.device_id, m.role === 'admin' ? 'member' : 'admin'))}
                    >
                      {m.role === 'admin' ? <ShieldOff className="size-4" aria-hidden="true" /> : <Shield className="size-4" aria-hidden="true" />}
                    </button>
                  )}
                  {canRemove && (
                    <button
                      type="button"
                      className="ui-btn ui-btn-ghost size-8 px-0 text-destructive"
                      title="Удалить из группы"
                      aria-label={`Удалить ${m.nickname} из группы`}
                      onClick={() => run(() => api.removeGroupMember(chat.id, m.device_id), `${m.nickname} удалён(а) из группы`)}
                    >
                      <UserMinus className="size-4" aria-hidden="true" />
                    </button>
                  )}
                </div>
              </li>
            )
          })}
        </ul>
      </div>

      <div className="flex flex-wrap justify-between gap-2 border-t border-border pt-4">
        {!chat.left && (
          <button
            type="button"
            className="ui-btn ui-btn-danger"
            onClick={() =>
              run(() => api.leaveGroup(chat.id), 'Вы покинули группу').then(() => {
                onClose()
                onLeft()
              })
            }
          >
            <LogOut className="size-3.5" aria-hidden="true" />
            Покинуть группу
          </button>
        )}
        <button
          type="button"
          className="ui-btn"
          onClick={() =>
            run(() => api.deleteChat(chat.id), 'Локальная копия чата удалена').then(() => {
              onClose()
              onLeft()
            })
          }
        >
          <Trash2 className="size-3.5" aria-hidden="true" />
          Удалить у себя
        </button>
      </div>
    </Dialog>
  )
}
