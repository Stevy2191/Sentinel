import { useEffect, useRef, useState } from 'react'
import { useHost } from '../host/host'
import { folderPath, useFolders } from '../inventory/queries'

const CONTROL = 'h-10 rounded-md border border-line bg-bg px-3 text-sm text-fg'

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
    <input type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder={placeholder} aria-label={placeholder} maxLength={200} className={`${CONTROL} w-full placeholder:text-muted/70 sm:w-52`} />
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
    <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} className={`${CONTROL} max-w-64 [field-sizing:content]`}>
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
