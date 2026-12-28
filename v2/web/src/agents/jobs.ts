// Checks of the scheduled jobs of a server. The server part:
// crates/sentinel-server/src/agents/jobs.rs.
import type { DeviceValue } from '../devices/ports'
import { TIMES, ageText, ofLevel, toLevel, type Level, type LevelDef } from './files'

export interface Job {
  name: string
  /** `worked`, `failed, exit code 3`. */
  state: string
  /** Seconds since it began. */
  age: number | null
}

/** What the agent says about each; none when it is an older one, or the
 * server has none. */
export function jobsOf(values: DeviceValue[]): Job[] {
  const ages = new Map(values.filter((v) => v.metric === 'job_age').map((v) => [v.instance, v.value]))
  return values
    .filter((v) => v.metric === 'job_state' && v.text)
    .map((v) => ({ name: v.instance, state: v.text ?? '', age: ages.get(v.instance) ?? null }))
    .sort((a, b) => a.name.localeCompare(b.name))
}

/** `Worked, 7 h ago`. */
export function jobText({ state, age }: Job): string {
  const word = state.charAt(0).toUpperCase() + state.slice(1)
  return age === null ? word : `${word}, began ${ageText(age)} ago`
}

export const LATE: LevelDef = { key: 'older_than', label: 'it has not begun for', units: TIMES, start: { text: '26', unit: 'hours' } }

export interface JobDraft {
  job: string
  late: Level
}

export const toJob = (params: Record<string, unknown> = {}): JobDraft => ({ job: typeof params.job === 'string' ? params.job : '', late: toLevel(LATE, params.older_than) })
export const jobParams = ({ job, late }: JobDraft): Record<string, unknown> => ({ part: 'job', job, ...ofLevel(LATE, late) })

/** What a check looks at, for its own page. */
export const jobRows = (params: Record<string, unknown>): Array<[string, string]> => [
  ['Job', String(params.job)],
  ...(typeof params.older_than === 'number' ? [[`Warning when ${LATE.label}`, ageText(params.older_than)] as [string, string]] : []),
]
