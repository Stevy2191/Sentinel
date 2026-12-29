import { useState, type ReactNode } from 'react'
import { FEW, useFound, useSettled, type Picked } from './picking'

interface PickListProps<T> {
  /** Names the search box. */
  label: string
  text: string
  onText: (text: string) => void
  picked: T[]
  onChange: (picked: T[]) => void
  keyOf: (row: T) => number | string
  /** What can be added; undefined while loading. */
  rows: T[] | undefined
  error: Error | null
  most: number
  placeholder?: string
  /** Instead of "Nothing found." */
  none?: ReactNode
  /** What to say beside a row that can be added. */
  note?: (row: T) => string | undefined
  /** Between the chosen ones and the search box. */
  children?: ReactNode
}

/** The chosen things as chips, a search box, and what it finds. */
export function PickList<T extends { name: string }>({ label, text, onText, picked, onChange, keyOf, rows, error, most, placeholder = label, none, note, children }: PickListProps<T>) {
  const full = picked.length >= most
  return (
    <div className="space-y-3 text-sm">
      {picked.length > 0 && (
        <ul aria-label="Chosen" className="flex max-h-32 flex-wrap gap-2 overflow-y-auto">
          {picked.map((p) => (
            <li key={keyOf(p)} className="flex max-w-full items-center gap-1 rounded-md bg-nav-active py-1 pl-3 pr-1">
              <span className="min-w-0 break-words">{p.name}</span>
              <button type="button" aria-label={`Remove ${p.name}`} onClick={() => onChange(picked.filter((x) => keyOf(x) !== keyOf(p)))} className="rounded px-1.5 hover:bg-raised">
                <span aria-hidden>✕</span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {children}
      <input
        type="search"
        value={text}
        onChange={(e) => onText(e.target.value)}
        // Enter would send the form around it.
        onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()}
        aria-label={label}
        placeholder={placeholder}
        maxLength={200}
        className="h-10 w-full rounded-md border border-line bg-bg px-3 text-fg placeholder:text-muted/70"
      />
      <ul aria-label="Found" className="h-40 overflow-y-auto rounded-md border border-line">
        {error ? (
          <li className="px-3 py-2 text-muted">Could not search: {error.message}</li>
        ) : rows?.length === 0 ? (
          <li className="px-3 py-2 text-muted">{none ?? 'Nothing found.'}</li>
        ) : (
          rows?.map((r) => (
            <li key={keyOf(r)}>
              <button type="button" disabled={full} title={full ? `At most ${most}` : undefined} onClick={() => onChange([...picked, r])} className="w-full break-words px-3 py-2 text-left hover:bg-raised disabled:opacity-50">
                <span aria-hidden className="mr-2 text-muted">
                  +
                </span>
                {r.name}
                {note?.(r) && ' '}
                {note?.(r) && <span className="ml-1 text-xs text-muted">{note(r)}</span>}
              </button>
            </li>
          ))
        )}
      </ul>
    </div>
  )
}

interface PickerProps {
  of: 'hosts' | 'services'
  label: string
  picked: Picked[]
  onChange: (picked: Picked[]) => void
  /** Those that cannot be picked, such as the host itself. */
  without?: number[]
  most: number
  placeholder?: string
  /** What to say when nothing is found; `clear` empties the search box. */
  none?: (text: string, clear: () => void) => ReactNode
  /** What to say beside a row that can be added. */
  note?: (row: Picked) => string | undefined
  children?: ReactNode
}

/** Finds hosts or services by typing, and keeps the chosen ones above. */
export function Picker({ of, label, picked, onChange, without = [], most, placeholder, none, note, children }: PickerProps) {
  const [text, setText] = useState('')
  const taken = new Set([...without, ...picked.map((p) => p.id)])
  const settled = useSettled(text)
  const found = useFound(of, settled, taken.size)
  const rows = found.data?.filter((r) => !taken.has(r.id)).slice(0, FEW)
  return (
    <PickList label={label} text={text} onText={setText} picked={picked} onChange={onChange} keyOf={(r) => r.id} rows={rows} error={found.error} most={most} placeholder={placeholder} none={none?.(settled.trim(), () => setText(''))} note={note}>
      {children}
    </PickList>
  )
}
