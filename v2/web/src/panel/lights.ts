import { isTroubled, loadOf, portState, type Port } from '../devices/ports'

export type Light = 'green' | 'white' | 'yellow' | 'off'
/** How it blinks: with traffic, faster when more than half full. */
export type Blink = '' | 'slow' | 'fast'

/** White from 10 Gb/s on, green below, as on the switches themselves. */
export function lightOf(p: Port | undefined): Light {
  if (!p || portState(p) !== 'up') return 'off'
  if (isTroubled(p)) return 'yellow'
  return (p.speed_bps ?? 0) >= 1e10 ? 'white' : 'green'
}

export function blinkOf(p: Port | undefined): Blink {
  const load = p && portState(p) === 'up' ? loadOf(p) : null
  if (load === null || load <= 0.5) return ''
  return load > 50 ? 'fast' : 'slow'
}

/** The words for a port, also for a screen reader. */
export function stateText(p: Port): string {
  if (isTroubled(p)) return (loadOf(p) ?? 0) >= 90 ? 'Up, nearly full' : 'Up, with errors'
  return { up: 'Up', down: 'Down', off: 'Turned off', gone: 'Gone' }[portState(p)]
}
