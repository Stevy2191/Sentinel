import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'

interface Ref {
  id: number
  name: string
}

/** Something that a device has in its tables. Names are from the network. */
export interface Station {
  mac: string
  maker: string | null
  /** It made its MAC address up, as phones do on Wi-Fi. */
  made_up: boolean
  /** The host it is, for those who may see that. */
  host: Ref | null
  /** More hosts with its address. */
  also: Ref[]
  in_sentinel: boolean
  /** What it calls itself over LLDP or CDP. */
  says: string | null
  addresses: Array<{ address: string; dns: string | null; netbios: string | null }>
  port: Ref | null
  vlan: number | null
  how: 'port' | 'access_point' | 'switch' | 'arp'
  /** The access point or switch on that port. */
  via: string | null
  since: number
  seen: number
}

export const useConnected = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'connected'], queryFn: ({ signal }) => api<{ stations: Station[] }>('GET', `/hosts/${host}/connected`, undefined, signal), meta: LIVE })

/** Its name in Sentinel, what it tells switches, in DNS, or over NetBIOS. */
export function nameOf(s: Station): string | null {
  return s.host?.name ?? s.says ?? s.addresses.find((a) => a.dns)?.dns ?? s.addresses.find((a) => a.netbios)?.netbios ?? null
}

/** How many stations are on each port, without those of an access point or
 * switch that is known. */
export function onEachPort(all: Station[]): Map<number, number> {
  const out = new Map<number, number>()
  for (const s of all) if (s.port && !s.via) out.set(s.port.id, (out.get(s.port.id) ?? 0) + 1)
  return out
}

/** What there is to say about the way to it; empty when it is alone on its port. */
export function wayTo(s: Station, onPort: number): string {
  if (s.how === 'arp') return 'Not seen by a switch'
  if (s.via) return `Through ${s.via}`
  return onPort > 1 ? `1 of ${onPort} on this port` : ''
}

/** Whether a search finds it; a MAC address in any way of writing it. */
export function finds(s: Station, typed: string): boolean {
  const text = typed.trim().toLowerCase()
  if (!text) return true
  const words = [s.port?.name, nameOf(s), ...s.also.map((h) => h.name), s.maker, s.via, ...s.addresses.flatMap((a) => [a.address, a.dns, a.netbios])]
  if (words.some((w) => w?.toLowerCase().includes(text))) return true
  const mac = text.replace(/[:.\-\s]/g, '')
  return /^[0-9a-f]{4,12}$/.test(mac) && s.mac.replaceAll(':', '').includes(mac)
}

/** The form to watch it, with what is known filled in. */
export function addStationLink(s: Station, folder: number, from: number): string | null {
  const [first] = s.addresses
  if (s.in_sentinel || !first) return null
  return `/config/hosts/new?${new URLSearchParams({ what: 'device', folder: String(folder), address: first.address, name: nameOf(s) ?? first.address, back: `/hosts/${from}?tab=neighbors&show=all` })}`
}
