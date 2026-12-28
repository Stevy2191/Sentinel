import type { SortState } from './table-sort'

export interface PhoneSortProps {
  /** Those that can be sorted by. */
  columns: Array<{ key: string; header: string }>
  sort: SortState | null
  onSort: (sort: SortState | null) => void
  /** Can go back to the list's own order. */
  usual?: boolean
}

/** Cards have no column heads to click, so a phone sorts a list with this. */
export function PhoneSort({ columns, sort, onSort, usual }: PhoneSortProps) {
  return (
    <select
      aria-label="Sort by"
      value={sort ? `${sort.dir} ${sort.key}` : ''}
      onChange={(e) => {
        // A key may have spaces of its own.
        const [dir, ...rest] = e.target.value.split(' ')
        const key = rest.join(' ')
        onSort(key ? { key, dir: dir === 'desc' ? 'desc' : 'asc' } : null)
      }}
      className="h-10 w-full min-w-0 rounded-md border border-line bg-bg px-3 text-sm text-fg"
    >
      {(usual || !sort) && <option value="">Sort: usual order</option>}
      {columns.flatMap((c) => [
        <option key={`asc ${c.key}`} value={`asc ${c.key}`}>
          Sort: {c.header} ▲
        </option>,
        <option key={`desc ${c.key}`} value={`desc ${c.key}`}>
          Sort: {c.header} ▼
        </option>,
      ])}
    </select>
  )
}
