import { useEffect, useId, useState } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import { cx } from '../ui'
import { valueName, type GraphValue } from './graphs'

interface ValuePickerProps {
  /** Already in the graph. */
  taken: number[]
  full: boolean
  onPick: (value: GraphValue) => void
}

/** Finds a value by the names of its host, port or service. */
export function ValuePicker({ taken, full, onPick }: ValuePickerProps) {
  const [typed, setTyped] = useState('')
  const [asked, setAsked] = useState('')
  const [at, setAt] = useState(0)
  const list = useId()
  useEffect(() => {
    const timer = setTimeout(() => setAsked(typed.trim()), 200)
    return () => clearTimeout(timer)
  }, [typed])
  const open = typed.trim().length >= 2
  const found = useQuery({
    enabled: asked.length >= 2,
    queryKey: ['graphs', 'values', asked],
    queryFn: ({ signal }) => api<GraphValue[]>('GET', `/graphs/values?q=${encodeURIComponent(asked)}`, undefined, signal),
    placeholderData: keepPreviousData,
  })
  // Enter must not pick something of the search before.
  const settled = asked === typed.trim() && !found.isPlaceholderData
  const rows = (open && found.data ? found.data : []).filter((v) => !taken.includes(v.id))
  const here = Math.min(at, rows.length - 1)
  const pick = (v: GraphValue) => {
    onPick(v)
    setAt(0)
  }
  return (
    <div className="relative">
      <input
        type="search"
        role="combobox"
        aria-label="Add a value"
        aria-expanded={open}
        aria-controls={list}
        aria-activedescendant={rows[here] ? `${list}-${rows[here].id}` : undefined}
        autoComplete="off"
        disabled={full}
        placeholder={full ? 'A graph has at most 8 values' : 'Add: host, port or value'}
        value={typed}
        onChange={(e) => {
          setTyped(e.target.value)
          setAt(0)
        }}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault()
            setAt(Math.max(0, Math.min(rows.length - 1, here + (e.key === 'ArrowDown' ? 1 : -1))))
          } else if (e.key === 'Enter') {
            e.preventDefault()
            if (settled && rows[here]) pick(rows[here])
          } else if (e.key === 'Escape') setTyped('')
        }}
        className="h-10 w-full rounded-md border border-line bg-bg px-3 text-sm placeholder:text-muted/70 disabled:opacity-50"
      />
      {open && !full && (
        <ul id={list} role="listbox" aria-label="Values found" className="absolute z-20 mt-1 max-h-80 w-full overflow-y-auto rounded-lg border border-line bg-surface p-1 shadow-2xl">
          {rows.map((v, i) => (
            <li
              key={v.id}
              id={`${list}-${v.id}`}
              role="option"
              aria-selected={i === here}
              onPointerEnter={() => setAt(i)}
              // Not on the click: the field would lose the focus first.
              onPointerDown={(e) => e.preventDefault()}
              onClick={() => pick(v)}
              className={cx('cursor-pointer rounded-md px-3 py-1.5 text-sm', i === here && 'bg-raised')}
            >
              <span className="block truncate font-medium">{v.host}</span>
              <span className="block truncate text-muted">{valueName(v)}</span>
            </li>
          ))}
          {rows.length === 0 && (
            <li className="px-3 py-2 text-sm text-muted">{found.isError ? `The search failed: ${found.error.message}` : !settled || found.isPending ? 'Searching…' : 'Nothing measured has this name.'}</li>
          )}
        </ul>
      )}
    </div>
  )
}
