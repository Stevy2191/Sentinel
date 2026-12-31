import { SYSTEMS } from '../configs/systems'

// The settings hosts take from their folder, a rule, or their own override.
// Keep in step with INHERITED in crates/sentinel-server/src/folders/resolve.rs.

export interface SettingDef {
  key: string
  name: string
  /** What it does, in a sentence. */
  about: string
  /** Seconds and counts are numbers. */
  kind: 'seconds' | 'count' | 'time_zone' | 'link' | 'runbook' | 'credentials' | 'levels' | 'port_roles' | 'yes_no' | 'choice'
  min?: number
  max?: number
  /** Of a choice: what there is, and its name. */
  options?: Record<string, string>
  /** Of yes and no: the words for them. */
  words?: { yes: string; no: string }
  /** Of levels: what they are in, and which side is asked for. */
  unit?: string
  side?: 'high' | 'low' | 'both'
  /** It is a share that fills up, so the days until it is full count too. */
  fills?: boolean
  /** It can be compared with how it was. */
  moves?: boolean
}

interface Pair {
  warning?: number
  critical?: number
  /** Once it is a problem, until it is back at this. */
  ok?: number
}

/** From when on a value is a problem, as the API takes it. Without a level
 * it never is. */
export interface Levels {
  high?: Pair
  low?: Pair
  for_minutes?: number
  /** Without this, as the device's profile says; empty is never. */
  full_in_days?: Pair
  change?: { drop_percent?: number; rise_percent?: number; since: 'usual' | 'before' }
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
  { key: 'ssh.credentials', name: 'SSH credentials', about: 'Tried in this order until the device accepts one.', kind: 'credentials' },
  { key: 'ssh.port', name: 'SSH port', about: 'The TCP port that devices answer SSH on.', kind: 'count', min: 1, max: 65_535 },
  { key: 'ssh.old_encryption', name: 'Old SSH encryption', about: 'For devices too old for safe encryption.', kind: 'yes_no', words: { yes: 'Allowed', no: 'Not allowed' } },
  { key: 'config.backup', name: 'Configuration backup', about: 'Copies the configuration every night, once there is an SSH credential.', kind: 'yes_no', words: { yes: 'On', no: 'Off' } },
  { key: 'config.system', name: 'Configuration system', about: 'What the device runs, when Sentinel cannot tell over SNMP.', kind: 'choice', options: { auto: 'Found over SNMP', ...SYSTEMS } },
  { key: 'levels.cpu_pct', name: 'Processor', about: '', kind: 'levels', unit: '%', side: 'high', moves: true },
  { key: 'levels.memory_pct', name: 'Memory', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.storage_pct', name: 'Storage', about: '', kind: 'levels', unit: '%', side: 'high', fills: true },
  { key: 'levels.storage_inodes_pct', name: 'File count', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.swap_pct', name: 'Swap', about: '', kind: 'levels', unit: '%', side: 'high' },
  { key: 'levels.clock_difference', name: 'Clock is off by', about: '', kind: 'levels', unit: 's', side: 'both' },
  { key: 'levels.temperature', name: 'Temperature', about: '', kind: 'levels', unit: '°C', side: 'both', moves: true },
  { key: 'levels.humidity', name: 'Humidity', about: '', kind: 'levels', unit: '%', side: 'both' },
  { key: 'levels.fan_speed', name: 'Fan speed', about: '', kind: 'levels', unit: 'rpm', side: 'low' },
  { key: 'levels.power', name: 'Power draw', about: '', kind: 'levels', unit: 'W', side: 'high', moves: true },
  { key: 'levels.battery_charge', name: 'Battery charge', about: '', kind: 'levels', unit: '%', side: 'low' },
  { key: 'levels.battery_minutes', name: 'Battery minutes left', about: '', kind: 'levels', unit: 'min', side: 'low' },
  { key: 'levels.ups_load', name: 'UPS load', about: '', kind: 'levels', unit: '%', side: 'high', moves: true },
  { key: 'levels.supply_pct', name: 'Toner, drum and other supplies', about: '', kind: 'levels', unit: '%', side: 'low' },
  { key: 'levels.port_used', name: 'Port traffic', about: '', kind: 'levels', unit: '%', side: 'high', moves: true },
  { key: 'levels.port_errors', name: 'Port errors', about: '', kind: 'levels', unit: 'per second', side: 'high' },
  { key: 'levels.port_damaged', name: 'Port errors, most of an hour', about: '', kind: 'levels', unit: 'per second', side: 'high' },
  { key: 'levels.port_discards', name: 'Port discards', about: '', kind: 'levels', unit: 'per second', side: 'high' },
  { key: 'levels.port_dropped', name: 'Port discards, most of an hour', about: '', kind: 'levels', unit: '% of packets', side: 'high' },
  { key: 'site.tell_moved', name: 'Tell when it runs at another site', about: 'Whether somebody is told when a host is seen at another site than its own.', kind: 'choice', options: { servers: 'Servers only', all: 'Every host', none: 'No' } },
  { key: 'ports.watch', name: 'Ports that are watched', about: 'Ports for one of these get a check by themselves.', kind: 'port_roles' },
]

/** What a port can be for. Keep in step with PORT_ROLES in
 * crates/sentinel-server/src/folders/resolve.rs. */
export const PORT_ROLES: Record<string, string> = {
  uplink: 'Uplink',
  network_link: 'Link to another switch or router',
  wan: 'Internet',
  server: 'Server',
  access_point: 'Access point',
  phone: 'Phone',
  access: 'Other device',
  unused: 'Not in use',
}

/** "uplink,wan", as a list of what ports are for is kept in a form. */
export const rolesOf = (text: string) => (text === '' ? [] : text.split(','))

/** Whether a page with everything lists it: levels only once they are set
 * somewhere, as rules are the place for them. */
export const isListed = (s: { key: string; source: { kind: string } }) => {
  const def = SETTINGS.find((d) => d.key === s.key)
  return !!def && (def.kind !== 'levels' || s.source.kind !== 'global')
}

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

const isLevels = (value: unknown): value is Levels => typeof value === 'object' && value !== null && !Array.isArray(value)

const COMPARED = { usual: 'the usual', before: 'the hour before' }

/** "warning at 80 %, critical at 95 %, after 5 min". */
export function levelsText(value: unknown, unit = ''): string {
  if (!isLevels(value)) return 'As the device’s profile says'
  const at = (word: string, level: number | undefined, less: string) => (level === undefined ? [] : [`${word} at ${level}${unit && ` ${unit}`}${less}`])
  const parts = [
    ...at('warning', value.high?.warning, ''),
    ...at('critical', value.high?.critical, ''),
    ...at('warning', value.low?.warning, ' or less'),
    ...at('critical', value.low?.critical, ' or less'),
    ...(value.full_in_days?.warning === undefined ? [] : [`warning when full in ${value.full_in_days.warning} days`]),
    ...(value.full_in_days?.critical === undefined ? [] : [`critical when full in ${value.full_in_days.critical} days`]),
    ...(value.change?.drop_percent === undefined ? [] : [`warning when ${value.change.drop_percent} % under ${COMPARED[value.change.since]}`]),
    ...(value.change?.rise_percent === undefined ? [] : [`warning when ${value.change.rise_percent} % over ${COMPARED[value.change.since]}`]),
  ]
  if (parts.length === 0) return 'Never a problem'
  if (value.for_minutes) parts.push(`after ${duration(value.for_minutes * 60)}`)
  return parts.join(', ')
}

/** A value as the form has it: text. */
export const settingInput = (value: unknown) => (isLevels(value) ? JSON.stringify(value) : String(value ?? ''))

/** The credentials of a list of ids, by name where the names are known. */
const credentialsText = (ids: unknown[], names?: ReadonlyMap<number, string>) =>
  // Earlier versions have them by name.
  ids.map((id) => (typeof id === 'number' ? (names?.get(id) ?? `credential ${id}`) : String(id))).join(', ') || 'None'

export function settingText(key: string, value: unknown, credentials?: ReadonlyMap<number, string>): string {
  const def = SETTINGS.find((s) => s.key === key)
  if (def?.kind === 'seconds' && typeof value === 'number') return duration(value)
  if (def?.kind === 'yes_no') return (value === true ? def.words?.yes : def.words?.no) ?? String(value)
  if (def?.kind === 'choice') return def.options?.[String(value)] ?? String(value)
  if (def?.kind === 'credentials' && Array.isArray(value)) return credentialsText(value, credentials)
  if (def?.kind === 'levels') return levelsText(value, def.unit)
  if (def?.kind === 'port_roles' && Array.isArray(value)) return value.map((r) => PORT_ROLES[String(r)] ?? String(r)).join(', ') || 'None'
  if (Array.isArray(value)) return value.map(String).join(', ') || 'None'
  if (value === '' || value === null || value === undefined) return 'None'
  return String(value)
}

/** "3,5", as a list of credentials is kept in a form. */
export const idsOf = (text: string) => (text === '' ? [] : text.split(',').map(Number))

/** What someone typed, as the API wants it. The server checks the limits. */
export function parseSetting(def: SettingDef, text: string): unknown {
  if (def.kind === 'credentials') return idsOf(text)
  if (def.kind === 'port_roles') return rolesOf(text)
  if (def.kind === 'yes_no') return text === 'true'
  if (def.kind === 'levels') return text === '' ? {} : JSON.parse(text)
  if (def.kind !== 'seconds' && def.kind !== 'count') return text.trim()
  const n = Number(text)
  return text.trim() === '' || !Number.isFinite(n) ? text : n
}
