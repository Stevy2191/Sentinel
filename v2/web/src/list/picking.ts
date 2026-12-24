import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { api } from '../api/client'
import type { HostStatus, PageOf, ServiceStatus } from '../status/types'

/** Rows a picker offers at once. */
export const FEW = 20

export interface Picked {
  id: number
  name: string
}

/** What someone typed, after a pause. */
export function useSettled(text: string): string {
  const [settled, setSettled] = useState('')
  useEffect(() => {
    const t = setTimeout(() => setSettled(text.trim()), 200)
    return () => clearTimeout(t)
  }, [text])
  return settled
}

const asHost = (h: HostStatus): Picked => ({ id: h.id, name: h.name })
const asService = (s: ServiceStatus): Picked => ({ id: s.id, name: `${s.host.name}: ${s.name}` })

/** Hosts or services by text; `limit` leaves room for those already picked. */
export function useFound(of: 'hosts' | 'services', text: string, limit: number, enabled = true) {
  const path = `/status/${of}?sort=name&limit=${limit}&q=${encodeURIComponent(text)}`
  return useQuery({
    queryKey: ['picker', path],
    queryFn: async ({ signal }) => (of === 'hosts' ? (await api<PageOf<HostStatus>>('GET', path, undefined, signal)).items.filter((h) => !h.is_sentinel).map(asHost) : (await api<PageOf<ServiceStatus>>('GET', path, undefined, signal)).items.map(asService)),
    // Not another list's rows: hosts are no services.
    placeholderData: (old, q) => (q?.queryKey[1]?.toString().startsWith(`/status/${of}?`) ? old : undefined),
    staleTime: 10_000,
    enabled,
  })
}
