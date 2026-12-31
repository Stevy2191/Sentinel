import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { Button } from './Button'

/** Around the panel, in pixels. */
const GAP = 4
/** Its height at most. */
const MOST = 384

export interface PopoverProps {
  /** On the button. */
  label: ReactNode
  /** Names the panel for screen readers. */
  title: string
  /** Which edge of the button the panel lines up with. */
  align?: 'left' | 'right'
  /** Of the button. */
  size?: 'sm' | 'md'
  /** Small and round, for a list. */
  chip?: boolean
  /** The panel; `close` puts the keyboard back on the button. */
  children: (close: () => void) => ReactNode
}

/** A button with a small panel under it, or above it where there is more room.
 * It lies on top of everything, so no dialog or list cuts it off. Escape or a
 * click elsewhere closes it. */
export function Popover({ label, title, align = 'right', size: high, chip, children }: PopoverProps) {
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLDivElement>(null)
  const panel = useRef<HTMLDivElement>(null)
  const id = useId()
  const close = () => {
    setOpen(false)
    button.current?.querySelector('button')?.focus()
  }
  useEffect(() => {
    if (!open) return
    // On the click, not the press: without the panel the page can get
    // shorter, and what was pressed would move away from under the pointer.
    const outside = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false)
    }
    // Not on the panel: choosing something can take away what had the focus.
    const escape = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      // Else a dialog around it closes too.
      e.preventDefault()
      setOpen(false)
      button.current?.querySelector('button')?.focus()
    }
    document.addEventListener('click', outside, true)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('click', outside, true)
      document.removeEventListener('keydown', escape)
    }
  }, [open])
  useLayoutEffect(() => {
    const el = panel.current
    if (!open || !el) return
    el.setAttribute('popover', 'manual')
    el.showPopover?.()
    const place = () => {
      const at = button.current?.getBoundingClientRect()
      if (!at) return
      const below = window.innerHeight - at.bottom - 2 * GAP
      const above = at.top - 2 * GAP
      el.style.maxHeight = `${Math.min(MOST, Math.max(below, above))}px`
      const height = el.offsetHeight
      el.style.top = `${height <= below || below >= above ? at.bottom + GAP : at.top - GAP - height}px`
      const left = align === 'left' ? at.left : at.right - el.offsetWidth
      el.style.left = `${Math.max(GAP, Math.min(left, window.innerWidth - el.offsetWidth - GAP))}px`
    }
    place()
    // Its list can load, and the page behind it can move.
    const size = new ResizeObserver(place)
    size.observe(el)
    window.addEventListener('scroll', place, true)
    window.addEventListener('resize', place)
    return () => {
      size.disconnect()
      window.removeEventListener('scroll', place, true)
      window.removeEventListener('resize', place)
    }
  }, [open, align])
  return (
    <div ref={box}>
      <div ref={button}>
        {chip ? (
          <button type="button" title={title} aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen((o) => !o)} className="rounded-full px-1.5 py-0.5 text-xs text-brand hover:bg-raised">
            {label}
          </button>
        ) : (
          <Button size={high} className="max-md:w-full" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen((o) => !o)}>
            {label}
            <span aria-hidden className="text-xs text-muted">
              ▾
            </span>
          </Button>
        )}
      </div>
      {open && (
        <div ref={panel} id={id} role="dialog" aria-label={title} className="fixed inset-auto z-30 m-0 w-72 max-w-[calc(100vw-1rem)] overflow-y-auto rounded-lg border border-line bg-surface p-3 text-fg shadow-2xl">
          {children(close)}
        </div>
      )}
    </div>
  )
}
