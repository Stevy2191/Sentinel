import { useEffect, useRef, useState, type ReactNode } from 'react'
import { cx } from './cx'
import { useNarrow } from './narrow'

/** On a phone a longer list is cut here, in pixels. */
const PHONE_MOST = 420
/** Not worth a button. */
const LITTLE = 80

export interface ScrollBoxProps {
  /** What is inside, for screen readers. */
  label: string
  /** On a wide screen, take the room left in a card that is a flex column
   * beside a taller one, instead of the height of the list. */
  fill?: boolean
  /** A lower box, for a list above the main thing. */
  low?: boolean
  children: ReactNode
}

/** Keeps a list that grows over time from stretching its page: it takes the
 * height it needs up to a limit, then scrolls inside. It can be focused, so
 * the arrow keys scroll it too. Give a table's head `STICKY_HEAD`. On a phone
 * only the page scrolls: a long list ends in "Show all" there. */
export function ScrollBox({ label, fill, low, children }: ScrollBoxProps) {
  const narrow = useNarrow()
  const inside = useRef<HTMLDivElement>(null)
  const [long, setLong] = useState(false)
  const [all, setAll] = useState(false)
  useEffect(() => {
    const el = inside.current
    if (!narrow || !el) return
    const size = new ResizeObserver(() => setLong(el.offsetHeight > PHONE_MOST + LITTLE))
    size.observe(el)
    return () => size.disconnect()
  }, [narrow])
  const cut = narrow && long && !all
  return (
    <>
      <div
        role="group"
        aria-label={label}
        tabIndex={narrow ? undefined : 0}
        style={cut ? { maxHeight: PHONE_MOST } : undefined}
        className={cx('rounded', narrow ? 'overflow-x-auto overflow-y-hidden' : cx('overflow-auto', low ? 'max-h-64' : 'max-h-96'), fill && 'lg:max-h-none lg:min-h-64 lg:grow lg:basis-0')}
      >
        <div ref={inside}>{children}</div>
      </div>
      {narrow && long && (
        <button type="button" aria-expanded={all} onClick={() => setAll(!all)} className="w-full border-t border-line py-3 text-sm font-medium text-brand">
          {all ? 'Show less' : 'Show all'}
        </button>
      )}
    </>
  )
}
