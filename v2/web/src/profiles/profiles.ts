import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Offer } from '../devices/devices'

interface Name {
  id: string
  name: string
}

/** Which devices get a profile: all that is given has to fit. */
export interface ProfileMatch {
  object_id: string | null
  description: string | null
  answers: string | null
}

export interface DeviceProfile extends Name {
  about: string
  extends: Name | null
  /** Someone added it; otherwise it came with Sentinel. */
  own: boolean
  hidden: boolean
  matches: ProfileMatch[]
  hosts: number
  /** Why it does not work. */
  problem: string | null
  saved_by: string | null
  saved_at: number | null
}

interface Levels {
  warning?: number
  critical?: number
}

export interface ProfileCheck {
  id: string
  /** `{label}` stands for which one. */
  name: string
  metric: string
  unit: string
  recommend: 'watch' | 'graph' | 'offer'
  thresholds: { high?: Levels | null; low?: Levels | null; for_minutes?: number } | null
  states: boolean
  built_in: string | null
  reads: string[]
}

export interface ProfileDetail extends DeviceProfile {
  checks: ProfileCheck[]
  source: string
}

export interface ProfilePreview extends Name {
  about: string
  replaces: boolean
  matches: ProfileMatch[]
  checks: ProfileCheck[]
  hosts: Array<Name & { id: number; profile: Name | null }>
  hosts_total: number
  more_possible: boolean
}

export interface ProfileTry {
  ok: boolean
  message: string
  values: Offer[]
}

export const useProfiles = () => useQuery({ queryKey: ['device-profiles'], queryFn: ({ signal }) => api<DeviceProfile[]>('GET', '/device-profiles', undefined, signal) })

export const useProfile = (id: string | undefined) =>
  useQuery({ enabled: id !== undefined, queryKey: ['device-profiles', id], queryFn: ({ signal }) => api<ProfileDetail>('GET', `/device-profiles/${id}`, undefined, signal) })

/** What a device has to have, one line for each way. */
export function matchText(m: ProfileMatch): string {
  return [m.object_id && `sysObjectID ${m.object_id}`, m.description && `sysDescr “${m.description}”`, m.answers && `answers ${m.answers}`].filter(Boolean).join(' and ')
}

/** `Memory {label}` is about each of them: "Memory". */
export const checkName = (c: Pick<ProfileCheck, 'name'>) => c.name.replace(/\s*\{label\}\s*/g, ' ').trim() || 'Each by its name'

const RECOMMENDED: Record<ProfileCheck['recommend'], string> = { watch: 'Watched', graph: 'Graph only', offer: 'Offered' }
export const recommendText = (c: Pick<ProfileCheck, 'recommend'>) => RECOMMENDED[c.recommend]

/** From when on it is a problem: "80 % / 90 %", or who says so. */
export function levelsText(c: Pick<ProfileCheck, 'thresholds' | 'states' | 'unit'>): string {
  const side = (l: Levels | null | undefined, below: boolean) => {
    const parts = [l?.warning, l?.critical].map((v) => (v === undefined || v === null ? '—' : `${v}${c.unit && ` ${c.unit}`}`))
    return l && parts.some((p) => p !== '—') ? `${below ? 'below ' : ''}${parts.join(' / ')}` : null
  }
  const levels = [side(c.thresholds?.high, false), side(c.thresholds?.low, true)].filter(Boolean).join(', ')
  if (levels) return c.thresholds?.for_minutes ? `${levels} for ${c.thresholds.for_minutes} min` : levels
  return c.states ? 'The device says so' : '—'
}

/** A copy to change: the same file under an id and a name of its own. */
export function copyOf(source: string, taken: string[]): string {
  const id = /^id:\s*["']?([a-z0-9-]+)/m.exec(source)?.[1] ?? 'profile'
  let next = `my-${id}`
  for (let n = 2; taken.includes(next); n++) next = `my-${id}-${n}`
  return source.replace(/^id:.*$/m, `id: ${next}`).replace(/^name:\s*(["']?)(.*?)\1\s*$/m, (_, __, name: string) => `name: ${JSON.stringify(`${name} (own)`)}`)
}

export const STARTER = `format: 1
id: my-device
name: My device
about: What it is for.
extends: generic
match:
  # The number the device gives as its sysObjectID, or how it begins.
  - object_id: 1.3.6.1.4.1.32473.1
checks:
  room:
    name: Room temperature
    metric: temperature
    unit: C
    recommend: watch
    snmp:
      value: 1.3.6.1.4.1.32473.1.1.0
    thresholds:
      high: { warning: 30, critical: 35 }
`
