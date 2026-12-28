import { keepPreviousData, useMutation, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Station } from '../devices/connected'
import type { Jack, WallJack } from '../jacks/jacks'
import { LIVE } from '../live/live'

interface Ref {
  id: number
  name: string
}

export type How = 'port' | 'access_point' | 'switch' | 'arp'

/** Where a device is. `on` and `port` are null when they may not be seen. */
export interface Place {
  on: Ref | null
  port: Ref | null
  vlan: number | null
  how: How
  via: string | null
  since: number
  seen: number
  jack: WallJack | null
}

/** A device that was found. Names are from the network. */
export interface Found {
  /** Null for a host that no switch or router has seen. */
  mac: string | null
  maker: string | null
  made_up: boolean
  host: Ref | null
  in_sentinel: boolean
  serial: string | null
  says: string | null
  addresses: Station['addresses']
  place: Place | null
}

export interface Been {
  on: Ref | null
  port: Ref | null
  jack: WallJack | null
  vlans: number[]
  how: How
  via: string | null
  addresses: string[]
  from: number
  to: number | null
}

export interface WayStep {
  host: Ref | null
  port: Ref | null
  speed_bps: number | null
  used: number | null
  worked_out: boolean
}

export interface Details {
  device: Found
  been: Been[]
  way: WayStep[]
}

export interface Line {
  asked: string
  device: Found | null
  others: number
}

export const useFind = (q: string) =>
  useQuery({
    enabled: q !== '',
    queryKey: ['find', q],
    queryFn: ({ signal }) => api<{ devices: Found[]; more: boolean; jacks: Jack[] }>('GET', `/find?q=${encodeURIComponent(q)}`, undefined, signal),
    placeholderData: q ? keepPreviousData : undefined,
    meta: LIVE,
  })

export const useDetails = (mac: string | null) =>
  useQuery({ enabled: mac !== null, queryKey: ['find', 'device', mac], queryFn: ({ signal }) => api<Details>('GET', `/find/${encodeURIComponent(mac ?? '')}`, undefined, signal), meta: LIVE })

export const useFindList = () => useMutation({ mutationFn: (lines: string[]) => api<Line[]>('POST', '/find/list', { lines }) })

/** Its name in Sentinel, what it tells switches, in DNS, or over NetBIOS. */
export function nameOf(d: Pick<Found, 'host' | 'says' | 'addresses'>): string | null {
  return d.host?.name ?? d.says ?? d.addresses.find((a) => a.dns)?.dns ?? d.addresses.find((a) => a.netbios)?.netbios ?? null
}

/** What to call it when it has no name. */
export const titleOf = (d: Found) => nameOf(d) ?? d.addresses[0]?.address ?? d.mac ?? 'Device'

export const makerOf = (d: Pick<Found, 'maker' | 'made_up'>) => d.maker ?? (d.made_up ? 'Hidden by the device' : null)

/** What there is to add to the port; empty when it is on the port itself. */
export function wayTo({ how, via }: Pick<Place, 'how' | 'via'>): string {
  if (how === 'arp') return 'Only its address is known'
  if (via) return `Through ${via}`
  return how === 'access_point' ? 'Through an access point' : how === 'switch' ? 'Behind another switch' : ''
}

/** "core-sw-02 0/3", for a file. */
export const placeText = (p: Pick<Place, 'on' | 'port'> | null) => (p ? (p.on ? [p.on.name, p.port?.name].filter(Boolean).join(' ') : 'A device you cannot see') : '')

/** The form to watch it, with what is known filled in. */
export function addLink(d: Found, back: string): string | null {
  const [first] = d.addresses
  if (d.in_sentinel || !first) return null
  return `/config/hosts/new?${new URLSearchParams({ what: 'device', address: first.address, name: nameOf(d) ?? first.address, back })}`
}

/** Lines that say something. */
export const linesOf = (text: string) =>
  text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)

export const MOST_LINES = 500
