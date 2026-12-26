import { Link } from 'react-router'
import { TONES } from '../status/states'
import { cx } from '../ui'
import { WORST_FIRST, useOpenCounts } from './problems'

const SHOWN = WORST_FIRST.filter((s) => s.value !== 'information')
const isBad = (severity: string) => severity === 'disaster' || severity === 'high'

/** In the top bar: how many problems of our own are open, by severity,
 * planned work left out. Not there when nothing is wrong. */
export function OpenCounts() {
  const counts = useOpenCounts().data?.own
  const parts = SHOWN.flatMap((s) => {
    const n = counts?.[s.value] ?? 0
    return n > 0 ? [{ ...s, n, word: s.label.toLowerCase() }] : []
  })
  if (parts.length === 0) return null
  return (
    <Link
      to="/problems"
      aria-label={`Open problems: ${parts.map((p) => `${p.n} ${p.word}`).join(', ')}`}
      className={cx('hidden items-center gap-3 whitespace-nowrap rounded-full px-3 py-1 text-sm font-semibold tabular-nums hover:brightness-125 md:flex', TONES[parts.some((p) => isBad(p.value)) ? 'crit' : 'warn'])}
    >
      {parts.map((p) => (
        <span key={p.value} title={`${p.n} ${p.word}`}>
          <span aria-hidden>{isBad(p.value) ? '✕' : '▲'}</span> {p.n.toLocaleString('en-US')}
          <span className="hidden lg:inline"> {p.word}</span>
        </span>
      ))}
    </Link>
  )
}

/** Beside "Problems" and "Outside services" in the page list. */
export function OpenBadge({ outside = false }: { outside?: boolean }) {
  const counts = useOpenCounts().data
  const n = outside ? (counts?.outside ?? 0) : Object.values(counts?.own ?? {}).reduce((a, b) => a + b, 0)
  if (n === 0) return null
  return (
    <span className={cx('rounded-full border bg-bg px-1.5 text-xs font-semibold leading-[1.125rem] tabular-nums', outside ? 'border-warn/40 text-warn' : 'border-crit/40 text-crit')}>
      {n.toLocaleString('en-US')}
      <span className="sr-only"> open</span>
    </span>
  )
}
