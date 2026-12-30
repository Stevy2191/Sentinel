import type { CSSProperties } from 'react'
import type { PageBox } from './boxes'

/** Rows of 64 pixels and 12 columns on a computer; on a phone the boxes are
 * below each other. */
export const GRID = 'grid grid-cols-[minmax(0,1fr)] gap-4 lg:grid-cols-[repeat(12,minmax(0,1fr))] lg:auto-rows-[64px]'

/** Where a box goes, for `PLACE`. */
export const placeOf = ({ x, y, w, h }: Pick<PageBox, 'x' | 'y' | 'w' | 'h'>) => ({ '--c': `${x + 1} / span ${w}`, '--r': `${y + 1} / span ${h}` }) as CSSProperties

export const PLACE = 'lg:[grid-column:var(--c)] lg:[grid-row:var(--r)]'

export const TILE = 'relative flex min-w-0 flex-col rounded-lg bg-surface light-edge px-4 py-3.5 sm:px-5'
