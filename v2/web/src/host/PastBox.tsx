import { keepPreviousData, useQuery } from '@tanstack/react-query'
import { useState, type ReactNode } from 'react'
import { api } from '../api/client'
import { ErrorState } from '../feedback/ErrorState'
import { LIVE } from '../live/live'
import type { PageOf } from '../status/types'
import { Pager, ScrollBox } from '../ui'

/** Rows on a page. */
const PAGE = 50

interface PastBoxProps<T> {
  host: number
  what: 'history' | 'problems' | 'changes'
  /** Only this service; 0 for the host check; everything without. */
  service?: number
  /** What the rows are, in the middle of a sentence. */
  name: string
  /** Shown when there are none. */
  empty: string
  children: (rows: T[]) => ReactNode
}

/** One list of a host's past: a page of rows that scrolls in a box of
 * limited height, with the page buttons below it always in view. */
export function PastBox<T>({ host, what, service, name, empty, children }: PastBoxProps<T>) {
  const [page, setPage] = useState(1)
  const path = `/hosts/${host}/${what}?limit=${PAGE}&offset=${(page - 1) * PAGE}${service === undefined ? '' : `&service_id=${service}`}`
  const list = useQuery({
    queryKey: ['host', host, what, path],
    queryFn: ({ signal }) => api<PageOf<T>>('GET', path, undefined, signal),
    placeholderData: keepPreviousData,
    meta: LIVE,
  })
  if (list.isPending) return <div className="h-24 animate-pulse rounded bg-raised" />
  if (list.isError && !list.data) return <ErrorState error={list.error} what={`the ${name}`} onRetry={() => void list.refetch()} />
  const { items, total } = list.data
  // Old rows are removed after a while: this page may be gone.
  const last = Math.max(1, Math.ceil(total / PAGE))
  if (page > last) setPage(last)
  if (total === 0) return <p className="text-sm text-muted">{empty}</p>
  return (
    <div aria-busy={list.isPlaceholderData} className={list.isPlaceholderData ? 'opacity-60' : undefined}>
      {/* A new page starts at its top. */}
      <ScrollBox key={page} label={`List of ${name}`}>
        {children(items)}
      </ScrollBox>
      <Pager label={`Pages of ${name}`} page={page} size={PAGE} total={total} onPage={setPage} />
    </div>
  )
}
