import type { DeviceValue } from './ports'

/** The highest of a measurement, such as the hottest of the sensors. */
export function highest(values: DeviceValue[], metric: string): DeviceValue | undefined {
  return values.filter((v) => v.metric === metric && v.value !== null).reduce<DeviceValue | undefined>((top, v) => (top && (top.value ?? 0) >= (v.value ?? 0) ? top : v), undefined)
}

/** What a UPS runs on, in a word. */
/** A sensor the device only gives a number is "Sensor 8". */
export const sensorName = (name: string) => (/^\d+$/.test(name) ? `Sensor ${name}` : name)

export function powerWord(text: string): string {
  if (/^on battery/i.test(text)) return 'Battery'
  if (/^on utility/i.test(text)) return 'Utility'
  if (/bypass/i.test(text)) return 'Bypass'
  return /does not know/.test(text) ? 'Unknown' : 'Off'
}
