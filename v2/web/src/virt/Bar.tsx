import { cx } from '../ui'

interface BarProps {
  /** `null`: not known. */
  percent: number | null
  /** That of its check, if something watches it. */
  state?: string | null
  /** Beside the number, such as "of 64 GB". */
  children?: React.ReactNode
}

const FILL = { warning: 'bg-warn', critical: 'bg-crit' } as Record<string, string>
const TEXT = { warning: 'text-warn', critical: 'text-crit' } as Record<string, string>

/** How much of something is used. The color is that of its check. */
export function Bar({ percent, state, children }: BarProps) {
  if (percent === null) return <span className="text-muted">—</span>
  const s = state ?? ''
  return (
    <span className="flex items-center gap-2.5">
      <span aria-hidden className="h-2 w-16 shrink-0 overflow-hidden rounded-full bg-raised">
        <span className={cx('block h-full rounded-full', FILL[s] ?? 'bg-brand')} style={{ width: `${Math.min(100, percent)}%` }} />
      </span>
      <span className={cx('whitespace-nowrap tabular-nums', TEXT[s])}>
        {TEXT[s] && <span aria-hidden>{s === 'critical' ? '✕ ' : '▲ '}</span>}
        {Math.round(percent)}%
      </span>
      {children && <span className="whitespace-nowrap text-muted">{children}</span>}
    </span>
  )
}
