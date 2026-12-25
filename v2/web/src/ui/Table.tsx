import { Fragment, useMemo, useState, type ReactNode } from 'react'
import { cx } from './cx'
import { sortRows, type SortState } from './table-sort'

export interface Column<T> {
  key: string
  header: string
  /** Cell content. Defaults to the sort value. */
  render?: (row: T) => ReactNode
  /** Value used for sorting; omit to make the column unsortable. */
  sortValue?: (row: T) => string | number | null | undefined
  align?: 'left' | 'right'
  /** Tailwind width class, e.g. "w-32". */
  width?: string
}

export interface TableProps<T> {
  columns: Column<T>[]
  rows: T[]
  rowKey: (row: T) => string
  label: string
  initialSort?: SortState
  /** Rows under headings, in this order; the sorting is within each. */
  groups?: Array<{ title: string; has: (row: T) => boolean }>
  onRowClick?: (row: T) => void
  loading?: boolean
  /** Shown when there are no rows: say what would appear here and why. */
  empty?: ReactNode
}

/**
 * Data table. It fills the height of its container (list pages must not
 * leave empty space at the bottom), keeps its header visible while the body
 * scrolls, sorts by clicking a header, and opens a row with click or Enter.
 */
export function Table<T>({ columns, rows, rowKey, label, initialSort, groups, onRowClick, loading, empty }: TableProps<T>) {
  const [sort, setSort] = useState<SortState | undefined>(initialSort)

  const sorted = useMemo(() => {
    const col = sort && columns.find((c) => c.key === sort.key)
    return col?.sortValue && sort ? sortRows(rows, col.sortValue, sort.dir) : rows
  }, [rows, columns, sort])

  const parts = groups?.map((g) => ({ title: g.title, rows: sorted.filter(g.has) })).filter((g) => g.rows.length > 0) ?? [{ title: '', rows: sorted }]

  const toggle = (key: string) =>
    setSort((s) => (s?.key === key ? { key, dir: s.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: 'asc' }))

  return (
    <div className="h-full min-h-0 overflow-auto rounded-lg border border-line bg-surface">
      <table className="w-full border-collapse text-sm" aria-label={label} aria-busy={loading || undefined}>
        <thead className="sticky top-0 z-10 bg-raised">
          <tr>
            {columns.map((c) => {
              const active = sort?.key === c.key
              return (
                <th
                  key={c.key}
                  scope="col"
                  aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}
                  className={cx(
                    'border-b border-line px-4 py-2.5 font-medium text-muted',
                    c.align === 'right' ? 'text-right' : 'text-left',
                    c.width,
                  )}
                >
                  {c.sortValue ? (
                    <button type="button" onClick={() => toggle(c.key)} className="inline-flex items-center gap-1 hover:text-fg">
                      {c.header}
                      <span aria-hidden className={active ? 'text-brand' : 'opacity-30'}>
                        {active && sort.dir === 'desc' ? '▼' : '▲'}
                      </span>
                    </button>
                  ) : (
                    c.header
                  )}
                </th>
              )
            })}
          </tr>
        </thead>
        <tbody>
          {loading
            ? Array.from({ length: 6 }, (_, i) => (
                <tr key={i} className="border-b border-line/60">
                  {columns.map((c) => (
                    <td key={c.key} className="px-4 py-3">
                      <div className="h-3 w-3/4 animate-pulse rounded bg-raised" />
                    </td>
                  ))}
                </tr>
              ))
            : parts.map((part) => (
                <Fragment key={part.title}>
                  {part.title && (
                    <tr className="border-b border-line bg-raised/40">
                      <th scope="rowgroup" colSpan={columns.length} className="px-4 py-2 text-left font-semibold">
                        {part.title} <span className="ml-1 font-normal text-muted">{part.rows.length}</span>
                      </th>
                    </tr>
                  )}
                  {part.rows.map((row) => (
                    <tr
                      key={rowKey(row)}
                      tabIndex={onRowClick ? 0 : undefined}
                      onClick={onRowClick ? () => onRowClick(row) : undefined}
                      onKeyDown={
                        onRowClick
                          ? (e) => {
                              if (e.key === 'Enter') onRowClick(row)
                            }
                          : undefined
                      }
                      className={cx('border-b border-line/60 last:border-0', onRowClick && 'cursor-pointer hover:bg-raised/60')}
                    >
                      {columns.map((c) => (
                        <td key={c.key} className={cx('px-4 py-2.5', c.align === 'right' && 'text-right tabular-nums')}>
                          {c.render ? c.render(row) : String(c.sortValue?.(row) ?? '')}
                        </td>
                      ))}
                    </tr>
                  ))}
                </Fragment>
              ))}
        </tbody>
      </table>
      {!loading && rows.length === 0 && <div className="px-6 py-12 text-center text-sm text-muted">{empty ?? 'Nothing here yet.'}</div>}
    </div>
  )
}
