import { useEffect, useId, useRef, type ReactNode } from 'react'
import { HELD } from '../api/client'
import { cx } from './cx'

export interface ModalProps {
  open: boolean
  onClose: () => void
  title: string
  /** One line under the title: what this dialog does. */
  description?: string
  children: ReactNode
  /** Buttons, right-aligned. Put the main action last. */
  footer?: ReactNode
  size?: 'sm' | 'md' | 'lg' | 'xl'
}

/**
 * Modal built on the native <dialog>: the browser traps focus, makes the page
 * behind it inert, and closes it on Escape. Focus returns to whatever opened
 * it. Clicking the backdrop closes it too.
 */
export function Modal({ open, onClose, title, description, children, footer, size = 'md' }: ModalProps) {
  const ref = useRef<HTMLDialogElement>(null)
  const titleId = useId()
  const descId = useId()

  useEffect(() => {
    const d = ref.current
    if (!d) return
    if (open && !d.open) d.showModal()
    if (!open && d.open) d.close()
  }, [open])

  // What it asked for waits for review, so it is done here.
  const close = useRef(onClose)
  useEffect(() => {
    close.current = onClose
  })
  useEffect(() => {
    if (!open) return
    const held = () => close.current()
    window.addEventListener(HELD, held)
    return () => window.removeEventListener(HELD, held)
  }, [open])

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      aria-describedby={description ? descId : undefined}
      onClose={onClose}
      onCancel={(e) => {
        e.preventDefault()
        onClose()
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose()
      }}
      className={cx(
        'w-full rounded-xl max-md:max-w-[calc(100vw-1.5rem)] border border-line bg-surface p-0 text-fg shadow-2xl backdrop:bg-black/60',
        size === 'sm' ? 'max-w-sm' : size === 'xl' ? 'max-w-5xl' : size === 'lg' ? 'max-w-3xl' : 'max-w-lg',
      )}
    >
      {open && (
        <div className="flex max-h-[85vh] max-md:max-h-[92dvh] flex-col">
          <header className="border-b border-line px-4 py-4 sm:px-6">
            <h2 id={titleId} className="text-lg font-semibold">
              {title}
            </h2>
            {description && (
              <p id={descId} className="mt-1 text-sm text-muted">
                {description}
              </p>
            )}
          </header>
          <div className="min-h-0 flex-1 overflow-y-auto px-4 py-4 sm:px-6">{children}</div>
          {footer && <footer className="flex flex-wrap justify-end gap-2 border-t border-line px-4 py-3 sm:px-6">{footer}</footer>}
        </div>
      )}
    </dialog>
  )
}
