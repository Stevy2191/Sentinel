import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { cx } from '../ui'

const LEVELS = { critical: ['✕ ', 'text-crit'], warning: ['▲ ', 'text-warn'] } as Record<string, [string, string]>

/** One number; it opens the tab with the rest. */
export function GlanceTile({ name, to, value, state = '', children }: { name: string; to: string; value: string; state?: string; children: ReactNode }) {
  const [mark, color] = LEVELS[state] ?? ['', '']
  return (
    <li className="min-w-0">
      <Link to={`?tab=${to}`} replace className="block h-full rounded-lg border border-surface bg-surface light-edge px-4 py-3.5 hover:border-brand sm:px-5">
        <span className="block text-sm text-muted">{name}</span>
        <span className={cx('block text-xl font-semibold tabular-nums sm:text-2xl', color)}>
          <span aria-hidden>{mark}</span>
          {value}
        </span>
        <span className="block text-sm text-muted">{children}</span>
      </Link>
    </li>
  )
}
