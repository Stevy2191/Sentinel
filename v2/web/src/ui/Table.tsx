import { Fragment, useMemo, useState, type ReactNode } from 'react'
import { ColumnEdge } from './ColumnEdge'
import { cx } from './cx'
import { useNarrow } from './narrow'
import { PhoneSort } from './PhoneSort'
import { sortRows, type SortState } from './table-sort'
import { useColumnWidths } from './use-column-widths'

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
  /** On a phone a row is a card: this heads it (else the first column does),
   * is the badge beside that, has a line of its own because it is wide, or is
   * small and shares a line with others. */
  phone?: 'title' | 'mark' | 'wide' | 'small'
}

export interface TableProps<T> {
  columns: Column<T>[]
  rows: T[]
  rowKey: (row: T) => string
  label: string
  initialSort?: SortState
  /** The rows come sorted, by who also filters them (`SiftedTable`). */
  order?: { sort: SortState | null; onSort: (sort: SortState | null) => void; onHeader: (key: string) => void }
  /** The row that is open beside the list. */
  current?: string
  /** Rows under headings, in this order; the sorting is within each. */
  groups?: Array<{ key?: string; title: string; has: (row: T) => boolean }>
  /** Lets people tick rows, by their keys. */
  selection?: { selected: ReadonlySet<string>; onChange: (selected: Set<string>) => void; nameOf: (row: T) => string; /** Which can be ticked; all of them without. */ can?: (row: T) => boolean }
  /** Less room between columns, for a table with many. */
  tight?: boolean
  onRowClick?: (row: T) => void
  loading?: boolean
  /** Shown when there are no rows: say what would appear here and why. */
  empty?: ReactNode
}

/**
 * Data table. It fills the height of its container (list pages must not
 * leave empty space at the bottom), keeps its header visible while the body
 * scrolls, sorts by clicking a header, and opens a row with click or Enter.
 * On a phone each row is a card, headed by its first column, and the page
 * scrolls instead of the table.
 */
