import type { ReactNode } from 'react'
import { ErrorState } from '../feedback/ErrorState'
import { Button, Checkbox, Popover, cx, type SortState } from '../ui'
import { PAGE_SIZE } from './list-state'
import { useNarrow } from './narrow'

export interface DataColumn<T> {
  key: string
  header: string
  render: (row: T) => ReactNode
  /** The server can sort by it; the key is what it calls the column. */
  sortable?: boolean
  /** Always shown. */
  fixed?: boolean
  /** Tailwind classes for the cells, such as a width. */
  className?: string
}

export interface DataTableProps<T> {
  /** Names the list, as in "Hosts". */
  label: string
  /** What rows are called, for the count: "hosts". */
  noun: string
  columns: DataColumn<T>[]
  hidden: readonly string[]
  rows: T[] | undefined
  total: number | undefined
  rowKey: (row: T) => number
  sort: SortState | null
  onSort: (key: string) => void
  page: number
  onPage: (page: number) => void
  error: unknown
  onRetry: () => void
  /** The rows on screen belong to the filters before these. */
  stale?: boolean
  /** Nothing matches: say why, and what to do. */
  empty: ReactNode
}

/**
 * A list the server pages, sorts and filters. It fills the height it is
 * given, always says how many rows there are in all (#51), and turns into
 * cards on a phone. For short lists that are all in the page, use `Table`.
 */
export function DataTable<T>(props: DataTableProps<T>) {
  const { columns, hidden, rows, total, page, onPage, error, onRetry, stale, empty, label, noun } = props
  const narrow = useNarrow()
  const shown = columns.filter((c) => c.fixed || !hidden.includes(c.key))
  // Rows already on screen stay there when an update fails; the note in the
  // footer says so.
  if (error && !rows) {
    return (
      <div className="h-full rounded-lg border border-line bg-surface">
        <ErrorState error={error} what="the list" onRetry={onRetry} full />
      </div>
    )
  }
  const pages = Math.max(1, Math.ceil((total ?? 0) / PAGE_SIZE))
  const first = (page - 1) * PAGE_SIZE + 1
  return (
    <div className="flex h-full min-h-0 flex-col rounded-lg border border-line bg-surface">
      <div aria-busy={!rows || stale || undefined} className={cx('min-h-0 flex-1 overflow-auto transition-opacity', stale && 'opacity-60')}>
        {narrow ? <Cards {...props} columns={shown} /> : <Rows {...props} columns={shown} />}
        {rows?.length === 0 && empty}
      </div>
      <footer className="flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-line px-4 py-2 text-sm text-muted">
        <span role="status" className="tabular-nums">
          {!rows || total === undefined
            ? 'Loading…'
            : rows.length === 0
              ? `0 of ${total.toLocaleString('en-US')} ${noun}`
              : `${first.toLocaleString('en-US')}–${(first + rows.length - 1).toLocaleString('en-US')} of ${total.toLocaleString('en-US')} ${noun}`}
        </span>
        {Boolean(error) && (
          <span className="text-warn">
            <span aria-hidden>▲ </span>Could not update.{' '}
            <button type="button" onClick={onRetry} className="underline hover:text-fg">
              Try again
            </button>
          </span>
        )}
        <div className="ml-auto flex items-center gap-2">
          {pages > 1 && (
            <nav aria-label={`Pages of ${label}`} className="flex items-center gap-2">
              <Button size="sm" disabled={page <= 1} onClick={() => onPage(Math.min(page - 1, pages))}>
                Previous
              </Button>
              <span className="tabular-nums">
                Page {page} of {pages}
              </span>
              <Button size="sm" disabled={page >= pages} onClick={() => onPage(page + 1)}>
                Next
              </Button>
            </nav>
          )}
        </div>
      </footer>
    </div>
  )
}

function Rows<T>({ columns, rows, rowKey, label, sort, onSort }: DataTableProps<T>) {
  return (
    <table className="w-full border-collapse text-sm" aria-label={label}>
      <thead className="sticky top-0 z-10 bg-raised">
        <tr>
          {columns.map((c) => {
            const active = sort?.key === c.key
            return (
              <th
                key={c.key}
                scope="col"
                aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}
                className={cx('whitespace-nowrap border-b border-line px-4 py-2.5 text-left font-medium text-muted', c.className)}
              >
                {c.sortable ? (
                  <button type="button" onClick={() => onSort(c.key)} className="inline-flex items-center gap-1 hover:text-fg">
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
        {rows
          ? rows.map((row) => (
              <tr key={rowKey(row)} className="border-b border-line/60 hover:bg-raised/40">
                {columns.map((c) => (
                  <td key={c.key} className={cx('px-4 py-2', c.className)}>
                    {c.render(row)}
                  </td>
                ))}
              </tr>
            ))
          : Array.from({ length: 12 }, (_, i) => (
              <tr key={i} className="border-b border-line/60">
                {columns.map((c) => (
                  <td key={c.key} className="px-4 py-3">
                    <div className="h-3 w-3/4 animate-pulse rounded bg-raised" />
                  </td>
                ))}
              </tr>
            ))}
      </tbody>
    </table>
  )
}

function Cards<T>({ columns, rows, rowKey, label }: DataTableProps<T>) {
  if (!rows) return <div className="m-4 h-40 animate-pulse rounded bg-raised" />
  return (
    <ul aria-label={label}>
      {rows.map((row) => (
        <li key={rowKey(row)} className="border-b border-line/60 px-4 py-3 text-sm">
          <dl className="grid grid-cols-[6rem_1fr] items-baseline gap-x-3 gap-y-1">
            {columns.map((c) => (
              <div key={c.key} className="contents">
                <dt className="text-xs text-muted">{c.header}</dt>
                <dd className="min-w-0 break-words">{c.render(row)}</dd>
              </div>
            ))}
          </dl>
        </li>
      ))}
    </ul>
  )
}

/** Picks which columns show. */
export function ColumnPicker<T>({ columns, hidden, onToggle }: { columns: DataColumn<T>[]; hidden: readonly string[]; onToggle: (key: string) => void }) {
  return (
    <Popover label="Columns" title="Columns to show">
      {() => (
        <div className="space-y-2">
          {columns.map((c) => (
            <Checkbox key={c.key} label={c.header} disabled={c.fixed} checked={c.fixed || !hidden.includes(c.key)} onChange={() => onToggle(c.key)} />
          ))}
        </div>
      )}
    </Popover>
  )
}
