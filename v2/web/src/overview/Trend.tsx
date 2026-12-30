import { yTicks } from '../status/scale'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { Card, cx } from '../ui'
import { LAYERS, layer, total, type TrendStep } from './figures'

const SPANS = [
  { hours: 24, label: '24 h', name: 'last 24 hours' },
  { hours: 168, label: '7 d', name: 'last 7 days' },
  { hours: 720, label: '30 d', name: 'last 30 days' },
]

interface TrendProps {
  steps: TrendStep[]
  hours: number
  onHours: (hours: number) => void
}

/** How many problems were open, one bar for each hour, 6 hours or day, with
 * a dot where people were told. */
export function Trend({ steps, hours, onHours }: TrendProps) {
  return (
    <Card
      title="Open problems"
      className="flex h-full flex-col"
      detail={SPANS.find((s) => s.hours === hours)?.name}
      actions={
        <div role="group" aria-label="How far back" className="flex gap-1">
          {SPANS.map((s) => (
            <button
              key={s.hours}
              type="button"
              aria-pressed={s.hours === hours}
              title={`The ${s.name}`}
              onClick={() => onHours(s.hours)}
              className={cx('h-8 rounded-md px-3 text-sm', s.hours === hours ? 'bg-raised font-medium text-fg' : 'text-muted hover:bg-raised hover:text-fg')}
            >
              {s.label}
            </button>
          ))}
        </div>
      }
    >
      <TrendChart steps={steps} hours={hours} />
    </Card>
  )
}

/** The chart alone; it fills a flex column. */
export function TrendChart({ steps, hours }: Omit<TrendProps, 'onHours'>) {
  const zone = useTimeZone()
  const when = (at: string) => formatTime(new Date(at), zone, hours === 24 ? 'clock' : hours === 168 ? 'short' : 'monthday')
  const ticks = yTicks(0, Math.max(4, ...steps.map((s) => total(s.problems)))).filter(Number.isInteger)
  const top = ticks.at(-1) ?? 1
  const shown = LAYERS.filter((l) => steps.some((s) => layer(s, l.of) > 0))
  const told = steps.some((s) => s.alerts > 0)
  return (
    <>
      <div className="relative ml-8 mt-4 min-h-28 grow">
        {ticks.map((t) => (
          <div key={t} aria-hidden className="absolute inset-x-0 border-t border-line/50" style={{ bottom: `${(100 * t) / top}%` }}>
            <span className="absolute -left-8 -top-2 w-6 text-right text-xs tabular-nums text-muted">{t}</span>
          </div>
        ))}
        <ol aria-label="Open problems over time" className="absolute inset-0 flex items-end">
          {steps.map((s) => {
            const parts = LAYERS.map((l) => ({ ...l, n: layer(s, l.of) })).filter((l) => l.n > 0)
            const text = `${when(s.at)}: ${parts.map((l) => `${l.n} ${l.name}`).join(', ') || 'none'}${s.alerts > 0 ? `; ${s.alerts} ${s.alerts === 1 ? 'alert' : 'alerts'} sent` : ''}`
            return (
              <li key={s.at} title={text} className="relative flex h-full min-w-0 flex-1 flex-col-reverse gap-px px-px hover:bg-raised/60 sm:px-0.5">
                <span className="sr-only">{text}</span>
                {parts.map((l) => (
                  <span key={l.name} aria-hidden className={l.bar} style={{ height: `${(100 * l.n) / top}%` }} />
                ))}
                {s.alerts > 0 && <span aria-hidden className="absolute left-1/2 h-1.5 w-1.5 -translate-x-1/2 rounded-full bg-fg" style={{ bottom: `calc(${(100 * total(s.problems)) / top}% + 5px)` }} />}
              </li>
            )
          })}
        </ol>
      </div>
      <div aria-hidden className="ml-8 mt-1 flex justify-between text-xs text-muted">
        <span>{steps[0] && when(steps[0].at)}</span>
        <span>{steps[steps.length >> 1] && when(steps[steps.length >> 1]?.at ?? '')}</span>
        <span>now</span>
      </div>
      {(shown.length > 0 || told) && (
        <p aria-hidden className="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-sm text-muted">
          {shown.map((l) => (
            <span key={l.name} className="flex items-center gap-1.5">
              <span className={cx('h-2.5 w-2.5 rounded-sm', l.bar)} />
              {l.name}
            </span>
          ))}
          {told && (
            <span className="flex items-center gap-1.5">
              <span className="h-1.5 w-1.5 rounded-full bg-fg" />
              alerts sent
            </span>
          )}
        </p>
      )}
    </>
  )
}
