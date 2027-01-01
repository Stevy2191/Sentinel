import { cx } from '../ui'
import type { Tone } from './types'

/** What the sheet and its editor draw alike. */
export const TONES: Record<Tone, string> = { strong: 'font-medium', quiet: 'text-paper-quiet', good: 'font-medium text-paper-good', warn: 'font-medium text-paper-warn', bad: 'font-medium text-paper-bad' }
export const COLUMN_HEAD = 'whitespace-nowrap px-2 pb-1.5 font-medium first:pl-0 last:pr-0'
export const figureGrid = (n: number) => cx('grid grid-cols-2 gap-2.5', n === 3 ? 'sm:grid-cols-3' : n === 5 ? 'sm:grid-cols-5' : 'sm:grid-cols-4')
