import { useMemo, type ReactNode } from 'react'
import type { SortState } from '../ui'
import type { DataColumn, RowGroup } from './DataTable'
import { PAGE_SIZE, useListState } from './list-state'
import { arrange, groupIn, optionsOf, sift, sizes, type Facet, type FacetOption } from './sift'

export interface SiftedOptions<T> {
  rows: T[] | undefined
  /** Those with a `value` can be sorted by. */
  columns: ReadonlyArray<DataColumn<T>>
  facets: ReadonlyArray<Facet<T>>
  search: (row: T) => Array<string | null | undefined>
  /** The facet it is grouped by until someone chooses otherwise. */
  group?: string
  /** The order until someone picks a column; when not given, that of `rows`. */
  usual?: SortState
  /** More in the address that is the page's own, such as its tab. */
  keep?: readonly string[]
  /** After the name of a group, such as its ranges. */
  about?: (facet: string, key: string) => ReactNode
}

export interface Sifted<T> {
  /** For `DataTable`. */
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
  /** `varies`: the rows do not all have the same. */
  facets: Array<{ key: string; label: string; chosen: string; varies: boolean; options: FacetOption[] }>
  set: (change: Record<string, string>) => void
  group: string
  usualGroup: string
  sort: SortState | null
  sortBy: (sort: SortState | null) => void
}

/** No facet is called this. */
export const NOTHING = 'nothing'

/** A list that is all in the page: what people search, filter, sort and group
 * by is in the address. `facets`, `columns` and `search` must not change
 * between renders. */
export function useSifted<T>({ rows, columns, facets, search, group: usualGroup = NOTHING, usual, keep, about }: SiftedOptions<T>): Sifted<T> {
  const kept = keep?.join(' ') ?? ''
  const filters = useMemo(() => [...kept.split(' ').filter(Boolean), 'q', 'group', ...facets.map((f) => f.key)], [kept, facets])
  const sorts = useMemo(() => columns.filter((c) => c.value).map((c) => c.key), [columns])
  const usualSort = useMemo(() => () => usual ?? null, [usual])
  const { state, setFilters, setSort, sortBy, setPage } = useListState(filters, sorts, usualSort)
  const { q = '', group: asked } = state.filters
  const group = asked === NOTHING || facets.some((f) => f.key === asked) ? (asked as string) : usualGroup
  const sort = state.sort ?? usual ?? null
  const by = facets.find((f) => f.key === group)
  const sifting = useMemo(() => ({ search, facets, q, chosen: state.filters }), [search, facets, q, state.filters])
  const matching = useMemo(() => {
    const value = columns.find((c) => c.key === sort?.key)?.value
    return arrange(sift(rows ?? [], sifting), value, sort, by)
  }, [rows, sifting, columns, sort, by])
  const many = useMemo(() => (by ? sizes(matching, by) : null), [matching, by])
  // Rows that go leave the last page empty.
  const page = Math.min(state.page, Math.max(1, Math.ceil(matching.length / PAGE_SIZE)))
  const set = (change: Record<string, string>) => setFilters(change)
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
      facets: facets.map((f) => ({ key: f.key, label: f.label, chosen: state.filters[f.key] ?? '', varies: sizes(rows ?? [], f).size > 1, options: optionsOf(rows ?? [], sifting, f) })),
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
