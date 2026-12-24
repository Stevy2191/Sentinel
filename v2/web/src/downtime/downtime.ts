/** Something a downtime is for, as the API takes it. */
export type TargetInput =
  | { kind: 'host'; host_id: number }
  | { kind: 'service'; service_id: number }
  | { kind: 'folder'; folder_id: number }
  | { kind: 'tag'; group_id: number; choice_id: number }
  | { kind: 'host_group'; host_group_id: number }

export interface TargetView {
  kind: TargetInput['kind']
  /** Null: outside the person's sites. */
  id: number | null
  group_id: number | null
  name: string
}

export interface Downtime {
  id: number
  state: 'upcoming' | 'active' | 'ended' | 'canceled'
  starts_at: string
  ends_at: string
  reason: string
  by: string
  created_at: string
  ended_at: string | null
  ended_by: string | null
  /** The recurring downtime it is one of. */
  series_id: number | null
  targets: TargetView[]
  /** Whole hosts it covers. */
  hosts: number
  /** Single services it covers. */
  services: number
  can_change: boolean
}

export interface DowntimePage {
  items: Downtime[]
  total: number
}

/** The most things one downtime can be for. */
export const MOST = 100

/** A chosen target with its name. */
export interface Target {
  name: string
  input: TargetInput
}

export const hostTarget = (h: { id: number; name: string }): Target => ({ name: h.name, input: { kind: 'host', host_id: h.id } })
export const serviceTarget = (id: number, host: string, service: string): Target => ({ name: `${host}: ${service}`, input: { kind: 'service', service_id: id } })

/** Tells targets of all kinds apart. */
export const targetKey = ({ input }: Target): string => Object.values(input).join(':')

export function fromView(t: TargetView): Target[] {
  if (t.id === null) return []
  const { id, name } = t
  switch (t.kind) {
    case 'host':
      return [hostTarget({ id, name })]
    case 'service':
      return [{ name, input: { kind: 'service', service_id: id } }]
    case 'folder':
      return [{ name, input: { kind: 'folder', folder_id: id } }]
    case 'host_group':
      return [{ name, input: { kind: 'host_group', host_group_id: id } }]
    case 'tag':
      return t.group_id === null ? [] : [{ name, input: { kind: 'tag', group_id: t.group_id, choice_id: id } }]
  }
}

/** What problems are on, each once: the service, or else the host. */
export function problemTargets(problems: Array<{ host: { id: number; name: string }; service: string; service_id: number | null }>): Target[] {
  const all = problems.map((p) => (p.service_id !== null ? serviceTarget(p.service_id, p.host.name, p.service) : hostTarget(p.host)))
  return [...new Map(all.map((t) => [targetKey(t), t])).values()]
}

const count = (n: number, noun: string) => `${n.toLocaleString('en-US')} ${noun}${n === 1 ? '' : 's'}`

/** "Role: core, nas-01 and 3 more". */
export function appliesTo(d: Pick<Downtime, 'targets'>, most = 3): string {
  const names = d.targets.map((t) => t.name)
  return names.length <= most ? names.join(', ') : `${names.slice(0, most - 1).join(', ')} and ${names.length - most + 1} more`
}

/** "12 hosts", when the names do not say so. */
export function covers(d: Pick<Downtime, 'targets' | 'hosts' | 'services'>): string {
  if (d.targets.every((t) => t.kind === 'host' || t.kind === 'service')) return ''
  return [count(d.hosts, 'host'), d.services > 0 && count(d.services, 'service')].filter(Boolean).join(', ')
}

/** When it was or will be over. */
export const endOf = (d: { ends_at: string; ended_at?: string | null }): string => d.ended_at ?? d.ends_at
