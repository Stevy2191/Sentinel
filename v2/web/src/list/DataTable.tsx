import { Fragment, useRef, type ReactNode } from 'react'
import { useKeys } from '../app/keys'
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
  /** Its link is what Enter opens; else the row's first link. */
  opens?: boolean
  /** Tailwind classes for the cells, such as a width. */
  className?: string
}

export interface RowGroup {
  key: number | string
  name: ReactNode
  /** Rows in it, on all pages. */
  total: number | null
}

export interface Selection {
  selected: ReadonlySet<number>
  onChange: (selected: ReadonlySet<number>) => void
  /** Names a row's box for screen readers. */
  nameOf: (key: number) => string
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
  /** Rows under headings: which one a row belongs to. The server keeps them together. */
  groupOf?: (row: T) => RowGroup
  /** Lets people tick rows. */
  selection?: Selection
  /** Buttons at the right of the footer. */
  actions?: ReactNode
  /** Nothing matches: say why, and what to do. */
  empty: ReactNode
}

/**
 * A list the server pages, sorts and filters. It fills the height it is
 * given, always says how many rows there are in all (#51), and turns into
 * cards on a phone. For short lists that are all in the page, use `Table`.
 */
export function DataTable<T>(props: DataTableProps<T>) {
  const { columns, hidden, rows, total, page, onPage, error, onRetry, stale, empty, label, noun, actions } = props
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
          {actions}
        </div>
      </footer>
    </div>
  )
}

function Rows<T>({ columns, rows, rowKey, label, sort, onSort, groupOf, selection }: DataTableProps<T>) {
  const keys = rows?.map(rowKey) ?? []
  const all = keys.length > 0 && keys.every((k) => selection?.selected.has(k))
  const some = keys.some((k) => selection?.selected.has(k))
  const pick = (which: number[], on: boolean) => {
    const next = new Set(selection?.selected)
    for (const k of which) {
      if (on) next.add(k)
      else next.delete(k)
    }
    selection?.onChange(next)
  }
  const body = useRef<HTMLTableSectionElement>(null)
  const move = (by: 1 | -1) => {
    const all = [...(body.current?.querySelectorAll<HTMLElement>('tr[data-row]') ?? [])]
    const at = all.findIndex((r) => r.contains(document.activeElement))
    const next = all[at < 0 ? 0 : Math.max(0, Math.min(all.length - 1, at + by))]
    next?.focus()
  }
  useKeys({
    j: () => move(1),
    k: () => move(-1),
  })
  return (
    <table className="w-full border-collapse text-sm" aria-label={label}>
      <thead className="sticky top-0 z-10 bg-raised">
        <tr>
          {selection && (
            <th scope="col" className="w-10 border-b border-line pl-4">
              <input
                type="checkbox"
                aria-label="Select every row on this page"
                checked={all}
                ref={(el) => {
                  if (el) el.indeterminate = some && !all
                }}
                onChange={() => pick(keys, !all)}
                className="h-4 w-4 align-middle accent-brand"
              />
            </th>
          )}
          {columns.map((c) => {
            const active = sort?.key === c.key
            return (
              <th
                key={c.key}
                scope="col"
                aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}
                className={cx('whitespace-nowrap border-b border-line px-3 py-2.5 xl:px-4 text-left font-medium text-muted', c.className)}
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
      <tbody ref={body}>
        {rows
          ? rows.map((row, i) => (
              <Fragment key={rowKey(row)}>
              {groupOf && <GroupRow group={groupOf(row)} above={i > 0 ? groupOf(rows[i - 1]!) : undefined} span={columns.length + (selection ? 1 : 0)} />}
              <tr
                data-row={rowKey(row)}
                tabIndex={-1}
                onKeyDown={(e) => {
                  if (e.target !== e.currentTarget) return
                  if (e.key === 'Enter') (e.currentTarget.querySelector<HTMLElement>('[data-open] a') ?? e.currentTarget.querySelector<HTMLElement>('a'))?.click()
                  if (e.key === ' ' && selection) {
                    e.preventDefault()
                    pick([rowKey(row)], !selection.selected.has(rowKey(row)))
                  }
                }}
                className={cx('scroll-mt-12 border-b border-line/60 hover:bg-raised/40 focus:outline-2 focus:-outline-offset-2 focus:outline-brand', selection?.selected.has(rowKey(row)) && 'bg-nav-active/30')}
              >
                {selection && (
                  <td className="pl-4">
                    <input
                      type="checkbox"
                      aria-label={`Select ${selection.nameOf(rowKey(row))}`}
                      checked={selection.selected.has(rowKey(row))}
                      onChange={(e) => pick([rowKey(row)], e.target.checked)}
                      className="h-4 w-4 align-middle accent-brand"
                    />
                  </td>
                )}
                {columns.map((c) => (
                  <td key={c.key} data-open={c.opens || undefined} className={cx('px-3 py-2 xl:px-4', c.className)}>
                    {c.render(row)}
                  </td>
                ))}
              </tr>
              </Fragment>
            ))
          : Array.from({ length: 12 }, (_, i) => (
              <tr key={i} className="border-b border-line/60">
                {columns.map((c) => (
                  <td key={c.key} className="px-3 py-3 xl:px-4">
                    <div className="h-3 w-3/4 animate-pulse rounded bg-raised" />
                  </td>
                ))}
              </tr>
            ))}
      </tbody>
    </table>
  )
}

/** The heading above a group's first row (and at the top of each page). */
function GroupRow({ group, above, span }: { group: RowGroup; above: RowGroup | undefined; span: number }) {
  if (group.key === above?.key) return null
  return (
    <tr className="border-b border-line/60 bg-raised/30">
      <th scope="colgroup" colSpan={span} className="px-4 py-2 text-left font-semibold">
        {group.name}
        {group.total !== null && <span className="ml-3 font-normal tabular-nums text-muted">{group.total.toLocaleString('en-US')}</span>}
      </th>
    </tr>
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
