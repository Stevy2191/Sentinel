import { Time } from '../time/Time'
import { formatTime } from '../time/format'
import { useTimeZone } from '../time/useTimeZone'
import { endOf, type Downtime } from './downtime'

/** "Dec 12, 07:00 – 09:00"; the end has its date when that is another day. */
export function When({ of }: { of: Downtime }) {
  const zone = useTimeZone()
  const day = (at: string) => formatTime(new Date(at), zone, 'date')
  const end = endOf(of)
  return (
    <>
      <Time at={of.starts_at} /> – <Time at={end} style={day(of.starts_at) === day(end) ? 'clock' : 'short'} />
    </>
  )
}
