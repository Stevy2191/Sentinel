import { useCallback, useMemo, type ReactNode } from 'react'
import { useSearchParams } from 'react-router'
import type { SortState } from '../ui'
import type { RowGroup } from './DataTable'
import { PAGE_SIZE, nextSort, readList, writeList, type ListState } from './list-state'
import { arrange, canGroup, groupIn, optionsOf, sift, sizes, varies, type Facet, type FacetOption, type Sifting } from './sift'

type ValueOf<T> = (row: T) => string | number | null | undefined

export interface SiftedOptions<T> {
  rows: T[] | undefined
  /** Those with a value can be sorted by. `Table` and `DataTable` call it differently. */
  columns: ReadonlyArray<{ key: string; value?: ValueOf<T>; sortValue?: ValueOf<T> }>
  facets: ReadonlyArray<Facet<T>>
  search?: Sifting<T>['search']
  fits?: Sifting<T>['fits']
  /** The facet it is grouped by until someone chooses otherwise. */
  group?: string
  /** The order until someone picks a column; when not given, that of `rows`. */
  usual?: SortState
  /** After the name of a group, such as its ranges. */
  about?: (facet: string, key: string) => ReactNode
}

export interface Sifted<T> {
  /** For `DataTable`, one page of it. */
  table: { rows: T[] | undefined; total: number | undefined; sort: SortState | null; onSort: (key: string) => void; page: number; onPage: (page: number) => void; groupOf: ((row: T) => RowGroup) | undefined }
  /** For `SiftBar`. */
  bar: SiftBarState
  /** Every row that is let through, on all pages. */
  matching: T[]
  /** Some rows are left out. */
  on: boolean
  /** The facet it is grouped by. */
  group: string
  clear: () => void
}

export interface SiftBarState {
  q: string
  /** `varies`: the rows do not all have the same. `groups`: they can be grouped by it. */
  facets: Array<{ key: string; label: string; chosen: string; varies: boolean; groups: boolean; options: FacetOption[] }>
  set: (change: Record<string, string>) => void
  group: string
  usualGroup: string
  sort: SortState | null
  sortBy: (sort: SortState | null) => void
}

/** No facet is called this. */
export const NOTHING = 'nothing'

/** A list that is all in the page: what people search, filter, sort and group
 * by is in the address. `facets`, `columns`, `search` and `fits` must not change
 * between renders. */
export function useSifted<T>({ rows, columns, facets, search, fits, group: usualGroup = NOTHING, usual, about }: SiftedOptions<T>): Sifted<T> {
  const filters = useMemo(() => ['q', 'group', ...facets.map((f) => f.key)], [facets])
  const sorts = useMemo(() => columns.filter((c) => c.value ?? c.sortValue).map((c) => c.key), [columns])
  const [params, setParams] = useSearchParams()
  const state = useMemo(() => readList(params, filters, sorts), [params, filters, sorts])
  // What else is in the address is the page's own, such as its tab.
  const change = useCallback(
    (edit: (s: ListState<string>) => ListState<string>, replace = true) =>
      setParams(
        (p) => {
          const next = writeList(edit(readList(p, filters, sorts)), true)
          const own = new Set([...filters, 'sort', 'dir', 'page'])
          for (const [k, v] of p) if (!own.has(k)) next.append(k, v)
          return next
        },
        // Replaces, so Back leaves the list. At once: a search typed meanwhile would undo it.
        { replace, flushSync: true },
      ),
    [setParams, filters, sorts],
  )
  const sortBy = useCallback((to: SortState | null) => change((s) => ({ ...s, sort: to, page: 1 })), [change])
  const setSort = useCallback((key: string) => change((s) => ({ ...s, sort: nextSort(s.sort, key, usual ?? null), page: 1 })), [change, usual])
  const set = useCallback((f: Record<string, string>) => change((s) => ({ ...s, filters: { ...s.filters, ...f }, page: 1 })), [change])
  const setPage = useCallback((page: number) => change((s) => ({ ...s, page }), false), [change])
  const { q = '', group: asked } = state.filters
  const group = asked === NOTHING || facets.some((f) => f.key === asked && canGroup(f, rows ?? [])) ? (asked as string) : usualGroup
  const sort = state.sort ?? usual ?? null
  const by = facets.find((f) => f.key === group)
  const sifting = useMemo(() => ({ search, fits, facets, q, chosen: state.filters }), [search, fits, facets, q, state.filters])
  const matching = useMemo(() => {
    const column = columns.find((c) => c.key === sort?.key)
    const value = column?.value ?? column?.sortValue
    return arrange(sift(rows ?? [], sifting), value, sort, by)
  }, [rows, sifting, columns, sort, by])
  const many = useMemo(() => (by ? sizes(matching, by) : null), [matching, by])
  // Rows that go leave the last page empty.
  const page = Math.min(state.page, Math.max(1, Math.ceil(matching.length / PAGE_SIZE)))
  return {
    table: {
      rows: rows && matching.slice((page - 1) * PAGE_SIZE, page * PAGE_SIZE),
      total: rows && matching.length,
      sort,
      onSort: setSort,
      page,
      onPage: setPage,
      groupOf: by && ((row) => {
        const g = groupIn(by, row)
        return { key: g.key, name: g.name, about: about?.(by.key, g.key), total: many?.get(g.key) ?? null }
      }),
    },
    bar: {
      q,
      facets: facets.map((f) => ({ key: f.key, label: f.label, chosen: state.filters[f.key] ?? '', varies: varies(rows ?? [], f), groups: canGroup(f, rows ?? []), options: optionsOf(rows ?? [], sifting, f) })),
      set,
      group,
      usualGroup,
      sort: state.sort,
      sortBy,
    },
    matching,
    on: Boolean(q) || facets.some((f) => state.filters[f.key]),
    group,
    clear: () => set({ q: '', ...Object.fromEntries(facets.map((f) => [f.key, ''])) }),
  }
}
