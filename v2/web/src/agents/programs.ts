// Checks of programs on a server, by name. The server part:
// crates/sentinel-server/src/agents/programs.rs.
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { bytes } from '../system/health'
import { SIZES, ofLevel, toLevel, type Level, type LevelDef } from './files'

/** A program that runs, perhaps more than once. */
export interface Running {
  name: string
  count: number
  memory: number
}

type ProgramKey = 'count_under' | 'count_over' | 'cpu_over' | 'memory_over'

export const PROGRAM_LEVELS: LevelDef<ProgramKey>[] = [
  { key: 'count_under', label: 'fewer run than', start: { text: '2', unit: '' } },
  { key: 'count_over', label: 'more run than', start: { text: '50', unit: '' } },
  { key: 'cpu_over', label: 'together they use more of the CPU than', units: { '%': 1 }, start: { text: '80', unit: '%' } },
  { key: 'memory_over', label: 'together they use more memory than', units: SIZES, start: { text: '2', unit: 'GB' } },
]

export interface ProgramDraft {
  program: string
  levels: Record<ProgramKey, Level>
}

export const toProgram = (params: Record<string, unknown> = {}): ProgramDraft => ({
  program: typeof params.program === 'string' ? params.program : '',
  levels: Object.fromEntries(PROGRAM_LEVELS.map((d) => [d.key, toLevel(d, params[d.key])])) as ProgramDraft['levels'],
})
export const programParams = ({ program, levels }: ProgramDraft): Record<string, unknown> => Object.assign({ part: 'program', program: program.trim() }, ...PROGRAM_LEVELS.map((d) => ofLevel(d, levels[d.key])))

/** What a check looks at, for its own page. */
export const programRows = (params: Record<string, unknown>): Array<[string, string]> => [
  ['Program', String(params.program)],
  ...PROGRAM_LEVELS.flatMap(({ key, label }): Array<[string, string]> => {
    const n = params[key]
    if (typeof n !== 'number') return []
    return [[`Warning when ${label}`, key === 'memory_over' ? bytes(n) : key === 'cpu_over' ? `${n} %` : n.toLocaleString('en-US')]]
  }),
]

/** Asks the agent what runs now. */
export const useRunning = (host: number, enabled = true) =>
  useQuery({ queryKey: ['running', host], queryFn: () => api<Running[]>('POST', `/hosts/${host}/agent/programs`), enabled, retry: false, staleTime: 30_000, refetchOnWindowFocus: false })

/** Linux keeps this much of a name. */
const KEPT = 15

/** Whether the agent would count it, as `is` in its system/watch.rs. */
function fits(wanted: string, name: string): boolean {
  const pattern = wanted.replace(/[.+^${}()|[\]\\]/g, '\\$&').replaceAll('*', '.*').replaceAll('?', '.')
  if (name.toLowerCase().endsWith('.exe')) return new RegExp(`^${pattern}(\\.exe)?$`, 'i').test(name)
  return new RegExp(`^${pattern}$`).test(name) || (name.length === KEPT && wanted.length > KEPT && wanted.startsWith(name))
}

/** `Now: 3 run, 41 MB of memory`. */
export function nowRuns(all: Running[], wanted: string): string {
  const those = all.filter((p) => fits(wanted, p.name))
  const count = those.reduce((n, p) => n + p.count, 0)
  if (count === 0) return 'Nothing with this name runs now.'
  return `Now: ${count === 1 ? 'it runs' : `${count.toLocaleString('en-US')} run`}, ${bytes(those.reduce((n, p) => n + p.memory, 0))} of memory`
}
