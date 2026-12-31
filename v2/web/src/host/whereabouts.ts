import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { HostState } from '../status/states'
import type { SiteRef } from '../status/types'

interface Named {
  id: number
  name: string
}

/** A time at a site, in Unix seconds. */
export interface AtSite {
  site: SiteRef
  /** Null when it is gone, or this person may not see it. */
  switch: Named | null
  port: Named | null
  since: number
  seen: number
  until: number | null
}

/** Where a host runs, by the switches that have it. */
export interface Whereabouts {
  home: SiteRef | null
  now: AtSite | null
  away: boolean
  /** Never seen at its own site: it is likely in the wrong folder. */
  always_there: boolean
  cannot_tell: { why: 'unread' | 'behind' | 'both'; site: SiteRef; other: SiteRef | null } | null
  /** The latest first. */
  before: AtSite[]
}

export interface Moved {
  home: SiteRef | null
  site: SiteRef | null
  hosts: Array<{ host: Named; state: HostState; switch: Named | null; port: Named | null; since: number; until: number | null }>
}

export const useWhereabouts = (host: number) => useQuery({ queryKey: ['host', host, 'whereabouts'], queryFn: ({ signal }) => api<Whereabouts>('GET', `/hosts/${host}/whereabouts`, undefined, signal), meta: LIVE, refetchInterval: 60_000 })

/** The servers that a problem says run at another site. */
export const useMoved = (problem: number) => useQuery({ queryKey: ['problems', 'moved', problem], queryFn: ({ signal }) => api<Moved>('GET', `/problems/${problem}/moved`, undefined, signal), meta: LIVE, refetchInterval: 60_000 })

/** Whether there is anything to say: most hosts never move. */
export const worthSaying = (w: Whereabouts) => w.away || w.always_there || w.cannot_tell !== null || w.before.length > 0

/** Each move with its time, the latest first. */
export function moves(w: Pick<Whereabouts, 'now' | 'before'>): Array<{ from: string; to: string; at: number }> {
  const stays = [...(w.now ? [w.now] : []), ...w.before]
  return stays.flatMap((s, i) => {
    const from = stays[i + 1]
    return from && from.site.id !== s.site.id ? [{ from: from.site.name, to: s.site.name, at: s.since }] : []
  })
}

/** Why Sentinel cannot say where a host is. */
export function unclearText({ why, site, other }: NonNullable<Whereabouts['cannot_tell']>): string {
  if (why === 'both') return `Switches at ${site.name} and ${other?.name ?? 'another site'} have it at the same time, as with a copy made for a test.`
  if (why === 'behind') return `It is behind a switch at ${site.name} that Sentinel does not read.`
  return `It is somewhere behind the link to ${site.name}, but no switch that Sentinel reads there has it.`
}

/** To filter hosts by it. */
export const AWAY = [{ value: 'true', label: 'another site than its own' }]
