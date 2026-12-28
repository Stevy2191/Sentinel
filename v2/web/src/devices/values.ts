import type { DeviceValue } from './ports'

/** The highest of a measurement, such as the hottest of the sensors. */
export function highest(values: DeviceValue[], metric: string): DeviceValue | undefined {
  return values.filter((v) => v.metric === metric && v.value !== null).reduce<DeviceValue | undefined>((top, v) => (top && (top.value ?? 0) >= (v.value ?? 0) ? top : v), undefined)
}

/** A sensor the device only gives a number is "Sensor 8". */
export const sensorName = (name: string) => (/^\d+$/.test(name) ? `Sensor ${name}` : name)

/** What a UPS runs on, in a word. */
export function powerWord(text: string): string {
  if (/^on battery/i.test(text)) return 'Battery'
  if (/^on utility/i.test(text)) return 'Utility'
  if (/bypass/i.test(text)) return 'Bypass'
  return /does not know/.test(text) ? 'Unknown' : 'Off'
}

export interface Supply {
  name: string
  /** In percent; `null` when the printer only has a word for it. */
  left: number | null
  word: string
}

/** Read this much earlier than the rest: a cartridge that is not there any more. */
const OLD = 1800

/** Toner, drum and the like, the least first, then those in words. */
export function suppliesOf(values: DeviceValue[]): Supply[] {
  const last = Math.max(0, ...values.map((v) => v.at))
  return values
    .filter((v) => v.metric === 'supply_pct' && v.at >= last - OLD)
    .map((v) => ({ name: v.label || v.instance, left: v.text === null ? v.value : null, word: v.text ?? '' }))
    .sort((a, b) => (a.left ?? 101) - (b.left ?? 101) || a.name.localeCompare(b.name))
}

/** What a printer complains about, short enough for a tile. */
export function printerWord(text: string): { word: string; more: string } {
  const [first = '', ...rest] = text.split(', ')
  return { word: first, more: rest.join(', ') }
}
