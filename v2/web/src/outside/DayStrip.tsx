import type { Piece } from './outside'

const COLOR = { OK: 'bg-ok', WARNING: 'bg-warn', CRITICAL: 'bg-crit', UNKNOWN: 'bg-unknown' }

const minutes = (s: number) => (s >= 5400 ? `${(s / 3600).toFixed(1).replace('.0', '')} h` : `${Math.max(1, Math.round(s / 60))} min`)

/** The last 24 hours in one line. */
export function DayStrip({ name, day }: { name: string; day: Piece[] }) {
  const from = day[0]?.from ?? 0
  const whole = Math.max(1, (day.at(-1)?.to ?? 1) - from)
  const bad = day.filter((p) => p.state === 'WARNING' || p.state === 'CRITICAL').reduce((n, p) => n + p.to - p.from, 0)
  const known = day.some((p) => p.state !== null)
  const words = !known ? 'nothing checked' : bad > 0 ? `trouble for ${minutes(bad)}` : 'no trouble'
  return (
    <div role="img" aria-label={`${name}, last 24 hours: ${words}`} title={`Last 24 hours: ${words}`} className="flex h-3.5 w-full min-w-24 overflow-hidden rounded bg-raised">
      {day.map((p) => (
        <span key={p.from} className={p.state ? COLOR[p.state] : undefined} style={{ width: `${((p.to - p.from) / whole) * 100}%`, minWidth: p.state && p.state !== 'OK' ? 2 : undefined }} />
      ))}
    </div>
  )
}
