import type { ComponentType } from 'react'
import { isTroubled, type Port } from '../../devices/ports'
import type { Unit } from '../layout'
import { blinkOf, lightOf, type Blink, type Light } from '../lights'
import type { CagePort, Hit } from './parts'

export interface DrawingProps {
  unit: Unit
  /** Sentinel does not hear from the device: every light is off. */
  dark: boolean
  onOpen: (port: Port) => void
}

export interface DrawingEntry {
  component: ComponentType<DrawingProps>
  /** Its size at 100 percent, in pixels. */
  width: number
  height: number
}

/** What every drawing asks about its ports, by the number printed on them. */
export function kit({ unit, dark, onOpen }: DrawingProps) {
  const lit = (p: Port | undefined): Light => (dark ? 'off' : lightOf(p))
  const blink = (p: Port | undefined): Blink => (dark ? '' : blinkOf(p))
  const hitOf = (port: Port | undefined): Hit => ({ port, onOpen, alert: !dark && !!port && isTroubled(port) })
  const cageOf = (p: Port | undefined): CagePort => ({ hit: hitOf(p), light: lit(p), flicker: blink(p) })
  const main = (n: number) => unit.main.get(n)
  return {
    hit: (n: number) => hitOf(main(n)),
    light: (n: number) => lit(main(n)),
    fl: (n: number) => blink(main(n)),
    cage: (n: number) => cageOf(main(n)),
    /** A port of the module in a slot. */
    mcage: (slot: number, n: number) => cageOf(unit.modules.get(slot)?.get(n)),
    hasModule: (slot: number) => (unit.modules.get(slot)?.size ?? 0) > 0,
  }
}
