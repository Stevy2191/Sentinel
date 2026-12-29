import { useQuery } from '@tanstack/react-query'
import type { Candidate } from '../add/AddSeveralDialog'
import { api } from '../api/client'
import { hostKindOf, type Neighbor } from '../devices/neighbors'

/** Where a neighbor is, seen from the device. */
export type Side = 'through' | 'behind' | 'neither'

/** A neighbor of a device. Its text is from devices. */
export interface Near {
  /** Null for one that is no host yet. */
  host_id: number | null
  name: string
  kind: Neighbor['kind']
  address: string | null
  ports: string[]
  /** Null when Sentinel cannot tell. */
  side: Side | null
  /** Otherwise it is a proposal. */
  set: boolean
}

export interface Around {
  first: boolean
  near: Near[]
}

export const useAround = (host: number, enabled: boolean) => useQuery({ queryKey: ['host', host, 'around'], queryFn: ({ signal }) => api<Around>('GET', `/hosts/${host}/around`, undefined, signal), enabled })

export const keyOf = (n: Near) => (n.host_id === null ? `${n.name} ${n.address}` : String(n.host_id))

/** What a person chose. What they did not touch is as proposed. */
export interface Choice {
  first: boolean
  sides: Record<string, Side>
  /** Those to add to Sentinel too. */
  add: string[]
}

export const NO_CHOICE: Choice = { first: false, sides: {}, add: [] }

/** Where one is with these choices. Once a person said what the device is
 * reached through, the rest is behind it. */
export function sideOf(n: Near, c: Choice): Side | null {
  const own = c.sides[keyOf(n)]
  if (own) return own
  if (c.first) return 'behind'
  return n.side ?? (Object.values(c.sides).includes('through') ? 'behind' : null)
}

export const choose = (c: Choice, n: Near, side: Side): Choice => ({ ...c, first: c.first && side !== 'through', sides: { ...c.sides, [keyOf(n)]: side } })

/** Nothing at the site is in front of the first device. */
export const setFirst = (c: Choice, first: boolean): Choice => ({ ...c, first, sides: first ? Object.fromEntries(Object.entries(c.sides).filter(([, s]) => s !== 'through')) : c.sides })

export const toggleAdd = (c: Choice, n: Near): Choice => ({ ...c, add: c.add.includes(keyOf(n)) ? c.add.filter((k) => k !== keyOf(n)) : [...c.add, keyOf(n)] })

/** It is behind the device for sure. What another switch is behind is asked
 * once it is in Sentinel. */
export const goesBehind = (n: Near, c: Choice) => c.first || n.side === 'behind'

/** What to send, and how many connections that sets. Those nobody can tell
 * yet stay as they are. */
export function toSend(near: Near[], c: Choice) {
  const placed = near.flatMap((n) => {
    const side = sideOf(n, c)
    return n.host_id !== null && side ? [{ host_id: n.host_id, side }] : []
  })
  return { body: { first: c.first, near: placed }, count: placed.filter((p) => p.side !== 'neither').length }
}

export const connections = (n: number) => (n === 1 ? '1 connection' : `${n} connections`)

/** Those that wait for a person. */
export const waiting = (a: Around | undefined) => a?.near.filter((n) => n.host_id !== null && !n.set && n.side !== 'neither').length ?? 0

/** Those to add, as the window that adds several takes them. */
export const candidates = (near: Near[], c: Choice): Candidate[] =>
  near.filter((n) => n.host_id === null && c.add.includes(keyOf(n))).map((n) => ({ key: n.address ?? '', name: n.name, address: n.address ?? '', kind: hostKindOf(n) }))

/** Puts those that were added now behind the device, where that is sure. */
export async function putBehind(host: number, near: Near[], c: Choice, added: Array<{ key: string; id: number }>) {
  const behind = added.filter((a) => near.some((n) => n.address === a.key && goesBehind(n, c)))
  if (behind.length > 0) await api('PUT', `/hosts/${host}/around`, { near: behind.map((a) => ({ host_id: a.id, side: 'behind' })) })
}
