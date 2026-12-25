// Checks made out of MIB files. The server part:
// crates/sentinel-server/src/api/snmp_checks.rs.
import { levelsText, type Levels } from '../inventory/settings'
import { withUnit } from '../status/graph'
import type { SnmpValue } from './mibs'

export type Means = 'ok' | 'warning' | 'critical' | 'unknown' | 'skip'

export interface CustomCheck {
  oid: string
  symbol: string
  /** For a column, `{label}` stands for which row. */
  name: string
  unit: string
  scale: number | null
  label: string | null
  /** `state` is null when someone has to say what the word means. */
  states: Array<{ value: number; word: string; state: Means | null }>
  /** A change is a warning. */
  usual: boolean
  thresholds: Levels | null
  recommend: 'watch' | 'graph' | 'offer'
}

export interface MibAnswer {
  oid: string
  symbol: string
  description: string
  table: boolean
  rows: number
  now: SnmpValue[]
  useful: boolean
  not_a_check: string | null
  check: CustomCheck
}

export interface MibLook {
  ok: boolean
  message: string
  profile: { id: string; name: string } | null
  asked: number
  values: MibAnswer[]
  more: boolean
}

export interface CustomProfile {
  id: string
  name: string
  adds_to: boolean
  source: string
}

/** Without the place for the name of a row. */
export const plainName = (c: Pick<CustomCheck, 'name'>) => c.name.replace(/\s*\{label\}\s*/g, ' ').trim()

function one(v: SnmpValue, c: CustomCheck): string {
  const n = Number(v.value)
  if (v.kind !== 'number' || v.value === '' || !Number.isFinite(n)) return v.value
  // With a point in it, the MIB has shifted it already.
  const shifted = c.scale !== null && !v.value.includes('.') ? Number((n * c.scale).toPrecision(12)) : n
  return withUnit(shifted, c.unit)
}

/** "27 °C"; for a table the first rows and how many more. */
export function nowText(a: Pick<MibAnswer, 'now' | 'rows'>, c: CustomCheck): string {
  const shown = a.now.slice(0, 2).map((v) => one(v, c) || '—')
  return shown.join(', ') + (a.rows > shown.length ? ` +${a.rows - shown.length}` : '')
}

/** Its value is a number to draw, and not a word or a text. */
export const isNumber = (a: Pick<MibAnswer, 'now'>, c: CustomCheck) => c.states.length === 0 && a.now.some((v) => v.kind === 'number' || v.kind === 'time')

/** Words of which nobody knows what they mean yet. */
export const openWords = (c: CustomCheck) => c.states.filter((s) => s.state === null).map((s) => s.word)

const list = (words: string[]) => words.map((w) => `“${w}”`).join(' or ')

/** From when on it is a problem; null when it never is. */
export function alertText(c: CustomCheck): string | null {
  const when = (state: Means, name: string) => {
    const words = c.states.filter((s) => s.state === state).map((s) => s.word)
    return words.length ? [`${name} when ${list(words)}`] : []
  }
  const levels = c.thresholds && (c.thresholds.high || c.thresholds.low) ? [levelsText(c.thresholds, c.unit === 'C' ? '°C' : c.unit)] : []
  const all = [...(c.usual ? ['warning when it changes'] : []), ...when('critical', 'critical'), ...when('warning', 'warning'), ...levels].join(', ')
  return all ? all.charAt(0).toUpperCase() + all.slice(1) : null
}

export const matches = (a: MibAnswer, c: CustomCheck, find: string) => {
  const q = find.trim().toLowerCase()
  return [c.name, a.symbol, a.oid, a.description].some((t) => t.toLowerCase().includes(q))
}

/** What a profile reads as a check of its own already, by number. */
export const readBy = (checks: Array<{ reads: string[] }> | undefined) => new Set((checks ?? []).flatMap((c) => c.reads.slice(0, 1)))

/** The metrics of a profile that read one of these. */
export const metricsOf = (checks: Array<{ metric: string; reads: string[] }>, oids: string[]) => new Set(checks.filter((c) => c.reads[0] !== undefined && oids.includes(c.reads[0])).map((c) => c.metric))
