import { cx } from '../ui'
import type { ServiceCounts as Counts } from './types'
import { SERVICE_STATES, TONES } from './states'

const BAD = ['critical', 'warning', 'unknown'] as const

/** "1 critical of 12", or "12 OK". */
export function ServiceCounts({ of }: { of: Counts }) {
  const bad = BAD.filter((s) => of[s] > 0)
  if (of.total === 0) return <span className="text-muted">None</span>
  return (
    <span className="inline-flex items-center gap-1.5 text-muted">
      {bad.map((s) => (
        <span key={s} className={cx('whitespace-nowrap rounded px-1.5 py-0.5 text-[13px] font-medium', TONES[SERVICE_STATES[s].tone])}>
          {of[s]} {SERVICE_STATES[s].name.toLowerCase()}
        </span>
      ))}
      <span className="whitespace-nowrap">
        {bad.length > 0 ? `of ${of.total}` : of.pending === of.total ? `${of.total} pending` : of.pending > 0 ? `${of.total - of.pending} OK, ${of.pending} pending` : `${of.total} OK`}
      </span>
    </span>
  )
}
