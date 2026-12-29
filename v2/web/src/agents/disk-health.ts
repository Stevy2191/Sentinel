// What the disks of a server say about themselves (S.M.A.R.T.). The agent's
// part: crates/sentinel-agent/src/disk_health.rs.
import type { DeviceValue } from '../devices/ports'

export interface HealthyDisk {
  /** `sda` */
  name: string
  /** `healthy`, `hot`, `worn`, `bad sectors`, `failing` or `unknown`; empty
   * when it said nothing yet. */
  health: string
  /** What about it. */
  more: string
  asleep: boolean
  /** Why it did not answer the last time. */
  silent: string | null
  model: string
  serial: string
  /** `hard disk`, `SSD` or `NVMe` */
  kind: string
  verdict: string | null
  size: number | null
  temperature: number | null
  /** Percent of its life. */
  wear: number | null
  /** Seconds. */
  powered: number | null
  /** Seconds since it was read. */
  age: number | null
  unread: number | null
  replaced: number | null
}

export interface LookedAt {
  /** Seconds since the last look that a disk answered. */
  ago: number | null
  failed: string | null
  /** The tool that asks them is not installed. */
  missing: boolean
}

/** What is this much older than the newest is not there any more (seconds). */
const STALE = 1800
/** The worst first. */
const WORST = ['failing', 'bad sectors', 'worn', 'hot', 'unknown']
const rank = (d: HealthyDisk) => (WORST.includes(d.health) ? WORST.indexOf(d.health) : WORST.length)

export function disksOf(values: DeviceValue[], now = Date.now() / 1000): { disks: HealthyDisk[]; looked: LookedAt } {
  const ours = values.filter((v) => /^disks?_/.test(v.metric))
  const newest = Math.max(...ours.map((v) => v.at))
  const there = ours.filter((v) => newest - v.at < STALE)
  const by = new Map(there.map((v) => [`${v.metric} ${v.instance}`, v]))
  const disks = there
    .filter((v) => v.metric === 'disk_power')
    .map((v): HealthyDisk => {
      const text = (metric: string) => by.get(`${metric} ${v.instance}`)?.text ?? ''
      const number = (metric: string) => by.get(`${metric} ${v.instance}`)?.value ?? null
      const [health = '', ...more] = text('disk_health').split(', ')
      const [power, ...why] = (v.text ?? '').split(', ')
      const read = by.get(`disk_health_age ${v.instance}`)
      return {
        name: v.instance,
        health,
        more: more.join(', '),
        asleep: power === 'asleep',
        silent: power === 'no answer' ? why.join(', ') : null,
        model: text('disk_model'),
        serial: text('disk_serial'),
        kind: text('disk_kind'),
        verdict: text('disk_verdict') || null,
        size: number('disk_size'),
        // The agent does not tell that of one that sleeps; it may be from before.
        temperature: power === 'awake' ? number('disk_temperature') : null,
        wear: number('disk_wear_pct'),
        powered: number('disk_powered_on'),
        // The value itself is as old as the report that it came with.
        age: read?.value == null ? null : Math.max(0, read.value + now - read.at),
        unread: number('disk_sectors_unread'),
        replaced: number('disk_sectors_replaced'),
      }
    })
    .sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, 'en', { numeric: true }))
  const looked = by.get('disks_looked ')?.text ?? ''
  const failed = looked.startsWith('failed') ? looked.replace(/^failed, /, '') : null
  const ages = disks.filter((d) => !d.asleep && d.age !== null).map((d) => d.age ?? 0)
  return { disks, looked: { ago: ages.length === 0 ? null : Math.min(...ages), failed, missing: failed?.includes('not installed') ?? false } }
}

export function healthTone({ health, asleep }: HealthyDisk): 'bad' | 'warn' | 'ok' | 'none' {
  if (health === 'failing') return 'bad'
  if (WORST.includes(health)) return 'warn'
  return health === 'healthy' && !asleep ? 'ok' : 'none'
}

export function healthText({ health, asleep, age }: HealthyDisk): string {
  if (health === '') return asleep ? 'Asleep, not read yet' : 'Not read yet'
  const word = health.charAt(0).toUpperCase() + health.slice(1)
  if (!asleep || age === null) return word
  return health === 'healthy' ? `Asleep, healthy ${agoText(age)}` : `${word}, asleep now`
}

/** "12 min ago" */
export function agoText(seconds: number): string {
  const [n, unit] = seconds < 5400 ? [seconds / 60, 'min'] : seconds < 172_800 ? [seconds / 3600, 'h'] : [seconds / 86_400, 'days']
  return n < 1 ? 'just now' : `${Math.round(n)} ${unit} ago`
}

/** "4 y 2 mo" */
export function poweredText(seconds: number): string {
  const days = Math.floor(seconds / 86_400)
  if (days < 60) return days === 1 ? '1 day' : `${days} days`
  const months = Math.floor(days / 30.44)
  const [y, m] = [Math.floor(months / 12), months % 12]
  return [y && `${y} y`, m && `${m} mo`].filter(Boolean).join(' ')
}
