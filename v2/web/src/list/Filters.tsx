import { useEffect, useRef, useState, type ReactNode } from 'react'
import { useHost } from '../host/host'
import { folderPath, useFolders } from '../inventory/queries'
import { Button, cx, useNarrow } from '../ui'

const CONTROL = 'h-10 rounded-md border border-line bg-bg px-3 text-sm text-fg'

export interface FilterBarProps {
  /** Names the row for screen readers. */
  label: string
  search: ReactNode
  /** Always in view, such as the host the list is limited to. */
  chosen?: ReactNode
  /** How many filters are set. */
  on: number
  children: ReactNode
  /** After `chosen`, such as which columns show. */
  more?: ReactNode
}

/** The row above a list. On a phone everything but the search box is behind
 * one button, which says how many filters are set. */
export function FilterBar({ label, search, chosen, on, children, more }: FilterBarProps) {
  const narrow = useNarrow()
  const [open, setOpen] = useState(false)
  return (
    <div className={cx('flex flex-wrap items-center gap-2', narrow && 'gap-y-3')} role="search" aria-label={label}>
      {narrow ? <div className="min-w-0 flex-1">{search}</div> : search}
      {!narrow && children}
      {narrow && (
        <Button aria-expanded={open} onClick={() => setOpen(!open)}>
          Filters
          {on > 0 && <span className="rounded-full bg-primary px-1.5 text-xs tabular-nums leading-5 text-on-primary">{on}</span>}
          <span aria-hidden className="text-xs text-muted">
            {open ? '▴' : '▾'}
          </span>
        </Button>
      )}
      {chosen}
      {!narrow && more}
      {narrow && open && (
        <div className="grid w-full grid-cols-2 items-center gap-2">
          {children}
          {more}
        </div>
      )}
    </div>
  )
}

/** A search box that waits for a pause in typing. */
export function SearchFilter({ value, onChange, placeholder }: { value: string; onChange: (v: string) => void; placeholder: string }) {
  const [text, setText] = useState(value)
  const sent = useRef(value)
  // A view or Back changed it.
  useEffect(() => {
    if (value === sent.current) return
    sent.current = value
    setText(value)
  }, [value])
  useEffect(() => {
    const v = text.trim()
    if (v === sent.current) return
    const t = setTimeout(() => {
      sent.current = v
      onChange(v)
    }, 300)
    return () => clearTimeout(t)
  }, [text, onChange])
  return (
    <input type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder={placeholder} aria-label={placeholder} maxLength={200} className={`${CONTROL} w-full placeholder:text-muted/70 md:w-52`} />
  )
}

export interface SelectFilterProps {
  /** "State" shows as "State: any". */
  label: string
  value: string
  onChange: (v: string) => void
  options: Array<{ value: string; label: string }>
  /** What the empty choice says; "any" unless given. */
  none?: string
}

/** As wide as the choice it shows, so none is cut off. Browsers without
 * `field-sizing` make it as wide as its longest choice. */
export function SelectFilter({ label, value, onChange, options, none = 'any' }: SelectFilterProps) {
  const known = !value || options.some((o) => o.value === value)
  return (
    <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} className={`${CONTROL} max-w-64 [field-sizing:content] max-md:w-full max-md:max-w-none`}>
      <option value="">{label}: {none}</option>
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {label}: {o.label}
        </option>
      ))}
      {/* From an address typed by hand or a site that is gone. */}
      {!known && <option value={value}>{label}: other</option>}
    </select>
  )
}

/** Limits the list to a site and everything in it. */
export function SiteFilter({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const sites = useFolders().data?.filter((f) => f.site) ?? []
  return <SelectFilter label="Site" value={value} onChange={onChange} options={sites.map((f) => ({ value: String(f.id), label: folderPath(f) }))} />
}

/** The host a list is limited to, from a link; a click shows all again. */
export function HostFilter({ id, onClear, clear }: { id: string; onClear: () => void; clear: string }) {
  const host = useHost(Number(id), /^\d+$/.test(id))
  if (!id) return null
  return (
    <button type="button" onClick={onClear} aria-label={clear} className="flex h-10 items-center gap-2 rounded-md bg-nav-active px-3 text-sm hover:bg-nav-active/80">
      Host: {host.data?.name ?? '…'}
      <span aria-hidden>✕</span>
    </button>
  )
}
