import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { Button } from './Button'
import { cx } from './cx'

export interface PopoverProps {
  /** On the button. */
  label: ReactNode
  /** Names the panel for screen readers. */
  title: string
  /** Which edge of the button the panel lines up with. */
  align?: 'left' | 'right'
  /** The panel; `close` puts the keyboard back on the button. */
  children: (close: () => void) => ReactNode
}

/** A button with a small panel under it. Escape or a click elsewhere closes it. */
export function Popover({ label, title, align = 'right', children }: PopoverProps) {
  const [open, setOpen] = useState(false)
  const box = useRef<HTMLDivElement>(null)
  const button = useRef<HTMLDivElement>(null)
  const id = useId()
  const close = () => {
    setOpen(false)
    button.current?.querySelector('button')?.focus()
  }
  useEffect(() => {
    if (!open) return
    const outside = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', outside)
    return () => document.removeEventListener('pointerdown', outside)
  }, [open])
  return (
    <div
      ref={box}
      className="relative"
      onKeyDown={(e) => {
        if (open && e.key === 'Escape') close()
      }}
    >
      <div ref={button}>
        <Button aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen((o) => !o)}>
          {label}
          <span aria-hidden className="text-xs text-muted">
            ▾
          </span>
        </Button>
      </div>
      {open && (
        <div id={id} role="dialog" aria-label={title} className={cx('absolute z-30 mt-1 max-h-96 w-72 max-w-[calc(100vw-2rem)] overflow-y-auto rounded-lg border border-line bg-surface p-3 shadow-2xl', align === 'left' ? 'left-0' : 'right-0')}>
          {children(close)}
        </div>
      )}
    </div>
  )
}
