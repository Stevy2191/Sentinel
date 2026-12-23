// Every time in the UI goes through here, in one time zone (#48).

export type TimeStyle = 'short' | 'full' | 'date' | 'monthday' | 'clock'

const OPTIONS: Record<TimeStyle, Intl.DateTimeFormatOptions> = {
  short: { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' },
  full: { year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' },
  date: { year: 'numeric', month: 'short', day: 'numeric' },
  monthday: { month: 'short', day: 'numeric' },
  clock: { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' },
}

const cache = new Map<string, Intl.DateTimeFormat>()

function formatter(style: TimeStyle, zone: string): Intl.DateTimeFormat {
  const key = `${style}|${zone}`
  let f = cache.get(key)
  if (!f) {
    f = new Intl.DateTimeFormat('en-US', { ...OPTIONS[style], timeZone: zone })
    cache.set(key, f)
  }
  return f
}

export function isTimeZone(zone: string): boolean {
  try {
    new Intl.DateTimeFormat('en-US', { timeZone: zone })
    return true
  } catch {
    return false
  }
}

/** The zone to show: the user's choice, else the server's, else this computer's. */
export function pickZone(...candidates: Array<string | null | undefined>): string {
  for (const c of candidates) if (c && isTimeZone(c)) return c
  return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'
}

export function formatTime(at: Date, zone: string, style: TimeStyle = 'short'): string {
  return formatter(style, zone).format(at)
}

/** Today's times need no date; older ones need no time. */
export const dayStyle = (at: Date, now: Date, zone: string): TimeStyle => (formatTime(at, zone, 'date') === formatTime(now, zone, 'date') ? 'clock' : at.getTime() > now.getTime() - 300 * 86_400_000 ? 'monthday' : 'date')

/** "12 min ago", "in 3 h", "just now". */
export function relative(at: Date, now: Date): string {
  const s = Math.round((now.getTime() - at.getTime()) / 1000)
  const abs = Math.abs(s)
  if (abs < 45) return s >= 0 ? 'just now' : 'in a moment'
  const text =
    abs < 3570 ? `${Math.max(1, Math.round(abs / 60))} min`
    : abs < 86_400 ? `${Math.round(abs / 3600)} h`
    : `${Math.round(abs / 86_400)} d`
  return s >= 0 ? `${text} ago` : `in ${text}`
}

/** The hover text: UTC and how long ago. */
export function timeTitle(at: Date, now: Date): string {
  return `${formatTime(at, 'UTC', 'full')} UTC · ${relative(at, now)}`
}

/** "12 min", "3 h 10 min", "1 d 3 h": the two largest parts. */
export function lasted(ms: number): string {
  const min = Math.max(0, Math.floor(ms / 60_000))
  if (min < 1) return 'under 1 min'
  const [d, h, m] = [Math.floor(min / 1440), Math.floor((min % 1440) / 60), min % 60]
  const parts = d > 0 ? [`${d} d`, h > 0 && `${h} h`] : [h > 0 && `${h} h`, m > 0 && `${m} min`]
  return parts.filter(Boolean).join(' ')
}
