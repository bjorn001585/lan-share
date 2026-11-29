'use client'

import { CheckCircle2, CircleAlert, Info, X } from 'lucide-react'
import { createContext, useCallback, useContext, useState } from 'react'
import { cn } from '@/lib/utils'

type Kind = 'success' | 'error' | 'info'
interface Notice {
  id: number
  kind: Kind
  text: string
}

const NotifyContext = createContext<(kind: Kind, text: string) => void>(() => {})

export const useNotify = () => useContext(NotifyContext)

let nextId = 1

export function NotifyProvider({ children }: { children: React.ReactNode }) {
  const [notices, setNotices] = useState<Notice[]>([])

  const dismiss = useCallback((id: number) => setNotices((n) => n.filter((x) => x.id !== id)), [])

  const notify = useCallback(
    (kind: Kind, text: string) => {
      const id = nextId++
      setNotices((n) => [...n.slice(-4), { id, kind, text }])
      setTimeout(() => dismiss(id), kind === 'error' ? 7000 : 4000)
    },
    [dismiss],
  )

  return (
    <NotifyContext.Provider value={notify}>
      {children}
      <div aria-live="polite" className="pointer-events-none fixed right-3 bottom-10 z-50 flex w-[calc(100vw-1.5rem)] flex-col gap-2 sm:w-80">
        {notices.map((n) => {
          const Icon = n.kind === 'success' ? CheckCircle2 : n.kind === 'error' ? CircleAlert : Info
          return (
            <div
              key={n.id}
              role={n.kind === 'error' ? 'alert' : 'status'}
              className={cn(
                'pointer-events-auto flex items-start gap-2 rounded-lg border bg-card px-3 py-2 text-sm shadow-md animate-in fade-in slide-in-from-bottom-2',
                n.kind === 'success' && 'border-success',
                n.kind === 'error' && 'border-destructive',
                n.kind === 'info' && 'border-primary',
              )}
            >
              <Icon
                className={cn(
                  'mt-0.5 size-4 shrink-0',
                  n.kind === 'success' && 'text-success',
                  n.kind === 'error' && 'text-destructive',
                  n.kind === 'info' && 'text-primary',
                )}
                aria-hidden="true"
              />
              <p className="flex-1 text-pretty leading-relaxed">{n.text}</p>
              <button
                type="button"
                onClick={() => dismiss(n.id)}
                className="text-muted-foreground hover:text-foreground"
                aria-label="Закрыть уведомление"
              >
                <X className="size-4" />
              </button>
            </div>
          )
        })}
      </div>
    </NotifyContext.Provider>
  )
}
