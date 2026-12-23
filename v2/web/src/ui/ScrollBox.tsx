import type { ReactNode } from 'react'

export interface ScrollBoxProps {
  /** What is inside, for screen readers. */
  label: string
  children: ReactNode
}

/** Keeps a list that grows over time from stretching its page: it takes the
 * height it needs up to a limit, then scrolls inside. It can be focused, so
 * the arrow keys scroll it too. Give a table's head `STICKY_HEAD`. */
export function ScrollBox({ label, children }: ScrollBoxProps) {
  return (
    <div role="group" aria-label={label} tabIndex={0} className="max-h-96 overflow-auto rounded">
      {children}
    </div>
  )
}
