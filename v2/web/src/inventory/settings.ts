// The settings hosts take from their folder, a rule, or their own override.
// Keep in step with INHERITED in crates/sentinel-server/src/folders/resolve.rs.

export interface SettingDef {
  key: string
  name: string
  /** What it does, in a sentence. */
  about: string
  /** Seconds and counts are numbers. */
  kind: 'seconds' | 'count' | 'time_zone' | 'link' | 'runbook' | 'credentials'
  min?: number
  max?: number
}

export const SETTINGS: SettingDef[] = [
  { key: 'check.interval_seconds', name: 'Check every', about: 'How often each check runs.', kind: 'seconds', min: 10, max: 86_400 },
  { key: 'check.retry_interval_seconds', name: 'Check again after', about: 'How soon to look again when something seems wrong.', kind: 'seconds', min: 10, max: 86_400 },
  { key: 'check.max_attempts', name: 'Tries before it is a problem', about: 'How many checks in a row must fail.', kind: 'count', min: 1, max: 10 },
  { key: 'agent.report_interval_seconds', name: 'Agent reports every', about: 'How often the Sentinel agent sends its values.', kind: 'seconds', min: 10, max: 3_600 },
  { key: 'time_zone', name: 'Time zone', about: 'Such as America/Chicago.', kind: 'time_zone' },
  { key: 'web.link', name: 'Device web page', about: 'Where the address links to. {address} is the host’s address, {dns_name} its DNS name. Leave it empty for no link.', kind: 'link' },
  { key: 'help.runbook', name: 'Runbook', about: 'The article of your own that problems link to.', kind: 'runbook' },
  { key: 'snmp.credentials', name: 'SNMP credentials', about: 'Tried in this order until the device accepts one.', kind: 'credentials' },
  { key: 'snmp.port', name: 'SNMP port', about: 'The UDP port that devices answer SNMP on.', kind: 'count', min: 1, max: 65_535 },
]

/** Whether there is an editor for it. */
export const isEditable = (key: string) => SETTINGS.some((s) => s.key === key)

/** A setting's name; the key itself for one this page does not know. */
export const settingName = (key: string) => SETTINGS.find((s) => s.key === key)?.name ?? key

/** 90 -> "90 s", 300 -> "5 min". */
export function duration(seconds: number): string {
  if (seconds >= 86_400 && seconds % 86_400 === 0) return `${seconds / 86_400} d`
  if (seconds >= 3_600 && seconds % 3_600 === 0) return `${seconds / 3_600} h`
  if (seconds >= 120 && seconds % 60 === 0) return `${seconds / 60} min`
  return `${seconds} s`
}

/** The credentials of a list of ids, by name where the names are known. */
const credentialsText = (ids: unknown[], names?: ReadonlyMap<number, string>) =>
  // Earlier versions have them by name.
  ids.map((id) => (typeof id === 'number' ? (names?.get(id) ?? `credential ${id}`) : String(id))).join(', ') || 'None'

export function settingText(key: string, value: unknown, credentials?: ReadonlyMap<number, string>): string {
  const def = SETTINGS.find((s) => s.key === key)
  if (def?.kind === 'seconds' && typeof value === 'number') return duration(value)
  if (def?.kind === 'credentials' && Array.isArray(value)) return credentialsText(value, credentials)
  if (Array.isArray(value)) return value.map(String).join(', ') || 'None'
  if (value === '' || value === null || value === undefined) return 'None'
  return String(value)
}

/** "3,5", as a list of credentials is kept in a form. */
export const idsOf = (text: string) => (text === '' ? [] : text.split(',').map(Number))

/** What someone typed, as the API wants it. The server checks the limits. */
export function parseSetting(def: SettingDef, text: string): unknown {
  if (def.kind === 'credentials') return idsOf(text)
  if (def.kind !== 'seconds' && def.kind !== 'count') return text.trim()
  const n = Number(text)
  return text.trim() === '' || !Number.isFinite(n) ? text : n
}
