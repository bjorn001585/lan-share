'use client'

import { ArrowLeft, Bell, BellOff, ImagePlus, Info, Loader2, Paperclip, SendHorizontal, Users } from 'lucide-react'
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useSWRConfig } from 'swr'
import { KEYS, messagesKey, useChatDetail, useChatMessages, useTransfers } from '@/hooks/use-lanshare'
import { api, errorMessage, isInlineMedia, isTauri, pickFiles, pickMedia, resolveMediaFile } from '@/lib/api'
import type { ChatView, MessageView } from '@/lib/types'
import { cn } from '@/lib/utils'
import { ChatMessage } from './chat-message'
import { Dialog, GroupInfoPanel } from './group-dialogs'
import { useNotify } from './notify'
import { Avatar } from './primitives'

const dayLabel = (ts: number) => {
  const d = new Date(ts)
  const today = new Date()
  const yesterday = new Date(Date.now() - 86_400_000)
  if (d.toDateString() === today.toDateString()) return 'Сегодня'
  if (d.toDateString() === yesterday.toDateString()) return 'Вчера'
  return d.toLocaleDateString('ru-RU', { day: 'numeric', month: 'long' })
}

const STATUS_TEXT: Record<string, string> = { connected: 'подключён', online: 'в сети, не подключён', offline: 'не в сети' }

function subtitle(chat: ChatView) {
  if (chat.kind === 'group') return `${chat.member_count} участников · ${chat.online_count} в сети`
  return STATUS_TEXT[chat.peer_status] ?? chat.peer_status
}

