'use client'

import { Apple, Monitor, Server, Terminal } from 'lucide-react'
import type { PeerStatus, TransferStatus } from '@/lib/types'
import { cn } from '@/lib/utils'

const AVATAR_TONES = [
  'bg-primary/15 text-primary',
  'bg-success/15 text-success',
  'bg-warning/15 text-warning',
  'bg-destructive/15 text-destructive',
]

export function Avatar({
  src,
  name,
  size = 32,
  className,
}: {
  src: string | null | undefined
  name: string
  size?: number
  className?: string
}) {
  const initials =
    name
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((w) => w[0]?.toUpperCase())
      .join('') || '?'
  const tone = AVATAR_TONES[[...name].reduce((s, c) => s + c.charCodeAt(0), 0) % AVATAR_TONES.length]
  const style = { width: size, height: size }
  if (src) {
    return (
      // eslint-disable-next-line @next/next/no-img-element -- avatars are local data URLs
      <img
        src={src}
        alt={`Аватар ${name}`}
        style={style}
        className={cn('shrink-0 rounded-full object-cover ring-1 ring-border', className)}
      />
    )
  }
  return (
    <span
      aria-hidden="true"
      style={{ ...style, fontSize: Math.max(10, size * 0.38) }}
      className={cn('inline-flex shrink-0 items-center justify-center rounded-full font-semibold', tone, className)}
    >
      {initials}
    </span>
  )
}

export function OsLabel({ os, className }: { os: string; className?: string }) {
  const lower = os.toLowerCase()
  const Icon =
    lower.includes('mac') || lower.includes('ios')
      ? Apple
      : lower.includes('windows')
        ? Monitor
        : lower.includes('debian') || lower.includes('server')
          ? Server
          : Terminal
  return (
    <span className={cn('inline-flex items-center gap-1.5 whitespace-nowrap', className)}>
      <Icon className="size-3.5 text-muted-foreground" aria-hidden="true" />
      {os || 'Неизвестно'}
    </span>
  )
}

const TONE = {
  success: 'bg-success/12 text-success',
  primary: 'bg-primary/12 text-primary',
  warning: 'bg-warning/12 text-warning',
  danger: 'bg-destructive/12 text-destructive',
  neutral: 'bg-muted text-muted-foreground',
} as const

function Pill({ tone, dot, children }: { tone: keyof typeof TONE; dot?: boolean; children: React.ReactNode }) {
  return (
    <span
      className={cn(
        'inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium whitespace-nowrap',
        TONE[tone],
      )}
    >
      {dot && <span className="size-1.5 rounded-full bg-current" aria-hidden="true" />}
      {children}
    </span>
  )
}

const PEER_STATUS: Record<PeerStatus, { label: string; tone: keyof typeof TONE }> = {
  connected: { label: 'Подключён', tone: 'success' },
  online: { label: 'В сети', tone: 'primary' },
  connecting: { label: 'Подключение…', tone: 'warning' },
  pending: { label: 'Ожидает ответа', tone: 'warning' },
  offline: { label: 'Не в сети', tone: 'neutral' },
}

export function PeerStatusBadge({ status }: { status: PeerStatus }) {
  const s = PEER_STATUS[status] ?? PEER_STATUS.offline
  return (
    <Pill tone={s.tone} dot>
      {s.label}
    </Pill>
  )
}

const TRANSFER_STATUS: Record<TransferStatus, { label: string; tone: keyof typeof TONE }> = {
  pending: { label: 'Ожидает решения', tone: 'warning' },
  waiting: { label: 'Ждём получателя', tone: 'warning' },
  accepted: { label: 'Принято', tone: 'primary' },
  active: { label: 'Передача', tone: 'primary' },
  completed: { label: 'Завершено', tone: 'success' },
  rejected: { label: 'Отклонено', tone: 'danger' },
  cancelled: { label: 'Отменено', tone: 'neutral' },
  failed: { label: 'Ошибка', tone: 'danger' },
}

export const TRANSFER_STATUS_OPTIONS = Object.entries(TRANSFER_STATUS).map(([value, v]) => ({ value, label: v.label }))

export function TransferStatusBadge({ status }: { status: TransferStatus }) {
  const s = TRANSFER_STATUS[status] ?? TRANSFER_STATUS.failed
  return <Pill tone={s.tone}>{s.label}</Pill>
}

export function ProgressBar({ value, className }: { value: number; className?: string }) {
  return (
    <div
      role="progressbar"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(value)}
      className={cn('h-2 w-full overflow-hidden rounded-full bg-muted', className)}
    >
      <div className="h-full rounded-full bg-primary transition-[width] duration-300" style={{ width: `${value}%` }} />
    </div>
  )
}

export function Section({
  title,
  description,
  actions,
  children,
  className,
}: {
  title: React.ReactNode
  description?: React.ReactNode
  actions?: React.ReactNode
  children: React.ReactNode
  className?: string
}) {
  return (
    <section className={cn('ui-fieldset', className)}>
      <div className="ui-legend flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-col gap-0.5">
          <h2 className="text-sm font-semibold">{title}</h2>
          {description && <p className="text-xs font-normal text-muted-foreground">{description}</p>}
        </div>
        {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
      </div>
      {children}
    </section>
  )
}

export function SegmentedControl<T extends string>({
  value,
  onChange,
  options,
  label,
}: {
  value: T
  onChange: (v: T) => void
  options: { value: T; label: string }[]
  label: string
}) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex rounded-lg bg-muted p-1">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          onClick={() => onChange(o.value)}
          className={cn(
            'rounded-md px-3 py-1 text-xs font-medium transition-colors',
            value === o.value ? 'bg-card text-foreground shadow-xs' : 'text-muted-foreground hover:text-foreground',
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

export function EmptyState({ icon: Icon, title, children }: { icon: typeof Monitor; title: string; children?: React.ReactNode }) {
  return (
    <div className="flex flex-col items-center gap-2 px-6 py-12 text-center">
      <span className="flex size-11 items-center justify-center rounded-full bg-muted text-muted-foreground">
        <Icon className="size-5" aria-hidden="true" />
      </span>
      <p className="font-medium">{title}</p>
      {children && <p className="max-w-md text-pretty text-xs leading-relaxed text-muted-foreground">{children}</p>}
    </div>
  )
}

export function EmptyRow({ colSpan, children }: { colSpan: number; children: React.ReactNode }) {
  return (
    <tr>
      <td colSpan={colSpan} className="py-10 text-center text-muted-foreground">
        {children}
      </td>
    </tr>
  )
}
