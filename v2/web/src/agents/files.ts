// Checks of files and folders on a server. The server part:
// crates/sentinel-server/src/agents/files.rs.
import { bytes, count, uptime } from '../system/health'

/** What the agent found at a path. */
export interface Found {
  state: 'there' | 'missing' | 'no_access' | 'no_answer'
  files: number
  bytes: number
  more: boolean
  newest: { name: string; age: number; bytes: number } | null
}

export type LevelKey = 'older_than' | 'smaller_than' | 'total_over' | 'count_over'

export interface LevelDef<Key extends string = string> {
  key: Key
  label: string
  /** What one of each is, in what is stored. */
  units?: Record<string, number>
  start: { text: string; unit: string }
}

const MINUTE = 60
export const TIMES = { minutes: MINUTE, hours: 60 * MINUTE, days: 24 * 60 * MINUTE }
export const SIZES = { KB: 1024, MB: 1024 ** 2, GB: 1024 ** 3, TB: 1024 ** 4 }

export const LEVELS: LevelDef<LevelKey>[] = [
  { key: 'older_than', label: 'the newest file is older than', units: TIMES, start: { text: '26', unit: 'hours' } },
  { key: 'smaller_than', label: 'the newest file is smaller than', units: SIZES, start: { text: '1', unit: 'MB' } },
  { key: 'total_over', label: 'all files together are larger than', units: SIZES, start: { text: '50', unit: 'GB' } },
  { key: 'count_over', label: 'it holds more files than', start: { text: '1000', unit: '' } },
]

export interface Level {
  on: boolean
  text: string
  unit: string
}

export interface FileDraft {
  path: string
  levels: Record<LevelKey, Level>
}

/** As typed, from what is stored. */
export function toLevel(d: LevelDef, set: unknown): Level {
  if (typeof set !== 'number') return { on: false, ...d.start }
  // The largest unit in which it is a whole number.
  const unit = Object.entries(d.units ?? {}).reverse().find(([, n]) => set > 0 && set % n === 0)
  if (unit) return { on: true, text: String(set / unit[1]), unit: unit[0] }
  const [name, n] = Object.entries(d.units ?? {})[0] ?? ['', 1]
  return { on: true, text: String(set / n), unit: name }
}

/** What to store; nothing when it is off. A number that is none goes as
 * typed: the server says what is wrong with it. */
export function ofLevel({ key, units }: LevelDef, { on, text, unit }: Level): Record<string, unknown> {
  if (!on) return {}
  const typed = text.trim() === '' ? NaN : Number(text.trim().replace(',', '.'))
  return { [key]: Number.isFinite(typed) ? Math.round(typed * (units?.[unit] ?? 1)) : text }
}

/** From the settings of a check; without them a new one. */
export function toDraft(params: Record<string, unknown> = {}): FileDraft {
  return {
    path: typeof params.path === 'string' ? params.path : '',
    levels: Object.fromEntries(LEVELS.map((d) => [d.key, toLevel(d, params[d.key])])) as Record<LevelKey, Level>,
  }
}

/** The settings to send. */
export const toParams = ({ path, levels }: FileDraft): Record<string, unknown> => Object.assign({ part: 'file', path: path.trim() }, ...LEVELS.map((d) => ofLevel(d, levels[d.key])))

/** "14 files" and what comes after it. */
export function foundText(f: Found): string {
  const files = f.files === 0 ? 'No files' : count(f.files, 'file')
  return f.more ? `At least ${files.toLowerCase()}` : files
}

export const ageText = (seconds: number) => (seconds < MINUTE ? 'less than a minute' : uptime(seconds))

/** What a check looks at, for its own page. */
export function fileRows(params: Record<string, unknown>): Array<[string, string]> {
  const text = (key: LevelKey, n: number) => (key === 'older_than' ? ageText(n) : key === 'count_over' ? n.toLocaleString('en-US') : bytes(n))
  return [
    ['Path', String(params.path)],
    ...LEVELS.flatMap(({ key, label }): Array<[string, string]> => {
      const n = params[key]
      return typeof n === 'number' ? [[`Warning when ${label}`, text(key, n)]] : []
    }),
  ]
}