export function ChatConversation({ chat, onBack, onClosed }: { chat: ChatView; onBack: () => void; onClosed: () => void }) {
  const { data: messages } = useChatMessages(chat.id)
  const { data: detail } = useChatDetail(chat.kind === 'group' ? chat.id : null)
  const { data: transfers } = useTransfers()
  const { mutate } = useSWRConfig()
  const notify = useNotify()
  const [text, setText] = useState('')
  const [sending, setSending] = useState(false)
  const [showInfo, setShowInfo] = useState(false)
  const [lightbox, setLightbox] = useState<string | null>(null)
  const scrollRef = useRef<HTMLDivElement>(null)
  const stickToBottom = useRef(true)

  useEffect(() => {
    api.setActiveChat(chat.id).then(() => mutate(KEYS.chats))
    return () => {
      api.setActiveChat(null)
    }
  }, [chat.id, mutate])

  useLayoutEffect(() => {
    const el = scrollRef.current
    if (el && stickToBottom.current) el.scrollTop = el.scrollHeight
  }, [messages])

  useEffect(() => {
    stickToBottom.current = true
  }, [chat.id])

  const refresh = () => Promise.all([mutate(messagesKey(chat.id)), mutate(KEYS.chats), mutate(KEYS.transfers)])

  async function run(fn: () => Promise<unknown>) {
    setSending(true)
    try {
      stickToBottom.current = true
      await fn()
      await refresh()
    } catch (err) {
      notify('error', errorMessage(err))
    } finally {
      setSending(false)
    }
  }

  async function sendText() {
    const body = text.trim()
    if (!body || sending) return
    setText('')
    await run(() => api.sendChatText(chat.id, body))
  }

  async function sendMedia(file: File | null) {
    if (!file) return
    let dataUrl: string
    try {
      dataUrl = await resolveMediaFile(file)
    } catch (err) {
      notify('error', errorMessage(err))
      return
    }
    await run(() => api.sendChatImage(chat.id, dataUrl, text.trim() || undefined).then(() => setText('')))
  }

  async function attachFiles() {
    const paths = await pickFiles()
    if (!paths.length) {
      if (!isTauri()) await run(() => api.sendChatFiles(chat.id, ['Демо-документ.pdf']))
      return
    }
    await run(() => api.sendChatFiles(chat.id, paths))
  }

  async function respondFile(m: MessageView, accept: boolean) {
    try {
      await api.respondChatFile(chat.id, m.id, accept)
      await refresh()
    } catch (err) {
      notify('error', errorMessage(err))
    }
  }

  function onPaste(e: React.ClipboardEvent) {
    const file = [...e.clipboardData.files].find(isInlineMedia)
    if (!file) return
    e.preventDefault()
    sendMedia(file)
  }

  const list = messages ?? []
  const disabledReason = chat.left
    ? 'Вы больше не участник этой группы'
    : !chat.can_post
      ? 'Сначала подключитесь и сверьте код устройства.'
      : null

  return (
    <section className="flex min-h-0 min-w-0 flex-1 flex-col" aria-label={`Чат: ${chat.name}`}>
      <header className="flex items-center gap-3 border-b border-border px-4 py-3">
        <button type="button" className="ui-btn ui-btn-ghost size-8 px-0 lg:hidden" onClick={onBack} aria-label="Назад к списку чатов">
          <ArrowLeft className="size-4" aria-hidden="true" />
        </button>
        <Avatar src={chat.avatar} name={chat.name} size={40} />
        <div className="flex min-w-0 flex-1 flex-col leading-tight">
          <span className="flex items-center gap-1.5 truncate font-semibold">
            {chat.kind === 'group' && <Users className="size-3.5 text-muted-foreground" aria-hidden="true" />}
            {chat.name}
          </span>
          <span className={cn('truncate text-xs', chat.peer_status === 'connected' ? 'text-success' : 'text-muted-foreground')}>
            {subtitle(chat)}
            {isTauri() && chat.can_post && (chat.kind === 'direct' && chat.peer_status !== 'connected' ? ' · Отправим при синхронизации' : ' · Защищённый канал')}
          </span>
        </div>
        <button
          type="button"
          className="ui-btn ui-btn-ghost size-8 px-0"
          onClick={async () => {
            await api.setChatMuted(chat.id, !chat.muted)
            mutate(KEYS.chats)
          }}
          aria-label={chat.muted ? 'Включить уведомления чата' : 'Отключить уведомления чата'}
          title={chat.muted ? 'Включить уведомления' : 'Без звука'}
        >
          {chat.muted ? <BellOff className="size-4" aria-hidden="true" /> : <Bell className="size-4" aria-hidden="true" />}
        </button>
        {chat.kind === 'group' && (
          <button type="button" className="ui-btn ui-btn-ghost size-8 px-0" onClick={() => setShowInfo(true)} aria-label="Информация о группе">
            <Info className="size-4" aria-hidden="true" />
          </button>
        )}
      </header>

      <div
        ref={scrollRef}
        onScroll={(e) => {
          const el = e.currentTarget
          stickToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80
        }}
        className="flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto bg-background/60 px-4 py-4"
      >
        {!messages && (
          <div className="flex flex-1 items-center justify-center text-muted-foreground">
            <Loader2 className="size-5 animate-spin" aria-label="Загрузка сообщений" />
          </div>
        )}
        {messages && list.length === 0 && (
          <p className="m-auto max-w-xs text-center text-xs leading-relaxed text-muted-foreground">
            Сообщений пока нет. Они хранятся только на устройствах участников и синхронизируются при подключении.
          </p>
        )}
        {list.map((m, i) => {
          const prev = list[i - 1]
          const newDay = !prev || new Date(prev.created_at).toDateString() !== new Date(m.created_at).toDateString()
          const showAuthor =
            newDay || !prev || prev.author_id !== m.author_id || prev.kind === 'system' || m.created_at - prev.created_at > 5 * 60_000
          return (
            <Fragment key={m.id}>
              {newDay && (
                <div className="sticky top-0 z-10 flex justify-center py-2">
                  <span className="rounded-full bg-card px-3 py-1 text-xs font-medium text-muted-foreground shadow-xs ring-1 ring-border">
                    {dayLabel(m.created_at)}
                  </span>
                </div>
              )}
              <ChatMessage
                m={m}
                showAuthor={showAuthor}
                isGroup={chat.kind === 'group'}
                transfers={(transfers ?? []).filter((t) => t.chat_msg_id === m.id)}
                onRespondFile={respondFile}
                onOpenFile={(path, reveal) => api.openPath(path, reveal).catch((err) => notify('error', errorMessage(err)))}
                onOpenImage={setLightbox}
              />
            </Fragment>
          )
        })}
      </div>

      {disabledReason ? (
        <p className="border-t border-border bg-muted/50 px-4 py-4 text-center text-xs text-muted-foreground">{disabledReason}</p>
      ) : (
        <form
          className="flex items-end gap-2 border-t border-border p-3"
          onSubmit={(e) => {
            e.preventDefault()
            sendText()
          }}
        >
          <button type="button" className="ui-btn ui-btn-ghost size-9 px-0" onClick={attachFiles} aria-label="Прикрепить файл" title="Файл — участники смогут принять или отказаться">
            <Paperclip className="size-4" aria-hidden="true" />
          </button>
          <button type="button" className="ui-btn ui-btn-ghost size-9 px-0" onClick={async () => sendMedia(await pickMedia())} aria-label="Отправить изображение, GIF, видео или аудио" title="Картинка, GIF, видео или аудио — сразу видно всем в чате">
            <ImagePlus className="size-4" aria-hidden="true" />
          </button>
          <label className="sr-only" htmlFor="chat-input">
            Сообщение
          </label>
          <textarea
            id="chat-input"
            rows={1}
            value={text}
            onChange={(e) => setText(e.target.value)}
            onPaste={onPaste}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.shiftKey) return
              if (e.nativeEvent.isComposing || e.keyCode === 229) return
              e.preventDefault()
              sendText()
            }}
            placeholder="Сообщение… (Enter — отправить, Shift+Enter — новая строка)"
            className="ui-input max-h-40 min-h-9 min-w-0 flex-1 resize-none py-2 leading-relaxed field-sizing-content"
          />
          <button type="submit" className="ui-btn ui-btn-primary size-9 px-0" disabled={!text.trim() || sending} aria-label="Отправить">
            <SendHorizontal className="size-4" aria-hidden="true" />
          </button>
        </form>
      )}

      {showInfo && detail && <GroupInfoPanel detail={detail} onClose={() => setShowInfo(false)} onLeft={onClosed} />}
      {lightbox && (
        <Dialog title="Изображение" onClose={() => setLightbox(null)} wide>
          {/* eslint-disable-next-line @next/next/no-img-element -- chat images are local data URLs */}
          <img src={lightbox} alt="Изображение из чата" className="max-h-[70dvh] w-full rounded-lg object-contain" />
        </Dialog>
      )}
    </section>
  )
}
