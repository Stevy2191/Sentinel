import { C4500X16 } from './C4500X'
import { Es24250W, Es24500W, Es48500W, Es48750W, Es8150W } from './EdgeSwitch'
import { Es16Xg } from './Es16Xg'
import type { DrawingEntry } from './kit'
import { UdmSe } from './UdmSe'
import { UswPro48Poe } from './UswPro48Poe'

/** The realistic drawings by the key `layout.ts` gives a unit. */
export const DRAWINGS: Record<string, DrawingEntry> = {
  'udm-se': { component: UdmSe, width: 1108, height: 112 },
  'usw-pro-48-poe': { component: UswPro48Poe, width: 1108, height: 112 },
  'es-16-xg': { component: Es16Xg, width: 1110, height: 96 },
  'es-8-150w': { component: Es8150W, width: 760, height: 96 },
  'es-24-250w': { component: Es24250W, width: 1160, height: 96 },
  'es-24-500w': { component: Es24500W, width: 1160, height: 96 },
  'es-48-500w': { component: Es48500W, width: 1160, height: 96 },
  'es-48-750w': { component: Es48750W, width: 1200, height: 96 },
  'c4500x-16': { component: C4500X16, width: 1120, height: 96 },
}
