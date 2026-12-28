import { cx } from '../ui'
import { SPANS } from './spans'

/** Buttons for how far back a graph goes. */
export function SpanPicker({ hours, onChange, spans = SPANS }: { hours: number | null; onChange: (hours: number) => void; spans?: typeof SPANS }) {
  return (
    <div role="group" aria-label="How far back" className="flex flex-wrap gap-1">
      {spans.map((s) => (
        <button
          key={s.hours}
          type="button"
          aria-pressed={s.hours === hours}
          title={`The ${s.name}`}
          onClick={() => onChange(s.hours)}
          className={cx('h-8 rounded-md px-2.5 text-sm sm:px-3', s.hours === hours ? 'bg-primary text-on-primary' : 'border border-line bg-raised hover:bg-raised/70')}
        >
          {s.label}
        </button>
      ))}
    </div>
  )
}
