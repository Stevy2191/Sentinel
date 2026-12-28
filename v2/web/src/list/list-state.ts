import { useCallback, useMemo } from 'react'
import { useSearchParams } from 'react-router'
import type { SortState } from '../ui'

/** Rows per page, on every list; they scroll inside its box. */
export const PAGE_SIZE = 50

/** What a list shows. It lives in the address, so a list can be bookmarked,
 * shared, saved as a view, and is still there after going back. */
export interface ListState<F extends string> {
  filters: Record<F, string>
  sort: SortState | null
  /** From 1. */
  page: number
}

export function readList<F extends string>(params: URLSearchParams, filters: readonly F[], sorts: readonly string[]): ListState<F> {
  const values = Object.fromEntries(filters.map((f) => [f, params.get(f) ?? ''])) as Record<F, string>
  const key = params.get('sort')
  const page = Number(params.get('page'))
  return {
    filters: values,
    sort: key && sorts.includes(key) ? { key, dir: params.get('dir') === 'desc' ? 'desc' : 'asc' } : null,
    page: Number.isInteger(page) && page > 1 && page < 1_000_000 ? page : 1,
  }
}

/** Without the page number, unless asked: a view starts at its top. */
export function writeList<F extends string>(s: ListState<F>, withPage = false): URLSearchParams {
  const out = new URLSearchParams()
  for (const [k, v] of Object.entries<string>(s.filters)) if (v) out.set(k, v)
  if (s.sort) {
    out.set('sort', s.sort.key)
    if (s.sort.dir === 'desc') out.set('dir', 'desc')
  }
  if (withPage && s.page > 1) out.set('page', String(s.page))
  return out
}

/** The same, as the API takes it. */
export function listQuery<F extends string>(s: ListState<F>): string {
  const out = writeList(s)
  out.set('limit', String(PAGE_SIZE))
  if (s.page > 1) out.set('offset', String((s.page - 1) * PAGE_SIZE))
  return out.toString()
}

/** A click on a column: ascending, then descending, then the usual order.
 * When the usual order is one of the columns, `usual` says which, so that
 * every click on that column changes something. */
export function nextSort(now: SortState | null, key: string, usual: SortState | null = null): SortState | null {
  const shown = now ?? usual
  if (shown?.key !== key) return { key, dir: 'asc' }
  if (shown.dir === 'desc') return usual?.key === key ? { key, dir: 'asc' } : null
  return usual?.key === key && usual.dir === 'desc' ? null : { key, dir: 'desc' }
}

/** `usual` is the column a list is sorted by until someone picks one, if it is
 * a column. It must not change between renders. */
export function useListState<F extends string>(filters: readonly F[], sorts: readonly string[], usual?: (filters: Record<F, string>) => SortState | null) {
  const [params, setParams] = useSearchParams()
  const state = useMemo(() => readList(params, filters, sorts), [params, filters, sorts])

  const change = useCallback(
    (edit: (s: ListState<F>) => ListState<F>, replace = false) =>
      // At once: a tick box would jump back until the address has changed.
      setParams((p) => writeList(edit(readList(p, filters, sorts)), true), { replace, flushSync: true }),
    [setParams, filters, sorts],
  )
  /** Sets filters and goes back to the first page. */
  const setFilters = useCallback(
    // Replaces, so Back leaves the list rather than undoing letters.
    (f: Partial<Record<F, string>>) => change((s) => ({ ...s, filters: { ...s.filters, ...f }, page: 1 }), true),
    [change],
  )
  const setSort = useCallback((key: string) => change((s) => ({ ...s, sort: nextSort(s.sort, key, usual?.(s.filters)), page: 1 }), true), [change, usual])
  /** The same from a list of choices; null is the usual order. */
  const sortBy = useCallback((sort: SortState | null) => change((s) => ({ ...s, sort, page: 1 }), true), [change])
  const setPage = useCallback((page: number) => change((s) => ({ ...s, page })), [change])
  /** Shows a saved view (a query string), or everything. */
  const setAll = useCallback((query: string) => setParams(writeList(readList(new URLSearchParams(query), filters, sorts))), [setParams, filters, sorts])
  return { state, setFilters, setSort, sortBy, setPage, setAll }
}
