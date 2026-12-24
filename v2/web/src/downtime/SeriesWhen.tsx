import { Time } from '../time/Time'
import { useTimeZone } from '../time/useTimeZone'
import { repeatText, type Series } from './series'

/** "Monthly, 2nd Tue 22:00 – 02:00", and when that is next. */
export function SeriesWhen({ of: s, next }: { of: Series; next?: boolean }) {
  const zone = useTimeZone()
  return (
    <>
      <span aria-hidden>↻</span> {repeatText(s)}{' '}
      <span className="whitespace-nowrap tabular-nums">
        {s.from} – {s.to}
      </span>
      {s.time_zone !== zone && <span className="text-muted"> {s.time_zone.replaceAll('_', ' ')}</span>}
      {next && s.next && (
        <span className="block text-xs text-muted">
          Next <Time at={s.next.starts_at} />
        </span>
      )}
    </>
  )
}
