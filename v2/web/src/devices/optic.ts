import { formatValue } from '../status/graph'
import type { Port } from './ports'

/** One value of an optic, with the limits its maker gave it. */
export interface OpticValue {
  name: string
  value: string
  /** "Fine from −14.4 to 0.5 dBm", or what its kind needs when the device
   * names no limits; empty when that is not known either. */
  range: string
  beyond: boolean
}

const VALUES = [
  ['Light in', 'port.light_in', 'dBm'],
  ['Light out', 'port.light_out', 'dBm'],
  ['Temperature', 'port.optic_temp', 'C'],
] as const

/** Received light that is as good as none. */
const DARK = -40

export function opticOf({ values }: Pick<Port, 'values'>): OpticValue[] {
  return VALUES.flatMap(([name, metric, unit]) => {
    const v = values[metric]
    if (v === undefined) return []
    const [low, high] = [values[`${metric}_low`], values[`${metric}_high`]]
    const say = (n: number) => formatValue(n, unit)
    // What the kind of optic is made for: not said by the device.
    const needs = low === undefined ? values[`${metric}_needs`] : undefined
    const range = needs !== undefined ? `Its type needs ${say(needs)} or more` : low !== undefined && high !== undefined ? `Fine from ${say(low)} to ${say(high)}` : low !== undefined ? `Fine from ${say(low)}` : high !== undefined ? `Fine up to ${say(high)}` : ''
    return [{ name, value: unit === 'dBm' && v <= DARK ? 'None' : say(v), range, beyond: (needs !== undefined && v < needs) || (low !== undefined && v < low) || (high !== undefined && v > high) }]
  })
}

/** Power over Ethernet of a port in words; `null` when the device does not say. */
export function poeOf({ poe, values }: Pick<Port, 'poe' | 'values'>): string | null {
  const watts = values['port.poe_power']
  if (poe === 'on' || (poe === null && watts)) return watts === undefined ? 'On' : `On, ${formatValue(watts, 'W')}`
  if (poe === 'waiting') return 'On, nothing takes power'
  return poe === 'off' ? 'Off' : poe === 'fault' ? 'Fault' : poe === 'test' ? 'In a test mode' : null
}

/** For the list: the watts, or what is wrong. */
export function poeShort(p: Pick<Port, 'poe' | 'values'>): string {
  const watts = p.values['port.poe_power']
  if (p.poe === 'fault') return 'Fault'
  return watts ? formatValue(watts, 'W') : p.poe === 'on' ? 'On' : '—'
}
