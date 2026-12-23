import { useEffect, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'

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
    <input type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder={placeholder} aria-label={placeholder} maxLength={200} className={`${CONTROL} w-full placeholder:text-muted/70 sm:w-64`} />
  )
}

export interface SelectFilterProps {
  /** "State" shows as "State: any". */
  label: string
  value: string
  onChange: (v: string) => void
  options: Array<{ value: string; label: string }>
}

export function SelectFilter({ label, value, onChange, options }: SelectFilterProps) {
  const known = !value || options.some((o) => o.value === value)
  return (
    <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)} className={`${CONTROL} max-w-full`}>
      <option value="">{label}: any</option>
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

interface Folder {
  id: number
  path: string[]
  site: object | null
}

/** Limits the list to a site and everything in it. */
export function SiteFilter({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const folders = useQuery({ queryKey: ['folders'], queryFn: ({ signal }) => api<Folder[]>('GET', '/folders', undefined, signal), staleTime: 60_000 })
  const sites = folders.data?.filter((f) => f.site) ?? []
  return <SelectFilter label="Site" value={value} onChange={onChange} options={sites.map((f) => ({ value: String(f.id), label: f.path.slice(1).join(' / ') || (f.path[0] ?? '') }))} />
}
