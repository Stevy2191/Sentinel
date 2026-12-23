// Between moments and the text of <input type="datetime-local">, in the time
// zone the pages show rather than this computer's.

function wall(at: number, zone: string): number {
  const parts = new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' }).formatToParts(at)
  const n = (type: string) => Number(parts.find((p) => p.type === type)?.value)
  return Date.UTC(n('year'), n('month') - 1, n('day'), n('hour'), n('minute'), n('second'))
}

/** "2027-01-31T17:00" in `zone`, for a moment from the API. */
export function toZoned(iso: string, zone: string): string {
  const at = Date.parse(iso)
  return Number.isNaN(at) ? '' : new Date(wall(at, zone)).toISOString().slice(0, 16)
}

/** The moment `text` means in `zone`; null when it is no time. A time that
 * daylight saving skips lands just after the change. */
export function fromZoned(text: string, zone: string): string | null {
  const asUtc = Date.parse(`${text}Z`)
  if (Number.isNaN(asUtc)) return null
  let at = asUtc - (wall(asUtc, zone) - asUtc)
  at = asUtc - (wall(at, zone) - at)
  return new Date(at).toISOString()
}
