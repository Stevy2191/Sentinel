import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '../api/client'
import type { Place } from '../find/find'
import { LIVE } from '../live/live'

interface Ref {
  id: number
  name: string
}

export interface Dhcp {
  first: string
  last: string
  size: number
  /** In the last 24 hours. */
  used: number
  nearly_full: boolean
}

export interface Subnet {
  network: string
  name: string
  /** A person gave it that name. */
  named: boolean
  vlan: number | null
  vlan_from: 'person' | 'port' | 'switches' | null
  folder_id: number | null
  folder: string | null
  /** A person chose the folder. */
  folder_set: boolean
  routers: Array<{ host: Ref; port: string; address: string }>
  size: number
  /** In the last 30 days, and in the last 24 hours. */
  used: number
  today: number
  dhcp: Dhcp | null
  twice: number
  dns: number
  hidden: boolean
  /** A person wrote something down about it. */
  written: boolean
}

export interface AddressDevice {
  mac: string | null
  name: string | null
  maker: string | null
  host: Ref | null
  place: Place | null
}

export interface Address {
  address: string
  seen: number | null
  today: boolean
  devices: AddressDevice[]
  twice: boolean
  dns: { name: string; points_to: string[] } | null
}

export interface SubnetDetails {
  subnet: Subnet
  parts: Array<{ first: string; used: number }>
  part: string
  addresses: Address[]
}

export interface NeedsLook {
  kind: 'twice' | 'dhcp' | 'dns'
  network: string
  name: string
  address: Address | null
  dhcp: Dhcp | null
}

export interface SubnetRequest {
  network: string
  name: string
  vlan: number | null
  folder_id: number | null
  dhcp_first: string | null
  dhcp_last: string | null
  hidden: boolean
}

/** Tables of routers are read every five minutes. */
const EVERY = 60_000

export const useSubnets = () => useQuery({ queryKey: ['addresses'], queryFn: ({ signal }) => api<Subnet[]>('GET', '/address-use', undefined, signal), refetchInterval: EVERY, meta: LIVE })

export const useNeedsLook = (enabled: boolean) => useQuery({ enabled, queryKey: ['addresses', 'look'], queryFn: ({ signal }) => api<NeedsLook[]>('GET', '/address-use/look', undefined, signal), refetchInterval: EVERY, meta: LIVE })

export const useSubnet = (network: string, part: string | null) =>
  useQuery({
    queryKey: ['addresses', 'subnet', network, part],
    queryFn: ({ signal }) => api<SubnetDetails>('GET', `/address-use/subnet?${new URLSearchParams({ network, ...(part && { part }) })}`, undefined, signal),
    refetchInterval: EVERY,
    // Another part of the same subnet, never another subnet.
    placeholderData: (before) => (before?.subnet.network === network ? before : undefined),
    meta: LIVE,
  })

export function useSaveSubnet() {
  const client = useQueryClient()
  return useMutation({ mutationFn: (s: SubnetRequest) => api('PUT', '/address-use/subnet', s), onSuccess: () => client.invalidateQueries({ queryKey: ['addresses'] }) })
}

export function useForgetSubnet() {
  const client = useQueryClient()
  return useMutation({ mutationFn: (network: string) => api('DELETE', `/address-use/subnet?${new URLSearchParams({ network })}`), onSuccess: () => client.invalidateQueries({ queryKey: ['addresses'] }) })
}

/** What there is to say about it as it is written down now. */
export const requestOf = (s: Subnet): SubnetRequest => ({
  network: s.network,
  name: s.named ? s.name : '',
  vlan: s.vlan_from === 'person' ? s.vlan : null,
  folder_id: s.folder_set ? s.folder_id : null,
  dhcp_first: s.dhcp?.first ?? null,
  dhcp_last: s.dhcp?.last ?? null,
  hidden: s.hidden,
})

/** `10.20.50.0/24` as a piece of a web address, and back. Without dots: the
 * server takes those for the names of files. */
export const slugOf = (network: string) => network.replace(/[./]/g, '-')
export const networkOf = (slug: string) => slug.replace(/-(?=\d+$)/, '/').replaceAll('-', '.')
export const subnetPath = (network: string) => `/tools/addresses/${slugOf(network)}`

/** An address as a number; null when it is none. */
export function numberOf(address: string): number | null {
  const parts = address.trim().split('.')
  if (parts.length !== 4 || !parts.every((p) => /^\d{1,3}$/.test(p) && Number(p) < 256)) return null
  return parts.reduce((n, p) => n * 256 + Number(p), 0)
}

export const textOf = (n: number) => [24, 16, 8, 0].map((s) => Math.floor(n / 2 ** s) % 256).join('.')

/** First and last address, those that nobody can have included. */
export function rangeOf(network: string): [number, number] {
  const [address = '', bits = '32'] = network.split('/')
  const first = numberOf(address) ?? 0
  return [first, first + 2 ** (32 - Number(bits)) - 1]
}

/** Subnets that fit an address, a name, a VLAN, a site or a router. */
export function fitting(all: Subnet[], text: string): Subnet[] {
  const words = text.trim().toLowerCase()
  if (!words) return all
  const address = numberOf(words)
  if (address !== null) {
    return all.filter((s) => {
      const [first, last] = rangeOf(s.network)
      return first <= address && address <= last
    })
  }
  const vlan = /^(?:vlan ?)?(\d{1,4})$/.exec(words)?.[1]
  return all.filter((s) => (vlan !== undefined && s.vlan === Number(vlan)) || [s.network, s.name, s.folder ?? '', ...s.routers.map((r) => r.host.name)].some((t) => t.toLowerCase().includes(words)))
}

export const fitsSubnet = (s: Subnet, text: string) => fitting([s], text).length > 0

export const percent = (part: number, of: number) => (of > 0 ? (part > 0 && part * 100 < of ? '<1%' : `${Math.round((part / of) * 100)}%`) : '—')

export const looks = (s: Subnet) => (s.twice > 0 ? 1 : 0) + (s.dns > 0 ? 1 : 0) + (s.dhcp?.nearly_full ? 1 : 0)

export interface Cell {
  address: string
  /** Its last number. */
  label: string
  /** Nobody can have it. */
  none: boolean
  found: Address | null
}

/** The addresses of a part of a subnet, in order. */
export function cellsOf(network: string, part: string, addresses: Address[]): Cell[] {
  const [first, last] = rangeOf(network)
  const from = numberOf(part) ?? first
  const known = new Map(addresses.map((a) => [a.address, a]))
  return Array.from({ length: Math.min(256, last - from + 1) }, (_, i) => {
    const address = textOf(from + i)
    return { address, label: address.slice(address.lastIndexOf('.') + 1), none: from + i === first || from + i === last, found: known.get(address) ?? null }
  })
}
