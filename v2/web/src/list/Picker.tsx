import { useEffect, useState, type ReactNode } from 'react'
import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { HostStatus, PageOf, ServiceStatus } from '../status/types'

const FEW = 20

export interface Picked {
  id: number
  name: string
}

interface PickerProps {
  of: 'hosts' | 'services'
  /** Names the search box. */
  label: string
  picked: Picked[]
  onChange: (picked: Picked[]) => void
  /** Those that cannot be picked, such as the host itself. */
  without?: number[]
  most: number
  children?: ReactNode
}

const asHost = (h: HostStatus): Picked => ({ id: h.id, name: h.name })
const asService = (s: ServiceStatus): Picked => ({ id: s.id, name: `${s.host.name}: ${s.name}` })

/** Finds hosts or services by typing, and keeps the chosen ones above. */
export function Picker({ of, label, picked, onChange, without = [], most, children }: PickerProps) {
  const [text, setText] = useState('')
  const [asked, setAsked] = useState('')
  useEffect(() => {
    const t = setTimeout(() => setAsked(text.trim()), 200)
    return () => clearTimeout(t)
  }, [text])
  const path = `/status/${of}?sort=name&limit=${FEW + most}&q=${encodeURIComponent(asked)}`
  const found = useQuery({
    queryKey: ['picker', path],
    queryFn: async ({ signal }) => (of === 'hosts' ? (await api<PageOf<HostStatus>>('GET', path, undefined, signal)).items.filter((h) => !h.is_sentinel).map(asHost) : (await api<PageOf<ServiceStatus>>('GET', path, undefined, signal)).items.map(asService)),
    placeholderData: keepPreviousData,
    staleTime: 10_000,
  })
  const taken = new Set([...without, ...picked.map((p) => p.id)])
  const rows = found.data?.filter((r) => !taken.has(r.id)).slice(0, FEW)
  const full = picked.length >= most
  return (
    <div className="space-y-3 text-sm">
      {picked.length > 0 && (
        <ul aria-label="Chosen" className="flex max-h-32 flex-wrap gap-2 overflow-y-auto">
          {picked.map((p) => (
            <li key={p.id} className="flex max-w-full items-center gap-1 rounded-md bg-nav-active py-1 pl-3 pr-1">
              <span className="min-w-0 break-words">{p.name}</span>
              <button type="button" aria-label={`Remove ${p.name}`} onClick={() => onChange(picked.filter((x) => x.id !== p.id))} className="rounded px-1.5 hover:bg-raised">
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
        onChange={(e) => setText(e.target.value)}
        // Enter would send the form around it.
        onKeyDown={(e) => e.key === 'Enter' && e.preventDefault()}
        aria-label={label}
        placeholder={label}
        maxLength={200}
        className="h-10 w-full rounded-md border border-line bg-bg px-3 text-fg placeholder:text-muted/70"
      />
      <ul aria-label="Found" className="h-52 overflow-y-auto rounded-md border border-line">
        {found.isError ? (
          <li className="px-3 py-2 text-muted">Could not search: {found.error.message}</li>
        ) : rows?.length === 0 ? (
          <li className="px-3 py-2 text-muted">Nothing found.</li>
        ) : (
          rows?.map((r) => (
            <li key={r.id}>
              <button type="button" disabled={full} title={full ? `At most ${most}` : undefined} onClick={() => onChange([...picked, r])} className="w-full break-words px-3 py-2 text-left hover:bg-raised disabled:opacity-50">
                <span aria-hidden className="mr-2 text-muted">
                  +
                </span>
                {r.name}
              </button>
            </li>
          ))
        )}
      </ul>
    </div>
  )
}