export function Table<T>({ columns, rows, rowKey, label, initialSort, order, current, groups, selection, tight, onRowClick, loading, empty }: TableProps<T>) {
  const narrow = useNarrow()
  const table = useColumnWidths(label)
  const pad = tight ? 'px-2' : 'px-4'
  const [own, setOwn] = useState<SortState | undefined>(initialSort)
  const sort = order ? (order.sort ?? undefined) : own

  const given = order !== undefined
  const sorted = useMemo(() => {
    if (given) return rows
    const col = sort && columns.find((c) => c.key === sort.key)
    return col?.sortValue && sort ? sortRows(rows, col.sortValue, sort.dir) : rows
  }, [rows, columns, sort, given])

  const parts = groups?.map((g) => ({ key: g.key ?? g.title, title: g.title, rows: sorted.filter(g.has) })).filter((g) => g.rows.length > 0) ?? [{ key: '', title: '', rows: sorted }]

  const keys = selection ? rows.filter((r) => selection.can?.(r) ?? true).map(rowKey) : []
  const ticked = keys.filter((k) => selection?.selected.has(k)).length
  const pick = (which: string[], on: boolean) => {
    const next = new Set(selection?.selected)
    for (const k of which) {
      if (on) next.add(k)
      else next.delete(k)
    }
    selection?.onChange(next)
  }

  const toggle = (key: string) =>
    order ? order.onHeader(key) : setOwn((s) => (s?.key === key ? { key, dir: s.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: 'asc' }))

  if (narrow) {
    const head = columns.find((c) => c.phone === 'title') ?? columns[0]
    const marks = columns.filter((c) => c.phone === 'mark')
    const small = columns.filter((c) => c.phone === 'small')
    const rest = columns.filter((c) => c !== head && c.phone !== 'mark' && c.phone !== 'small')
    const sortable = columns.filter((c) => c.sortValue && c.header)
    const cell = (c: Column<T>, row: T) => (c.render ? c.render(row) : String(c.sortValue?.(row) ?? ''))
    return (
      <div>
        {loading ? (
          <div className="h-40 animate-pulse rounded-lg bg-raised" />
        ) : rows.length === 0 ? (
          <div className="rounded-lg border border-line bg-surface px-6 py-12 text-center text-sm text-muted">{empty ?? 'Nothing here yet.'}</div>
        ) : (
          <>
            {(selection || (sortable.length > 0 && rows.length > 2)) && (
              <div className="mb-3 flex items-center gap-3">
                {selection && (
                  <label className="flex h-10 shrink-0 items-center gap-2 text-sm">
                    <input type="checkbox" checked={ticked > 0 && ticked === keys.length} onChange={(e) => pick(keys, e.target.checked)} className="h-5 w-5 accent-brand" />
                    All
                  </label>
                )}
                {sortable.length > 0 && rows.length > 2 && <PhoneSort columns={sortable} sort={sort ?? null} onSort={(s) => (order ? order.onSort(s) : setOwn(s ?? undefined))} usual={given || !initialSort} />}
              </div>
            )}
            {parts.map((part) => (
              <Fragment key={part.key}>
                {part.title && (
                  <p className="mb-2 mt-4 px-1 text-sm font-semibold">
                    {part.title} <span className="ml-1 font-normal text-muted">{part.rows.length}</span>
                  </p>
                )}
                <ul aria-label={part.title ? `${label}, ${part.title}` : label} className="cards space-y-3 text-sm">
                  {part.rows.map((row) => {
                    const key = rowKey(row)
                    return (
                      <li
                        key={key}
                        tabIndex={onRowClick ? 0 : undefined}
                        onClick={onRowClick ? () => onRowClick(row) : undefined}
                        onKeyDown={onRowClick ? (e) => e.key === 'Enter' && e.target === e.currentTarget && onRowClick(row) : undefined}
                        className={cx('rounded-lg border bg-surface px-4 py-3', selection?.selected.has(key) || key === current ? 'border-brand' : 'border-line', onRowClick && 'cursor-pointer')}
                      >
                        <div className="flex items-start gap-3">
                          {selection && (selection.can?.(row) ?? true) && (
                            <label className="-my-3 -ml-4 py-3.5 pl-4" onClick={(e) => e.stopPropagation()}>
                              <input type="checkbox" aria-label={`Select ${selection.nameOf(row)}`} checked={selection.selected.has(key)} onChange={(e) => pick([key], e.target.checked)} className="block h-5 w-5 accent-brand" />
                            </label>
                          )}
                          <div className="min-w-0 flex-1 break-words text-base font-medium">{head && cell(head, row)}</div>
                          {marks.length > 0 && <div className="shrink-0 pt-0.5 text-right">{marks.map((c) => <Fragment key={c.key}>{cell(c, row)}</Fragment>)}</div>}
                        </div>
                        <dl className="mt-2 grid grid-cols-[6.5rem_minmax(0,1fr)] items-baseline gap-x-3 gap-y-1.5">
                          {rest.map((c) =>
                            c.header && c.phone !== 'wide' ? (
                              <div key={c.key} className="contents [&:has(dd:empty)]:hidden">
                                <dt className="text-muted">{c.header}</dt>
                                <dd className="min-w-0 break-words">{cell(c, row)}</dd>
                              </div>
                            ) : (
                              <div key={c.key} className="col-span-2 min-w-0 [&:has(dd:empty)]:hidden">
                                <dt className="sr-only">{c.header || 'Actions'}</dt>
                                <dd>{cell(c, row)}</dd>
                              </div>
                            ),
                          )}
                        </dl>
                        {small.length > 0 && (
                          <dl className="mt-2 flex flex-wrap gap-x-4 gap-y-1">
                            {small.map((c) => (
                              <div key={c.key} className="flex items-baseline gap-1.5">
                                <dt className="text-xs text-muted">{c.header}</dt>
                                <dd>{cell(c, row)}</dd>
                              </div>
                            ))}
                          </dl>
                        )}
                      </li>
                    )
                  })}
                </ul>
              </Fragment>
            ))}
          </>
        )}
      </div>
    )
  }

  return (
    <div className="h-full min-h-0 overflow-auto rounded-lg bg-surface light-edge">
      <table ref={table} className="one-line w-full border-collapse text-sm" aria-label={label} aria-busy={loading || undefined}>
        <thead className="sticky top-0 z-10 bg-surface">
          <tr>
            {selection && (
              <th scope="col" className="w-10 border-b border-line pl-4 text-left">
                <input
                  type="checkbox"
                  aria-label="Select every row"
                  checked={ticked > 0 && ticked === keys.length}
                  ref={(el) => {
                    if (el) el.indeterminate = ticked > 0 && ticked < keys.length
                  }}
                  onChange={(e) => pick(keys, e.target.checked)}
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
                  data-col={c.key}
                  data-fixed={c.header ? undefined : ''}
                  aria-label={c.header || undefined}
                  aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : undefined}
                  className={cx(
                    'border-b border-line py-2.5 font-medium text-muted',
                    pad,
                    c.align === 'right' ? 'text-right' : 'text-left',
                    c.width,
                  )}
                >
                  {c.sortValue ? (
                    <button type="button" onClick={() => toggle(c.key)} className="inline-flex items-center group gap-1 hover:text-fg">
                      {c.header}
                      <span aria-hidden className={active ? 'text-fg' : 'opacity-0 group-hover:opacity-50'}>
                        {active && sort.dir === 'desc' ? '▼' : '▲'}
                      </span>
                    </button>
                  ) : (
                    c.header
                  )}
                  {c.header && <ColumnEdge of={c.header} />}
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
                <Fragment key={part.key}>
                  {part.title && (
                    <tr className="border-b border-line bg-raised/40">
                      <th scope="rowgroup" colSpan={columns.length + (selection ? 1 : 0)} className="px-4 py-2 text-left font-semibold">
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
                              if (e.key === 'Enter' && e.target === e.currentTarget) onRowClick(row)
                            }
                          : undefined
                      }
                      className={cx('border-b border-line/60 last:border-0', onRowClick && 'cursor-pointer hover:bg-raised/60', selection?.selected.has(rowKey(row)) && 'bg-nav-active/30', rowKey(row) === current && 'bg-raised')}
                    >
                      {selection && (
                        <td className="pl-4" onClick={(e) => e.stopPropagation()}>
                          {(selection.can?.(row) ?? true) && <input type="checkbox" aria-label={`Select ${selection.nameOf(row)}`} checked={selection.selected.has(rowKey(row))} onChange={(e) => pick([rowKey(row)], e.target.checked)} className="h-4 w-4 align-middle accent-brand" />}
                        </td>
                      )}
                      {columns.map((c) => (
                        <td key={c.key} className={cx(pad, 'py-2.5', c.align === 'right' && 'text-right tabular-nums')}>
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
