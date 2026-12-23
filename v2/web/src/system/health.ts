export interface SystemHealth {
  version: string
  uptime_seconds: number
  /** The host that is Sentinel itself; null before its first sample. */
  host_id: number | null
  checks_per_second: number
  results_per_minute: number
  /** How late checks start; null when checks are off. */
  poll_lag: { p50_ms: number; p95_ms: number; p99_ms: number; max_ms: number } | null
  intake: { queued: number; capacity: number; accepted: number; refused: number; points_written: number; errors: number } | null
  monitored: { hosts: number; services: number; triggers: number }
  components: Array<{ part: string; state: 'ok' | 'slow' | 'down' | 'off'; detail: string }>
  storage: { database_bytes: number; metrics_bytes: number; growth_per_day: number | null; cache_hit_pct: number | null }
}

export const STATE = {
  ok: { icon: '✓', name: 'OK', kind: 'ok' },
  slow: { icon: '▲', name: 'Slow', kind: 'warn' },
  down: { icon: '✕', name: 'Down', kind: 'crit' },
  off: { icon: '○', name: 'Off', kind: 'plain' },
} as const

const UNITS = ['bytes', 'KB', 'MB', 'GB', 'TB']

/** 1536 -> "1.5 KB". Counts in 1,024s, as PostgreSQL does. */
export function bytes(n: number): string {
  let size = Math.abs(n)
  let unit = 0
  while (size >= 1024 && unit < UNITS.length - 1) {
    size /= 1024
    unit++
  }
  const text = size >= 100 || unit === 0 ? Math.round(size).toLocaleString('en-US') : size.toFixed(1).replace(/\.0$/, '')
  return `${n < 0 ? '-' : ''}${text} ${UNITS[unit]}`
}

/** 95_000 -> "1 day 2 h". The two largest parts. */
export function uptime(seconds: number): string {
  const d = Math.floor(seconds / 86_400)
  const h = Math.floor((seconds % 86_400) / 3_600)
  const m = Math.floor((seconds % 3_600) / 60)
  if (d > 0) return `${d} ${d === 1 ? 'day' : 'days'}${h > 0 ? ` ${h} h` : ''}`
  if (h > 0) return `${h} h${m > 0 ? ` ${m} min` : ''}`
  return `${m} min`
}

/** 420 -> "0.4 s", 12 -> "12 ms". */
export const lag = (ms: number) => (ms >= 100 ? `${(ms / 1000).toFixed(1)} s` : `${Math.round(ms)} ms`)

/** Few checks run less than once a second: per minute says more than "0". */
export const checkRate = (perSecond: number) => (perSecond < 1 ? { name: 'Checks per minute', value: rate(perSecond * 60) } : { name: 'Checks per second', value: rate(perSecond) })

export const count = (n: number, one: string) => `${n.toLocaleString('en-US')} ${one}${n === 1 ? '' : 's'}`

export const rate = (n: number) => n.toLocaleString('en-US', { maximumFractionDigits: n < 10 ? 1 : 0 })
