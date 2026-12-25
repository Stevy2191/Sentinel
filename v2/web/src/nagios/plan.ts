import type { Kind } from '../service/kinds'
import { kindDef } from '../service/kinds'

// The import as the server works it out (crates/sentinel-server/src/nagios/plan.rs).

export type Outcome = 'new' | 'existing' | 'waiting' | 'out'
export type WaitsFor = 'snmp' | 'agent' | 'reports'
export type CommandChoice = 'auto' | 'skip' | 'push'

export interface ImportFile {
  name: string
  text: string
}

export interface Choices {
  folder_id: number
  folders: Record<string, number>
  without: string[]
  leave_existing: boolean
  intervals: boolean
  commands: Record<string, CommandChoice>
  people: Record<string, number | null>
  host_groups: boolean
  user_groups: boolean
  time_periods: boolean
}

export interface ServicePlan {
  name: string
  command: string
  outcome: Outcome
  waits_for: WaitsFor | null
  kind: Kind | null
  notes: string[]
  depends_on: string[]
}

export interface HostPlan {
  name: string
  outcome: Outcome
  host_id: number | null
  address: string
  check: string | null
  check_port: number | null
  folder_id: number | null
  parents: string[]
  alerts_off: boolean
  notes: string[]
  services: ServicePlan[]
}

export interface CommandPlan {
  name: string
  choice: CommandChoice
  kinds: Kind[]
  checks: number
  over: number
  reasons: Array<{ waits_for: WaitsFor | null; text: string; checks: number }>
}

export interface Plan {
  preview_id: string
  applied: boolean
  counts: {
    hosts_new: number
    hosts_existing: number
    hosts_out: number
    services_new: number
    services_existing: number
    services_waiting: number
    services_out: number
  }
  hosts: HostPlan[]
  commands: CommandPlan[]
  host_groups: Array<{ name: string; description: string; outcome: Outcome; hosts: number; folder_id: number | null }>
  user_groups: Array<{ name: string; description: string; outcome: Outcome; members: string[]; missing: string[] }>
  contacts: Array<{ name: string; alias: string; email: string; user_id: number | null }>
  time_periods: Array<{ name: string; outcome: Outcome; notes: string[] }>
  warnings: Array<{ file: string; line: number; text: string }>
  others: Record<string, number>
}

/** The most the server takes at once; the choices need some of it. */
export const MAX_BYTES = 30 * 1024 * 1024

export const noChoices = (folder: number): Choices => ({
  folder_id: folder,
  folders: {},
  without: [],
  leave_existing: false,
  intervals: false,
  commands: {},
  people: {},
  host_groups: true,
  user_groups: true,
  time_periods: true,
})

export const OUTCOMES: Record<Outcome, string> = { new: 'New', existing: 'Already here', waiting: 'Later', out: 'Left out' }

const WAITS: Record<WaitsFor, string> = {
  snmp: 'Sentinel finds this itself once the host has an SNMP credential',
  agent: 'Comes with the server agent',
  reports: 'Nagios only waits for reports here',
}

export const reasonText = (r: { waits_for: WaitsFor | null; text: string }) => (r.waits_for ? WAITS[r.waits_for] : r.text)

/** "1 host", "1,200 hosts". */
export const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`

/** How many of a host's checks go where: "3 new, 1 later". */
export function servicesText(services: ServicePlan[]): string {
  const parts = (['new', 'existing', 'waiting', 'out'] as const).flatMap((o) => {
    const n = services.filter((s) => s.outcome === o).length
    return n > 0 ? [`${n} ${OUTCOMES[o].toLowerCase()}`] : []
  })
  return parts.join(', ')
}

/** How Sentinel will see whether the host is up. */
export function upText(h: Pick<HostPlan, 'check' | 'check_port'>): string {
  if (h.check === 'icmp') return 'Ping'
  if (h.check === 'tcp') return `Port ${h.check_port}`
  return h.check === 'none' ? 'None' : ''
}

export const kindNames = (kinds: Kind[]) => kinds.map((k) => kindDef(k)?.name ?? k).join(', ')

/** Hosts whose name, address or checks have the words, of one outcome. */
export function narrow(hosts: HostPlan[], words: string, outcome: Outcome | ''): HostPlan[] {
  const w = words.trim().toLowerCase()
  return hosts.filter((h) => (!outcome || h.outcome === outcome) && (!w || [h.name, h.address, ...h.services.map((s) => s.name)].some((t) => t.toLowerCase().includes(w))))
}

/** Whether importing would add nothing. */
export const nothingToDo = (p: Plan) =>
  p.counts.hosts_new + p.counts.services_new === 0 && ![...p.host_groups, ...p.user_groups, ...p.time_periods].some((g) => g.outcome === 'new')
