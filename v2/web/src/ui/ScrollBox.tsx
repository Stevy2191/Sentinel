import type { ReactNode } from 'react'
import { cx } from './cx'

export interface ScrollBoxProps {
  /** What is inside, for screen readers. */
  label: string
  /** On a wide screen, take the room left in a card that is a flex column
   * beside a taller one, instead of the height of the list. */
  fill?: boolean
  children: ReactNode
}

/** Keeps a list that grows over time from stretching its page: it takes the
 * height it needs up to a limit, then scrolls inside. It can be focused, so
 * the arrow keys scroll it too. Give a table's head `STICKY_HEAD`. */
export function ScrollBox({ label, fill, children }: ScrollBoxProps) {
  return (
    <div role="group" aria-label={label} tabIndex={0} className={cx('max-h-96 overflow-auto rounded', fill && 'lg:max-h-none lg:min-h-64 lg:grow lg:basis-0')}>
      {children}
    </div>
  )
}
