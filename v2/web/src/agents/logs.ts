// Checks of log files on a server. The server part:
// crates/sentinel-server/src/agents/logs.rs.
import { ageText } from './files'

const HOUR = 3600

export interface LogDraft {
  path: string
  /** One in each line. */
  warning: string
  critical: string
  ignore: string
  /** Seconds. */
  hold: number
}

type TextKey = 'warning' | 'critical' | 'ignore'

export const LOG_TEXTS: Array<{ key: TextKey; label: string; hint: string; placeholder: string }> = [
  { key: 'warning', label: 'Warning when a line has', hint: 'One in each row. Capital letters do not matter. * stands for anything: time*out', placeholder: 'error' },
  { key: 'critical', label: 'Critical when a line has', hint: 'For what cannot wait.', placeholder: 'no space left on device' },
  { key: 'ignore', label: 'But not when it also has', hint: 'For lines that are no problem.', placeholder: '0 errors' },
]

const list = (v: unknown) => (Array.isArray(v) ? v.map(String) : [])
const rows = (text: string) =>
  text
    .split('\n')
    .map((t) => t.trim())
    .filter(Boolean)

export const toLog = (params: Record<string, unknown> = {}): LogDraft => ({
  path: typeof params.path === 'string' ? params.path : '',
  warning: list(params.warning).join('\n'),
  critical: list(params.critical).join('\n'),
  ignore: list(params.ignore).join('\n'),
  hold: typeof params.hold === 'number' ? params.hold : HOUR,
})

export const logParams = ({ path, hold, ...draft }: LogDraft): Record<string, unknown> => ({
  part: 'log',
  path: path.trim(),
  ...Object.fromEntries(LOG_TEXTS.map(({ key }) => [key, rows(draft[key])] as const).filter(([, texts]) => texts.length > 0)),
  ...(hold === HOUR ? {} : { hold }),
})

/** How long it stays a problem; what somebody set by other means too. */
export const holdOptions = (hold: number) => [...new Set([900, HOUR, 4 * HOUR, 24 * HOUR, 7 * 24 * HOUR, hold])].sort((a, b) => a - b).map((s) => ({ value: String(s), label: ageText(s) }))

/** What a check looks at, for its own page. */
export const logRows = (params: Record<string, unknown>): Array<[string, string]> => [
  ['File', String(params.path)],
  ...LOG_TEXTS.flatMap(({ key, label }): Array<[string, string]> => (list(params[key]).length > 0 ? [[label, list(params[key]).join(', ')]] : [])),
  ['A problem for', ageText(toLog(params).hold)],
]

/** What to run on the server, once, so that the agent may read there. */
export function allowCommand(path: string): string {
  const typed = path.trim()
  if (/^[a-z]:[\\/]/i.test(typed)) return `& 'C:\\Program Files\\Sentinel Agent\\sentinel-agent.exe' logs allow '${typed.replace(/[\\/][^\\/]*$/, '')}\\'`
  const folder = typed.startsWith('/') ? typed.replace(/\/[^/]*$/, '') : ''
  return `sudo sentinel-agent logs allow ${/^[\w./-]+$/.test(folder) ? folder : folder ? `'${folder.replaceAll("'", `'\\''`)}'` : '/var/log'}`
}
