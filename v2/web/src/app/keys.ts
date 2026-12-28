import { useEffect, useRef } from 'react'

/** Whether someone is typing, picking, or in a dialog: letters are theirs. */
export function busyTyping(target: EventTarget | null): boolean {
  const el = target instanceof Element ? target : null
  return el?.closest('input:not([type=checkbox]), textarea, select, [contenteditable=true]') != null || document.querySelector('dialog[open]') !== null
}

/** Single-letter shortcuts while a page is open. */
export function useKeys(keys: Record<string, (() => void) | undefined>) {
  const latest = useRef(keys)
  useEffect(() => {
    latest.current = keys
  })
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || busyTyping(e.target)) return
      const run = Object.hasOwn(latest.current, e.key) ? latest.current[e.key] : undefined
      if (!run) return
      // The letter must not land in a box this opens.
      e.preventDefault()
      run()
    }
    document.addEventListener('keydown', press)
    return () => document.removeEventListener('keydown', press)
  }, [])
}

/** The row of a list that has the focus. */
export function focusedRow(): number | null {
  const key = document.activeElement?.closest<HTMLElement>('tr[data-row]')?.dataset.row
  return key === undefined ? null : Number(key)
}
