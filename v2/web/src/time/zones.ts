/** Every time zone this browser knows, with `current` even if it does not. */
export function timeZones(current?: string): string[] {
  const all = Intl.supportedValuesOf('timeZone')
  const list = all.includes('UTC') ? all : ['UTC', ...all]
  return current && !list.includes(current) ? [current, ...list] : list
}
