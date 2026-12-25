import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'
import type { StateLook } from '../status/states'

/** An internet line, or a link to another site. */
export interface Circuit {
  id: number
  name: string
  provider: string
  reference: string
  phone: string
  used_for: 'primary' | 'backup'
  state: 'up' | 'down' | 'off' | 'unknown'
  port: { id: number; name: string; host_id: number; host_name: string } | null
  /** The site at the other end, or null for the internet. */
  leads_to: number | null
  /** It has one, on a device this person may not see. */
  port_hidden: boolean
  down_bps: number | null
  up_bps: number | null
  /** What was ordered, else the speed of the port. */
  speed_bps: number | null
  in_bps: number | null
  out_bps: number | null
  load_pct: number | null
  notes: string
}

export const useCircuits = (site: number) => useQuery({ queryKey: ['circuits', site], queryFn: ({ signal }) => api<Circuit[]>('GET', `/folders/${site}/circuits`, undefined, signal), meta: LIVE, refetchInterval: 60_000 })

export const CIRCUIT_STATES: Record<Circuit['state'], StateLook> = {
  up: { icon: '✓', word: 'UP', name: 'Up', tone: 'ok' },
  down: { icon: '▼', word: 'DOWN', name: 'Down', tone: 'crit' },
  off: { icon: '–', word: 'OFF', name: 'Turned off on the device', tone: 'muted' },
  unknown: { icon: '?', word: 'UNKNOWN', name: 'Not known: no port chosen, or its device does not answer', tone: 'unkn' },
}

/** What to say on the phone: "Provider A · 0000-A · 555-0100". */
export const contactText = (c: Pick<Circuit, 'provider' | 'reference' | 'phone'>) => [c.provider, c.reference, c.phone].filter(Boolean).join(' · ')

export interface CircuitDraft {
  name: string
  provider: string
  reference: string
  phone: string
  used_for: Circuit['used_for']
  host: string
  port: string
  /** The site at the other end; '' for the internet. */
  to: string
  /** In Mb/s, as typed. */
  down: string
  up: string
  notes: string
}

const MEGA = 1_000_000
const typed = (bps: number | null) => (bps === null ? '' : String(bps / MEGA))

/** Not a number becomes 0, which the server refuses with a reason. */
function speed(text: string): number | null {
  const t = text.trim().replaceAll(',', '')
  if (t === '') return null
  const n = Number(t)
  return Number.isFinite(n) ? Math.round(n * MEGA) : 0
}

export function circuitDraft(c?: Circuit): CircuitDraft {
  return {
    name: c?.name ?? '',
    provider: c?.provider ?? '',
    reference: c?.reference ?? '',
    phone: c?.phone ?? '',
    used_for: c?.used_for ?? 'primary',
    host: String(c?.port?.host_id ?? ''),
    port: String(c?.port?.id ?? ''),
    to: String(c?.leads_to ?? ''),
    down: typed(c?.down_bps ?? null),
    up: typed(c?.up_bps ?? null),
    notes: c?.notes ?? '',
  }
}

export function circuitInput(d: CircuitDraft) {
  return {
    name: d.name,
    provider: d.provider,
    reference: d.reference,
    phone: d.phone,
    used_for: d.used_for,
    port_id: d.port === '' ? null : Number(d.port),
    leads_to: d.to === '' ? null : Number(d.to),
    down_bps: speed(d.down),
    up_bps: speed(d.up),
    notes: d.notes,
  }
}
