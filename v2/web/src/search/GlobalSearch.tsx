import { useEffect, useState } from 'react'
import { SearchDialog } from './SearchDialog'

/** The search box in the top bar; "/" opens it from anywhere. */
export function GlobalSearch() {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement
      const typing = el.closest('input, textarea, select, [contenteditable]') !== null
      const slash = e.key === '/' && !e.ctrlKey && !e.metaKey && !e.altKey && !typing
      const k = e.key.toLowerCase() === 'k' && (e.ctrlKey || e.metaKey)
      // Not over another dialog.
      if ((!slash && !k) || document.querySelector('dialog[open]')) return
      e.preventDefault()
      setOpen(true)
    }
    document.addEventListener('keydown', key)
    return () => document.removeEventListener('keydown', key)
  }, [])
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen(true)}
        aria-label="Search"
        aria-keyshortcuts="/"
        className="flex h-9 items-center gap-2 rounded-md border border-line bg-bg px-2.5 text-sm text-muted hover:border-brand sm:w-64"
      >
        <svg aria-hidden viewBox="0 0 16 16" className="h-4 w-4 shrink-0" fill="none" stroke="currentColor" strokeWidth="1.5">
          <circle cx="7" cy="7" r="4.5" />
          <path d="m10.5 10.5 3.5 3.5" strokeLinecap="round" />
        </svg>
        <span className="hidden flex-1 truncate text-left sm:block">Search hosts, IPs, help…</span>
        <kbd className="hidden rounded border border-line px-1.5 text-xs sm:block">/</kbd>
      </button>
      {open && <SearchDialog onClose={() => setOpen(false)} />}
    </>
  )
}
