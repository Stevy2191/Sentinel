import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { LIVE } from '../live/live'

/** A part of a device. All text is from the device. */
export interface Part {
  name: string
  kind: 'chassis' | 'module' | 'power_supply' | 'fan' | 'optic'
  description: string | null
  maker: string | null
  model: string | null
  serial: string | null
  hardware: string | null
  firmware: string | null
  version: string | null
  first_seen: number
  gone_at: number | null
}

export interface PartChange {
  /** The part; `device` is the device itself. */
  item: string
  /** Empty when the part came or went. */
  field: string
  before: string | null
  after: string | null
  at: number
}

export const useInventory = (host: number, enabled = true) =>
  useQuery({ enabled, queryKey: ['host', host, 'inventory'], queryFn: ({ signal }) => api<{ parts: Part[]; changes: PartChange[] }>('GET', `/hosts/${host}/inventory`, undefined, signal), meta: LIVE })

export const KINDS: Record<Part['kind'], string> = { chassis: 'Chassis', module: 'Module', power_supply: 'Power supply', fan: 'Fan', optic: 'Optic' }

const FIELDS: Record<string, string> = {
  vendor: 'Vendor',
  maker: 'Maker',
  model: 'Model',
  os: 'Software',
  version: 'Software version',
  firmware: 'Firmware',
  hardware: 'Hardware version',
  serial: 'Serial number',
  name: 'Its own name',
  location: 'Location',
  contact: 'Contact',
  description: 'Description',
  kind: 'Kind',
}

/** What changed: "Software version", "Slot 2: serial number", "Slot 2". */
export function whatChanged(c: Pick<PartChange, 'item' | 'field'>): string {
  const field = FIELDS[c.field] ?? c.field.replaceAll('_', ' ')
  if (c.item === 'device') return field || 'The device'
  return field ? `${c.item}: ${field.charAt(0).toLowerCase()}${field.slice(1)}` : c.item
}

/** Its software where it has some, else its firmware, else its revision. */
export const versionOf = (p: Pick<Part, 'version' | 'firmware' | 'hardware'>) => p.version || p.firmware || p.hardware || ''

/** With its maker, unless the model says it. */
export function modelOf(p: Pick<Part, 'maker' | 'model' | 'description'>): string {
  if (!p.model) return p.description ?? ''
  return p.maker && !p.model.toLowerCase().startsWith(p.maker.toLowerCase()) ? `${p.maker} ${p.model}` : p.model
}
