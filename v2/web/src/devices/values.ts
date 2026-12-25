import type { DeviceValue } from './ports'

/** The highest of a measurement, such as the hottest of the sensors. */
export function highest(values: DeviceValue[], metric: string): DeviceValue | undefined {
  return values.filter((v) => v.metric === metric && v.value !== null).reduce<DeviceValue | undefined>((top, v) => (top && (top.value ?? 0) >= (v.value ?? 0) ? top : v), undefined)
}
